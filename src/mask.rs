//! The masking pipeline: entity set, reservation, block rendering, walk and the final
//! leak check.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

use crate::error::{OppError, Position, Reason};
use crate::map::{self, Action, Cell, XOpp};
use crate::mapping::{fold_value, Entry, Mapping};
use crate::placeholder;
use crate::text;
use crate::{Counts, Masked, Settings};

/// Prefix of a data block marker (data-model.md, Marker).
const MARKER_PREFIX: &str = "{{opp:data:";
/// Closing text of a marker.
const MARKER_SUFFIX: &str = "}}";

/// A folded value used as the key of the entity index. Wrapped so this intermediate copy
/// is wiped when the map is dropped.
#[derive(Default)]
struct FoldedKey(Zeroizing<String>);

impl FoldedKey {
    fn new(text: &str) -> Self {
        Self(Zeroizing::new(fold_value(text)))
    }
}

impl PartialEq for FoldedKey {
    fn eq(&self, other: &Self) -> bool {
        *self.0 == *other.0
    }
}

impl Eq for FoldedKey {}

impl Hash for FoldedKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

/// One masked value of the request, in the order of plan D9.
struct Decl {
    label: String,
    value: Zeroizing<String>,
    /// A number or boolean masked in a block cell: it is restored, never matched.
    cell_only: bool,
}

/// Everything the walk needs besides the body.
struct MaskCtx<'a> {
    mapping: &'a Mapping,
    /// Rendered data blocks by name.
    blocks: &'a HashMap<String, String>,
}

pub(crate) fn mask(body: Value, settings: &Settings) -> Result<Masked, OppError> {
    let mut body = body;
    if !body.is_object() {
        return Ok(Masked {
            body,
            mapping: Mapping::empty(),
            counts: Counts::default(),
        });
    }
    let messages = body
        .get("messages")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let Some(x_opp) = take_x_opp(&mut body) else {
        // FR-008: without a map, a data marker names a block that was not declared.
        if let Some(position) = find_marker(&body, true, None) {
            return Err(match position {
                Some(index) => OppError::at(Reason::UnknownBlock, Position::Message(index)),
                None => OppError::new(Reason::UnknownBlock),
            });
        }
        return Ok(Masked {
            body,
            mapping: Mapping::empty(),
            counts: Counts {
                messages,
                ..Counts::default()
            },
        });
    };
    let xopp = map::parse(&x_opp, settings)?;

    // Entity set (plan D9): declared entities, then masked block values.
    let mut decls: Vec<Decl> = Vec::new();
    let mut index: HashMap<FoldedKey, usize> = HashMap::new();
    for entity in &xopp.entities {
        let key = FoldedKey::new(&entity.value);
        index.insert(key, decls.len());
        decls.push(Decl {
            label: entity.label.clone(),
            value: Zeroizing::new(entity.value.to_string()),
            cell_only: false,
        });
    }
    add_block_values(&xopp, &mut decls, &mut index);

    // Reservation (plan D11, FR-021).
    let block_texts = collect_block_texts(&xopp);
    let labels = distinct_labels(&decls);
    let reserved = collect_reserved(&body, &block_texts, &labels);

    // Random numbering and the mapping.
    let entry_labels: Vec<&str> = decls.iter().map(|d| d.label.as_str()).collect();
    let numbers = placeholder::assign_numbers(&entry_labels, &reserved)?;
    let mut entries: Vec<Entry> = Vec::with_capacity(decls.len());
    for (decl, number) in decls.iter_mut().zip(numbers.iter().copied()) {
        entries.push(Entry::new(
            decl.label.clone(),
            number,
            std::mem::take(&mut decl.value),
            decl.cell_only,
        ));
    }
    let mapping = Mapping::new(entries);

    // Blocks are rendered once, then placed at their markers by the walk.
    let blocks = render_blocks(&xopp, &decls, &index, &numbers, &mapping)?;

    // Masking walk (plan D6, D7).
    let ctx = MaskCtx {
        mapping: &mapping,
        blocks: &blocks,
    };
    walk_mask(&mut body, &ctx, 0, None, true)?;

    // Final leak check (plan D10): fail closed.
    if leaks_in(&body, &mapping) {
        return Err(OppError::new(Reason::MaskingFailed));
    }

    let counts = Counts {
        messages,
        entities: mapping.len(),
        blocks: xopp.blocks.len(),
        fields: xopp.blocks.iter().map(|b| b.fields.len()).sum(),
        rows: xopp.blocks.iter().map(|b| b.rows.len()).sum(),
    };
    Ok(Masked {
        body,
        mapping,
        counts,
    })
}

