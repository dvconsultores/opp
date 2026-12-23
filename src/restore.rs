//! Restore of a complete response (plan D14).

use serde_json::Value;

use crate::mapping::Mapping;
use crate::placeholder;
use crate::text;

/// Replaces this request's placeholders in every string under `choices`.
pub(crate) fn restore(body: &mut Value, mapping: &Mapping) -> usize {
    if mapping.is_empty() {
        return 0;
    }
    let labels: Vec<&str> = mapping.labels().iter().map(String::as_str).collect();
    let mut count = 0usize;
    if let Some(choices) = body.get_mut("choices") {
        walk(choices, mapping, &labels, 0, &mut count);
    }
    count
}

fn walk(value: &mut Value, mapping: &Mapping, labels: &[&str], depth: usize, count: &mut usize) {
    match value {
        Value::String(s) => restore_string(s, mapping, labels, depth, count),
        Value::Array(items) => {
            for item in items.iter_mut() {
                walk(item, mapping, labels, depth, count);
            }
        }
        Value::Object(map) => {
            // Only values are restored; keys are structure, not text the model wrote.
            for value in map.values_mut() {
                walk(value, mapping, labels, depth, count);
            }
        }
        _ => {}
    }
}

fn restore_string(
    s: &mut String,
    mapping: &Mapping,
    labels: &[&str],
    depth: usize,
    count: &mut usize,
) {
    let before = *count;
    let outcome = text::embedded(s, depth, &mut |value| {
        walk(value, mapping, labels, depth + 1, count);
        Ok(*count > before)
    });
    match outcome {
        Ok(text::Embedded::Changed(new)) => *s = new,
        Ok(text::Embedded::Unchanged) => {}
        // Not embedded JSON, or a transform error (which cannot happen here): plain text.
        Ok(text::Embedded::NotJson) | Err(_) => {
            if let Some(new) = restore_plain(s, mapping, labels, count) {
                *s = new;
            }
        }
    }
}

fn restore_plain(s: &str, mapping: &Mapping, labels: &[&str], count: &mut usize) -> Option<String> {
    let found = placeholder::scan(s, labels);
    if found.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(s.len());
    let mut last = 0usize;
    let mut changed = false;
    for m in found {
        let Some(entry) = mapping.find(labels[m.label], m.number) else {
            continue;
        };
        out.push_str(&s[last..m.start]);
        out.push_str(&entry.value);
        last = m.end;
        changed = true;
        *count += 1;
    }
    if !changed {
        return None;
    }
    out.push_str(&s[last..]);
    Some(out)
}
