//! Hand-written parsing and validation of the `x-opp` map (plan D3).
//!
//! Parsing works on `serde_json::Value` directly so that every rejection is one of the
//! fixed reason codes with a numeric position and never contains text from the request.

use serde_json::{Map, Number, Value};
use zeroize::Zeroizing;

use crate::error::{OppError, Position, Reason};
use crate::mapping::fold_value;
use crate::placeholder::{valid_block_name, valid_type_label};
use crate::Settings;

/// The validated map of one request.
pub(crate) struct XOpp {
    /// Declared entities, in declaration order, unique by folded value.
    pub(crate) entities: Vec<EntityDecl>,
    /// Declared data blocks, in the caller's key order.
    pub(crate) blocks: Vec<BlockDef>,
}

/// One declared sensitive value.
pub(crate) struct EntityDecl {
    pub(crate) label: String,
    pub(crate) value: Zeroizing<String>,
}

/// One named table of flat records with one rule per field.
pub(crate) struct BlockDef {
    pub(crate) name: String,
    pub(crate) fields: Vec<(String, FieldRule)>,
    pub(crate) rows: Vec<Row>,
}

impl BlockDef {
    /// The rule for a field, if one was declared.
    pub(crate) fn rule(&self, field: &str) -> Option<&FieldRule> {
        self.fields
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, rule)| rule)
    }
}

/// What to do with one field of a block (data-model.md, FieldRule).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Mask,
    Keep,
    Drop,
}

/// One field rule.
pub(crate) struct FieldRule {
    pub(crate) action: Action,
    pub(crate) type_label: String,
}

/// One flat record.
pub(crate) struct Row {
    pub(crate) cells: Vec<(String, Cell)>,
}

/// A value of one field in one row.
pub(crate) enum Cell {
    Str(Zeroizing<String>),
    Num(Number),
    Bool(bool),
    Null,
}

impl Cell {
    /// The text this cell contributes to the mapping when it is masked, or `None` when
    /// it must be copied unchanged (null, empty and whitespace-only strings).
    pub(crate) fn masked_text(&self) -> Option<Zeroizing<String>> {
        match self {
            Cell::Str(s) => {
                if s.trim().is_empty() {
                    None
                } else {
                    Some(Zeroizing::new(s.to_string()))
                }
            }
            Cell::Num(n) => Some(Zeroizing::new(n.to_string())),
            Cell::Bool(b) => Some(Zeroizing::new(
                if *b { "true" } else { "false" }.to_string(),
            )),
            Cell::Null => None,
        }
    }
}

/// Validates `x-opp` (data-model.md, validation order).
pub(crate) fn parse(x: &Value, settings: &Settings) -> Result<XOpp, OppError> {
    let obj = x
        .as_object()
        .ok_or_else(|| OppError::new(Reason::InvalidMap))?;
    for key in obj.keys() {
        if key != "entities" && key != "data" {
            return Err(OppError::new(Reason::InvalidMap));
        }
    }
    let entities = match obj.get("entities") {
        None => Vec::new(),
        Some(Value::Array(items)) => parse_entities(items)?,
        Some(_) => return Err(OppError::new(Reason::InvalidMap)),
    };
    let blocks = match obj.get("data") {
        None => Vec::new(),
        Some(Value::Object(data)) => parse_blocks(data, settings)?,
        Some(_) => return Err(OppError::new(Reason::InvalidMap)),
    };
    Ok(XOpp { entities, blocks })
}

fn parse_entities(items: &[Value]) -> Result<Vec<EntityDecl>, OppError> {
    let mut out: Vec<EntityDecl> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let pos = Position::Entity(index + 1);
        let obj = item
            .as_object()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        for key in obj.keys() {
            if key != "type" && key != "value" {
                return Err(OppError::at(Reason::InvalidMap, pos));
            }
        }
        let type_value = obj
            .get("type")
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        let entity_value = obj
            .get("value")
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        let type_str = type_value
            .as_str()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        let value_str = entity_value
            .as_str()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        if !valid_type_label(type_str) {
            return Err(OppError::at(Reason::InvalidType, pos));
        }
        if value_str.trim().is_empty() {
            return Err(OppError::at(Reason::EmptyValue, pos));
        }
        let folded = fold_value(value_str);
        if let Some(existing) = out.iter().find(|e| fold_value(&e.value) == folded) {
            if !existing.label.eq_ignore_ascii_case(type_str) {
                return Err(OppError::at(Reason::ConflictingEntity, pos));
            }
            continue;
        }
        out.push(EntityDecl {
            label: type_str.to_string(),
            value: Zeroizing::new(value_str.to_string()),
        });
    }
    Ok(out)
}