/// Finds the first data marker in a body string (FR-008), with the root message index
/// when it is under `messages` (the same root-only rule as the walk, F7).
fn find_marker(value: &Value, root: bool, message: Option<usize>) -> Option<Option<usize>> {
    match value {
        Value::String(s) => {
            let mut search = 0usize;
            while let Some(found) = s[search..].find(MARKER_PREFIX) {
                let name_start = search + found + MARKER_PREFIX.len();
                if s.get(name_start..)
                    .is_some_and(|rest| rest.contains(MARKER_SUFFIX))
                {
                    return Some(message);
                }
                search = name_start;
            }
            None
        }
        Value::Array(items) => items
            .iter()
            .find_map(|item| find_marker(item, false, message)),
        Value::Object(map) => map.iter().find_map(|(key, value)| {
            if root && key == "messages" {
                if let Value::Array(items) = value {
                    return items
                        .iter()
                        .enumerate()
                        .find_map(|(index, item)| find_marker(item, false, Some(index + 1)));
                }
            }
            find_marker(value, false, message)
        }),
        _ => None,
    }
}

fn take_x_opp(body: &mut Value) -> Option<Value> {
    match body {
        Value::Object(map) => map.remove("x-opp"),
        _ => None,
    }
}

/// Adds the value of every masked block cell to the entity set (plan D9).
///
/// A masked string cell is matched everywhere; a masked number or boolean is cell-only.
/// A value that is already present keeps its first type label, and a string occurrence
/// (or a declared entity) upgrades a cell-only entry to a matched one.
fn add_block_values(xopp: &XOpp, decls: &mut Vec<Decl>, index: &mut HashMap<FoldedKey, usize>) {
    for block in &xopp.blocks {
        for row in &block.rows {
            for (field, cell) in &row.cells {
                let rule = block.rule(field);
                let action = rule.map_or(Action::Mask, |r| r.action);
                if action != Action::Mask {
                    continue;
                }
                let Some(text) = cell.masked_text() else {
                    continue;
                };
                let cell_only = matches!(cell, Cell::Num(_) | Cell::Bool(_));
                let key = FoldedKey::new(&text);
                if let Some(&existing) = index.get(&key) {
                    if !cell_only {
                        if let Some(decl) = decls.get_mut(existing) {
                            decl.cell_only = false;
                        }
                    }
                    continue;
                }
                let label = rule.map_or("VALUE", |r| r.type_label.as_str());
                index.insert(key, decls.len());
                decls.push(Decl {
                    label: label.to_string(),
                    value: text,
                    cell_only,
                });
            }
        }
    }
}

/// Every string cell of every block, for the reservation scan (plan D11).
fn collect_block_texts(xopp: &XOpp) -> Vec<Zeroizing<String>> {
    let mut out = Vec::new();
    for block in &xopp.blocks {
        for row in &block.rows {
            for (_, cell) in &row.cells {
                if let Cell::Str(s) = cell {
                    out.push(Zeroizing::new(s.to_string()));
                }
            }
        }
    }
    out
}

fn distinct_labels(decls: &[Decl]) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for decl in decls {
        if !labels.contains(&decl.label) {
            labels.push(decl.label.clone());
        }
    }
    labels.sort_by_key(|l| std::cmp::Reverse(l.len()));
    labels
}

/// Numbers written as placeholders anywhere in the body or in the given extra texts.
fn collect_reserved(
    body: &Value,
    extra: &[Zeroizing<String>],
    labels: &[String],
) -> HashMap<String, HashSet<u32>> {
    let mut reserved: HashMap<String, HashSet<u32>> = HashMap::new();
    if labels.is_empty() {
        return reserved;
    }
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut record = |text: &str| {
        for found in placeholder::scan(text, &label_refs) {
            reserved
                .entry(labels[found.label].clone())
                .or_default()
                .insert(found.number);
        }
    };
    walk_strings(body, &mut record);
    for text in extra {
        record(text);
    }
    reserved
}

fn walk_strings<F: FnMut(&str)>(value: &Value, f: &mut F) {
    match value {
        Value::String(s) => f(s),
        Value::Array(items) => {
            for item in items {
                walk_strings(item, f);
            }
        }
        Value::Object(map) => {
            for value in map.values() {
                walk_strings(value, f);
            }
        }
        _ => {}
    }
}

/// Renders every block once, as compact JSON, with its field rules applied (plan D8).
fn render_blocks(
    xopp: &XOpp,
    decls: &[Decl],
    index: &HashMap<FoldedKey, usize>,
    numbers: &[u32],
    mapping: &Mapping,
) -> Result<HashMap<String, String>, OppError> {
    let mut rendered = HashMap::with_capacity(xopp.blocks.len());
    for block in &xopp.blocks {
        let mut rows: Vec<Value> = Vec::with_capacity(block.rows.len());
        for row in &block.rows {
            let mut obj = serde_json::Map::new();
            for (field, cell) in &row.cells {
                let action = block.rule(field).map_or(Action::Mask, |r| r.action);
                match action {
                    Action::Drop => {}
                    Action::Keep => {
                        obj.insert(field.clone(), kept_value(cell, mapping));
                    }
                    Action::Mask => {
                        obj.insert(field.clone(), masked_value(cell, decls, index, numbers)?);
                    }
                }
            }
            rows.push(Value::Object(obj));
        }
        let text = serde_json::to_string(&Value::Array(rows))
            .map_err(|_| OppError::new(Reason::MaskingFailed))?;
        rendered.insert(block.name.clone(), text);
    }
    Ok(rendered)
}

fn kept_value(cell: &Cell, mapping: &Mapping) -> Value {
    match cell {
        Cell::Str(s) => match mapping.replace_all(s) {
            Some(masked) => Value::String(masked),
            None => Value::String(s.to_string()),
        },
        Cell::Num(n) => Value::Number(n.clone()),
        Cell::Bool(b) => Value::Bool(*b),
        Cell::Null => Value::Null,
    }
}

fn masked_value(
    cell: &Cell,
    decls: &[Decl],
    index: &HashMap<FoldedKey, usize>,
    numbers: &[u32],
) -> Result<Value, OppError> {
    let Some(text) = cell.masked_text() else {
        return Ok(match cell {
            Cell::Str(s) => Value::String(s.to_string()),
            Cell::Num(n) => Value::Number(n.clone()),
            Cell::Bool(b) => Value::Bool(*b),
            Cell::Null => Value::Null,
        });
    };
    let key = FoldedKey::new(&text);
    let decl_index = index
        .get(&key)
        .copied()
        .ok_or_else(|| OppError::new(Reason::MaskingFailed))?;
    let number = numbers
        .get(decl_index)
        .copied()
        .ok_or_else(|| OppError::new(Reason::MaskingFailed))?;
    let label = &decls
        .get(decl_index)
        .ok_or_else(|| OppError::new(Reason::MaskingFailed))?
        .label;
    Ok(Value::String(placeholder::format(label, number)))
}

fn walk_mask(
    value: &mut Value,
    ctx: &MaskCtx<'_>,
    depth: usize,
    message: Option<usize>,
    root: bool,
) -> Result<bool, OppError> {
    match value {
        Value::String(s) => {
            let new = mask_string(s, ctx, depth, message)?;
            if new == *s {
                return Ok(false);
            }
            // Wipe the old contents before they are freed.
            s.zeroize();
            *s = new;
            Ok(true)
        }
        Value::Array(items) => {
            let mut changed = false;
            for item in items.iter_mut() {
                changed |= walk_mask(item, ctx, depth, message, false)?;
            }
            Ok(changed)
        }
        Value::Object(map) => {
            let mut changed = false;
            for (key, value) in map.iter_mut() {
                // Only the request root has a message list (F7).
                if root && key == "messages" {
                    if let Value::Array(items) = value {
                        for (i, item) in items.iter_mut().enumerate() {
                            changed |= walk_mask(item, ctx, depth, Some(i + 1), false)?;
                        }
                        continue;
                    }
                }
                changed |= walk_mask(value, ctx, depth, message, false)?;
            }
            Ok(changed)
        }
        _ => Ok(false),
    }
}