fn parse_blocks(data: &Map<String, Value>, settings: &Settings) -> Result<Vec<BlockDef>, OppError> {
    let mut out = Vec::with_capacity(data.len());
    for (index, (name, block)) in data.iter().enumerate() {
        let number = index + 1;
        let block_pos = Position::Block(number);
        if !valid_block_name(name) {
            return Err(OppError::at(Reason::InvalidMap, block_pos));
        }
        let obj = block
            .as_object()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, block_pos))?;
        for key in obj.keys() {
            if key != "fields" && key != "rows" {
                return Err(OppError::at(Reason::InvalidMap, block_pos));
            }
        }
        let fields_value = obj
            .get("fields")
            .ok_or_else(|| OppError::at(Reason::InvalidMap, block_pos))?;
        let rows_value = obj
            .get("rows")
            .ok_or_else(|| OppError::at(Reason::InvalidMap, block_pos))?;
        let fields_obj = fields_value
            .as_object()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, block_pos))?;
        let rows_arr = rows_value
            .as_array()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, block_pos))?;
        let fields = parse_fields(fields_obj, number)?;
        let rows = parse_rows(rows_arr, &fields, number, settings)?;
        out.push(BlockDef {
            name: name.clone(),
            fields,
            rows,
        });
    }
    Ok(out)
}

fn parse_fields(
    fields: &Map<String, Value>,
    block: usize,
) -> Result<Vec<(String, FieldRule)>, OppError> {
    let mut out = Vec::with_capacity(fields.len());
    for (index, (name, rule)) in fields.iter().enumerate() {
        let pos = Position::BlockField {
            block,
            field: index + 1,
        };
        let obj = rule
            .as_object()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        for key in obj.keys() {
            if key != "action" && key != "type" {
                return Err(OppError::at(Reason::InvalidMap, pos));
            }
        }
        let action_value = obj
            .get("action")
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        let action_str = action_value
            .as_str()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        let action = match action_str {
            "mask" => Action::Mask,
            "keep" => Action::Keep,
            "drop" => Action::Drop,
            _ => return Err(OppError::at(Reason::UnknownAction, pos)),
        };
        let type_label = match obj.get("type") {
            None => "VALUE".to_string(),
            Some(Value::String(label)) => {
                if !valid_type_label(label) {
                    return Err(OppError::at(Reason::InvalidType, pos));
                }
                if action != Action::Mask {
                    return Err(OppError::at(Reason::InvalidMap, pos));
                }
                label.clone()
            }
            Some(_) => return Err(OppError::at(Reason::InvalidMap, pos)),
        };
        out.push((name.clone(), FieldRule { action, type_label }));
    }
    Ok(out)
}

fn parse_rows(
    rows: &[Value],
    fields: &[(String, FieldRule)],
    block: usize,
    settings: &Settings,
) -> Result<Vec<Row>, OppError> {
    let mut out = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let pos = Position::BlockRow {
            block,
            row: index + 1,
        };
        let obj = row
            .as_object()
            .ok_or_else(|| OppError::at(Reason::InvalidMap, pos))?;
        let mut cells = Vec::with_capacity(obj.len());
        for (field, value) in obj.iter() {
            let cell = match value {
                Value::String(s) => Cell::Str(Zeroizing::new(s.clone())),
                Value::Number(n) => Cell::Num(n.clone()),
                Value::Bool(b) => Cell::Bool(*b),
                Value::Null => Cell::Null,
                _ => return Err(OppError::at(Reason::InvalidFieldValue, pos)),
            };
            if settings.strict_fields && !fields.iter().any(|(name, _)| name == field) {
                return Err(OppError::at(Reason::UndeclaredField, pos));
            }
            cells.push((field.clone(), cell));
        }
        out.push(Row { cells });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse_ok(x: Value) -> XOpp {
        parse(&x, &Settings::default()).expect("map should be valid")
    }

    fn parse_err(x: Value) -> OppError {
        parse_err_with(x, &Settings::default())
    }

    fn parse_err_with(x: Value, settings: &Settings) -> OppError {
        match parse(&x, settings) {
            Ok(_) => panic!("map should be rejected"),
            Err(e) => e,
        }
    }

    fn block(fields: Value, rows: Value) -> Value {
        json!({"data": {"b": {"fields": fields, "rows": rows}}})
    }

    #[test]
    fn accepts_entities_in_order() {
        let x = parse_ok(json!({
            "entities": [
                {"type": "EMPLOYEE", "value": "Ana Ruiz"},
                {"type": "COMPANY", "value": "Lumen Foods"}
            ]
        }));
        assert_eq!(x.entities.len(), 2);
        assert_eq!(x.entities[0].label, "EMPLOYEE");
        assert_eq!(x.entities[0].value.as_str(), "Ana Ruiz");
        assert_eq!(x.entities[1].label, "COMPANY");
        assert!(x.blocks.is_empty());
    }

    #[test]
    fn empty_map_is_valid() {
        assert!(parse_ok(json!({})).entities.is_empty());
        assert!(parse_ok(json!({"entities": []})).entities.is_empty());
        assert!(parse_ok(json!({"data": {}})).blocks.is_empty());
    }

    #[test]
    fn x_opp_must_be_an_object_with_known_keys() {
        assert_eq!(parse_err(json!([])), OppError::new(Reason::InvalidMap));
        assert_eq!(parse_err(json!("x")), OppError::new(Reason::InvalidMap));
        assert_eq!(
            parse_err(json!({"extra": 1})),
            OppError::new(Reason::InvalidMap)
        );
        assert_eq!(
            parse_err(json!({"entities": 1})),
            OppError::new(Reason::InvalidMap)
        );
        assert_eq!(
            parse_err(json!({"data": []})),
            OppError::new(Reason::InvalidMap)
        );
    }

    #[test]
    fn entity_shape_rules() {
        let pos = Position::Entity(1);
        assert_eq!(
            parse_err(json!({"entities": ["Ana Ruiz"]})),
            OppError::at(Reason::InvalidMap, pos)
        );
        assert_eq!(
            parse_err(json!({"entities": [{"type": "EMPLOYEE"}]})),
            OppError::at(Reason::InvalidMap, pos)
        );
        assert_eq!(
            parse_err(json!({"entities": [{"value": "Ana Ruiz"}]})),
            OppError::at(Reason::InvalidMap, pos)
        );
        assert_eq!(
            parse_err(json!({"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz", "extra": 1}]})),
            OppError::at(Reason::InvalidMap, pos)
        );
        assert_eq!(
            parse_err(json!({"entities": [{"type": 1, "value": "Ana Ruiz"}]})),
            OppError::at(Reason::InvalidMap, pos)
        );
        assert_eq!(
            parse_err(json!({"entities": [{"type": "EMPLOYEE", "value": 1}]})),
            OppError::at(Reason::InvalidMap, pos)
        );
    }

    #[test]
    fn entity_type_and_value_rules() {
        let pos = Position::Entity(2);
        assert_eq!(
            parse_err(json!({"entities": [
                {"type": "EMPLOYEE", "value": "Ana Ruiz"},
                {"type": "employee", "value": "B"},
            ]})),
            OppError::at(Reason::InvalidType, pos)
        );
        assert_eq!(
            parse_err(json!({"entities": [{"type": "EMPLOYEE", "value": "   "}]})),
            OppError::at(Reason::EmptyValue, Position::Entity(1))
        );
        assert_eq!(
            parse_err(json!({"entities": [{"type": "EMPLOYEE", "value": ""}]})),
            OppError::at(Reason::EmptyValue, Position::Entity(1))
        );
    }

    #[test]
    fn duplicates_collapse_and_conflicts_are_rejected() {
        let x = parse_ok(json!({"entities": [
            {"type": "EMPLOYEE", "value": "Ana Ruiz"},
            {"type": "EMPLOYEE", "value": "ANA RUIZ"},
        ]}));
        assert_eq!(x.entities.len(), 1);
        assert_eq!(x.entities[0].value.as_str(), "Ana Ruiz");

        assert_eq!(
            parse_err(json!({"entities": [
                {"type": "EMPLOYEE", "value": "Ana Ruiz"},
                {"type": "COMPANY", "value": "ana ruiz"},
            ]})),
            OppError::at(Reason::ConflictingEntity, Position::Entity(2))
        );
    }

    #[test]
    fn block_shape_and_names() {
        let b1 = Position::Block(1);
        assert_eq!(
            parse_err(json!({"data": {"b": 1}})),
            OppError::at(Reason::InvalidMap, b1)
        );
        assert_eq!(
            parse_err(json!({"data": {"bad name": {"fields": {}, "rows": []}}})),
            OppError::at(Reason::InvalidMap, b1)
        );
        assert_eq!(
            parse_err(json!({"data": {"b": {"fields": {}}}})),
            OppError::at(Reason::InvalidMap, b1)
        );
        assert_eq!(
            parse_err(json!({"data": {"b": {"rows": []}}})),
            OppError::at(Reason::InvalidMap, b1)
        );
        assert_eq!(
            parse_err(json!({"data": {"b": {"fields": {}, "rows": [], "extra": 1}}})),
            OppError::at(Reason::InvalidMap, b1)
        );
        assert_eq!(
            parse_err(json!({"data": {"b": {"fields": [], "rows": []}}})),
            OppError::at(Reason::InvalidMap, b1)
        );
        // A second block that is invalid is reported at block 2.
        assert_eq!(
            parse_err(json!({"data": {
                "ok": {"fields": {}, "rows": []},
                "bad": {"fields": {}}
            }})),
            OppError::at(Reason::InvalidMap, Position::Block(2))
        );
    }

    #[test]
    fn field_rule_rules() {
        let f1 = Position::BlockField { block: 1, field: 1 };
        assert_eq!(
            parse_err(block(json!({"name": 1}), json!([]))),
            OppError::at(Reason::InvalidMap, f1)
        );
        assert_eq!(
            parse_err(block(json!({"name": {"action": 1}}), json!([]))),
            OppError::at(Reason::InvalidMap, f1)
        );
        assert_eq!(
            parse_err(block(json!({"name": {}}), json!([]))),
            OppError::at(Reason::InvalidMap, f1)
        );
        assert_eq!(
            parse_err(block(json!({"name": {"action": "rename"}}), json!([]))),
            OppError::at(Reason::UnknownAction, f1)
        );
        assert_eq!(
            parse_err(block(
                json!({"name": {"action": "mask", "type": "employee"}}),
                json!([])
            )),
            OppError::at(Reason::InvalidType, f1)
        );
        assert_eq!(
            parse_err(block(
                json!({"name": {"action": "keep", "type": "EMPLOYEE"}}),
                json!([])
            )),
            OppError::at(Reason::InvalidMap, f1)
        );
        assert_eq!(
            parse_err(block(
                json!({"name": {"action": "mask", "extra": 1}}),
                json!([])
            )),
            OppError::at(Reason::InvalidMap, f1)
        );
    }

    #[test]
    fn row_rules() {
        let r1 = Position::BlockRow { block: 1, row: 1 };
        assert_eq!(
            parse_err(block(
                json!({"name": {"action": "keep"}}),
                json!(["Ana Ruiz"])
            )),
            OppError::at(Reason::InvalidMap, r1)
        );
        assert_eq!(
            parse_err(block(
                json!({"name": {"action": "keep"}}),
                json!([{"name": "Ana Ruiz", "nested": {"a": 1}}])
            )),
            OppError::at(Reason::InvalidFieldValue, r1)
        );
        // Default mode accepts a field with no declared action; strict mode does not.
        let x = parse_ok(block(
            json!({"name": {"action": "keep"}}),
            json!([{"other": "x"}]),
        ));
        assert_eq!(x.blocks[0].rows[0].cells.len(), 1);
    }

    #[test]
    fn strict_mode_rejects_undeclared_fields() {
        let r2 = Position::BlockRow { block: 1, row: 2 };
        let strict = Settings {
            strict_fields: true,
        };
        let err = parse_err_with(
            block(
                json!({"name": {"action": "keep"}}),
                json!([{"name": "Ana Ruiz"}, {"name": "Ana Ruiz", "extra": "x"}]),
            ),
            &strict,
        );
        assert_eq!(err, OppError::at(Reason::UndeclaredField, r2));
    }

    #[test]
    fn entity_value_is_zeroizing() {
        use zeroize::Zeroize;
        let mut entity = EntityDecl {
            label: "EMPLOYEE".to_string(),
            value: Zeroizing::new("Ana Ruiz".to_string()),
        };
        // The field type is `Zeroizing<String>` (compile-time check, no unsafe).
        let value: &Zeroizing<String> = &entity.value;
        assert_eq!(&**value, "Ana Ruiz");
        entity.value.zeroize();
        assert!(entity.value.is_empty());
    }

    #[test]
    fn a_valid_block_parses_field_order_and_cells() {
        let x = parse_ok(block(
            json!({
                "name": {"action": "mask", "type": "EMPLOYEE"},
                "salary": {"action": "keep"},
                "note": {"action": "keep"}
            }),
            json!([
                {"name": "Ana Ruiz", "salary": 5200, "note": null},
                {"name": "Bo Lin", "salary": true}
            ]),
        ));
        assert_eq!(x.blocks.len(), 1);
        let b = &x.blocks[0];
        assert_eq!(b.name, "b");
        assert_eq!(b.fields.len(), 3);
        assert_eq!(b.fields[0].0, "name");
        assert_eq!(b.fields[1].0, "salary");
        assert_eq!(b.fields[2].0, "note");
        assert_eq!(b.fields[0].1.action, Action::Mask);
        assert_eq!(b.fields[0].1.type_label, "EMPLOYEE");
        assert_eq!(b.fields[1].1.action, Action::Keep);
        assert_eq!(b.fields[1].1.type_label, "VALUE");
        assert_eq!(b.rows.len(), 2);
        assert_eq!(b.rows[0].cells.len(), 3);
        assert!(matches!(b.rows[0].cells[2].1, Cell::Null));
        assert_eq!(b.rule("salary").map(|r| r.action), Some(Action::Keep));
        assert!(b.rule("missing").is_none());
    }
}