fn mask_string(
    s: &str,
    ctx: &MaskCtx<'_>,
    depth: usize,
    message: Option<usize>,
) -> Result<String, OppError> {
    match text::embedded(s, depth, &mut |value| {
        walk_mask(value, ctx, depth + 1, message, false)
    })? {
        text::Embedded::Changed(replaced) => Ok(replaced),
        text::Embedded::NotJson | text::Embedded::Unchanged => mask_plain(s, ctx, message),
    }
}

/// Masks a plain string: block markers are replaced by their rendered block, and the
/// segments between markers are masked with the mapping (plan D7(b)).
fn mask_plain(s: &str, ctx: &MaskCtx<'_>, message: Option<usize>) -> Result<String, OppError> {
    if !s.contains(MARKER_PREFIX) {
        return Ok(mask_segment(s, ctx));
    }
    let mut out = String::with_capacity(s.len());
    let mut last = 0usize;
    let mut search = 0usize;
    while let Some(found) = s[search..].find(MARKER_PREFIX) {
        let start = search + found;
        let name_start = start + MARKER_PREFIX.len();
        let Some(close) = s[name_start..].find(MARKER_SUFFIX) else {
            break;
        };
        let name = &s[name_start..name_start + close];
        let Some(rendered) = ctx.blocks.get(name) else {
            let reason = Reason::UnknownBlock;
            return Err(match message {
                Some(n) => OppError::at(reason, Position::Message(n)),
                None => OppError::new(reason),
            });
        };
        out.push_str(&mask_segment(&s[last..start], ctx));
        out.push_str(rendered);
        last = name_start + close + MARKER_SUFFIX.len();
        search = last;
    }
    if last == 0 {
        return Ok(mask_segment(s, ctx));
    }
    out.push_str(&mask_segment(&s[last..], ctx));
    Ok(out)
}

fn mask_segment(segment: &str, ctx: &MaskCtx<'_>) -> String {
    ctx.mapping
        .replace_all(segment)
        .unwrap_or_else(|| segment.to_string())
}

/// True when a mapping value is still anywhere in the body (plan D10).
///
/// Embedded JSON is decoded at any depth, not only where masking decoded it, so a value
/// hidden behind escaping beyond the masking depth still fails the request.
fn leaks_in(value: &Value, mapping: &Mapping) -> bool {
    match value {
        Value::String(s) => {
            if leak_in(s, mapping) {
                return true;
            }
            let trimmed = s.trim_start();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                if let Ok(parsed) = serde_json::from_str::<Value>(s) {
                    if parsed.is_object() || parsed.is_array() {
                        return leaks_in(&parsed, mapping);
                    }
                }
            }
            false
        }
        Value::Array(items) => items.iter().any(|item| leaks_in(item, mapping)),
        Value::Object(map) => map
            .iter()
            .any(|(key, value)| leak_in(key, mapping) || leaks_in(value, mapping)),
        _ => false,
    }
}

/// Leak test for one string, ignoring this request's own placeholders (plan D10).
fn leak_in(text: &str, mapping: &Mapping) -> bool {
    if mapping.is_empty() {
        return false;
    }
    let labels: Vec<&str> = mapping.labels().iter().map(String::as_str).collect();
    let found = placeholder::scan(text, &labels);
    if found.is_empty() {
        return mapping.contains_any(text);
    }
    let mut blanked = String::with_capacity(text.len());
    let mut last = 0usize;
    for m in found {
        if mapping.find(labels[m.label], m.number).is_none() {
            continue;
        }
        blanked.push_str(&text[last..m.start]);
        blanked.push('\u{0}');
        last = m.end;
    }
    if last == 0 {
        return mapping.contains_any(text);
    }
    blanked.push_str(&text[last..]);
    mapping.contains_any(&blanked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reservation_scans_body_strings() {
        let body = json!({
            "messages": [
                {"role": "user", "content": "see [EMPLOYEE_7] and [employee_8] and EMPLOYEE_9"},
                {"role": "assistant", "content": "[COMPANY_3]"}
            ]
        });
        let labels = vec!["COMPANY".to_string(), "EMPLOYEE".to_string()];
        let reserved = collect_reserved(&body, &[], &labels);
        let employee = reserved.get("EMPLOYEE").expect("employee numbers");
        assert!(employee.contains(&7));
        assert!(employee.contains(&8));
        assert!(employee.contains(&9));
        let company = reserved.get("COMPANY").expect("company number");
        assert!(company.contains(&3));
    }

    #[test]
    fn reservation_scans_block_cells() {
        let body = json!({});
        let extra = vec![Zeroizing::new("row with [EMPLOYEE_11] inside".to_string())];
        let labels = vec!["EMPLOYEE".to_string()];
        let reserved = collect_reserved(&body, &extra, &labels);
        assert!(reserved
            .get("EMPLOYEE")
            .is_some_and(|set| set.contains(&11)));
    }

    #[test]
    fn reserved_number_is_never_assigned() {
        let body = json!({
            "model": "deepseek-chat",
            "messages": [{"role": "user", "content": "ref [EMPLOYEE_7]"}],
            "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
        });
        for _ in 0..100 {
            let masked = mask(body.clone(), &Settings::default()).expect("valid");
            assert_eq!(masked.mapping.len(), 1);
            assert!(
                masked.mapping.find("EMPLOYEE", 7).is_none(),
                "number 7 was reserved"
            );
            let content = masked.body["messages"][0]["content"]
                .as_str()
                .expect("content");
            assert!(content.starts_with("ref [EMPLOYEE_"));
            assert!(content.ends_with(']'));
        }
    }

    #[test]
    fn renders_one_block() {
        let body = json!({
            "model": "deepseek-chat",
            "messages": [{"role": "user", "content": "Rows: {{opp:data:b}}"}],
            "x-opp": {"data": {"b": {
                "fields": {
                    "name": {"action": "mask", "type": "EMPLOYEE"},
                    "salary": {"action": "keep"},
                    "drop_me": {"action": "drop"}
                },
                "rows": [{"name": "Ana Ruiz", "salary": 5200, "drop_me": "gone"}]
            }}}
        });
        let masked = mask(body, &Settings::default()).expect("valid");
        let content = masked.body["messages"][0]["content"]
            .as_str()
            .expect("content");
        assert!(content.starts_with("Rows: [{"), "{content}");
        assert!(content.contains("\"salary\":5200"), "{content}");
        assert!(!content.contains("Ana Ruiz"), "{content}");
        assert!(!content.contains("drop_me"), "{content}");
        assert!(!content.contains("gone"), "{content}");
        assert!(content.contains("[EMPLOYEE_"), "{content}");
    }

    #[test]
    fn marker_for_unknown_block_is_rejected() {
        let body = json!({
            "messages": [{"role": "user", "content": "{{opp:data:nope}}"}],
            "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
        });
        let err = mask(body, &Settings::default()).expect_err("must be rejected");
        assert_eq!(err.reason, Reason::UnknownBlock);
        assert_eq!(err.position, Some(Position::Message(1)));
    }

    #[test]
    fn intermediate_value_copies_are_zeroizing() {
        let cell = Cell::Str(Zeroizing::new("Ana Ruiz".to_string()));
        let text: Option<Zeroizing<String>> = cell.masked_text();
        let text = text.expect("masked text");
        assert_eq!(&**text, "Ana Ruiz");

        let xopp = map::parse(
            &json!({"data": {"b": {"fields": {}, "rows": [{"c": "Ana Ruiz"}]}}}),
            &Settings::default(),
        )
        .expect("valid map");
        let texts: Vec<Zeroizing<String>> = collect_block_texts(&xopp);
        assert_eq!(texts.len(), 1);
        assert_eq!(&**texts[0], "Ana Ruiz");

        let decl = Decl {
            label: "VALUE".to_string(),
            value: Zeroizing::new("Ana Ruiz".to_string()),
            cell_only: false,
        };
        let value: &Zeroizing<String> = &decl.value;
        assert_eq!(&**value, "Ana Ruiz");

        let key = FoldedKey::new("Ana Ruiz");
        assert_eq!(*key.0, "ana ruiz");
    }
}
