//! Shared helper for strings that carry a JSON object or array (plan D7(a)).
//!
//! Tool-call arguments and tool results are JSON serialized inside a string. Parsing them
//! removes the escaping question: a value such as `José` is found whether it was written
//! plainly or as `Jos\u00e9`.

use serde_json::Value;

use crate::error::OppError;

/// Maximum nesting of embedded JSON documents (plan D7(a)).
pub(crate) const MAX_EMBEDDED_DEPTH: usize = 4;

/// What happened to a string that was handed to [`embedded`].
pub(crate) enum Embedded {
    /// The string is not an embedded JSON object or array (or the depth limit was hit).
    NotJson,
    /// It was parsed, but the transform changed nothing. Callers must keep the original
    /// string byte-for-byte.
    Unchanged,
    /// It was parsed, transformed and re-serialized.
    Changed(String),
}

/// If `s` looks like an embedded JSON document and `depth` allows it, parse `s`, let `f`
/// transform the value, and re-serialize it when `f` reports a change.
pub(crate) fn embedded<F>(s: &str, depth: usize, f: &mut F) -> Result<Embedded, OppError>
where
    F: FnMut(&mut Value) -> Result<bool, OppError>,
{
    if depth >= MAX_EMBEDDED_DEPTH {
        return Ok(Embedded::NotJson);
    }
    let trimmed = s.trim_start();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return Ok(Embedded::NotJson);
    }
    let Ok(mut value) = serde_json::from_str::<Value>(s) else {
        return Ok(Embedded::NotJson);
    };
    if !(value.is_object() || value.is_array()) {
        return Ok(Embedded::NotJson);
    }
    if !f(&mut value)? {
        return Ok(Embedded::Unchanged);
    }
    match serde_json::to_string(&value) {
        Ok(out) => Ok(Embedded::Changed(out)),
        // The caller falls back to treating the string as plain text; the leak check is
        // what makes that fail closed for masking.
        Err(_) => Ok(Embedded::Unchanged),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Reason;
    use serde_json::json;

    #[test]
    fn non_json_is_not_json() {
        assert!(matches!(
            embedded("plain text", 0, &mut |_v| Ok(true)).unwrap(),
            Embedded::NotJson
        ));
        assert!(matches!(
            embedded("123", 0, &mut |_v| Ok(true)).unwrap(),
            Embedded::NotJson
        ));
        assert!(matches!(
            embedded("{\"a\":", 0, &mut |_v| Ok(true)).unwrap(),
            Embedded::NotJson
        ));
        assert!(matches!(
            embedded("  ", 0, &mut |_v| Ok(true)).unwrap(),
            Embedded::NotJson
        ));
    }

    #[test]
    fn unchanged_string_is_left_alone() {
        let original = "  {\"a\":\"Ana Ruiz\",\"b\":[1,2]}  ";
        let mut called = false;
        let outcome = embedded(original, 0, &mut |_v| {
            called = true;
            Ok(false)
        })
        .unwrap();
        assert!(called);
        assert!(matches!(outcome, Embedded::Unchanged));
    }

    #[test]
    fn changed_string_is_re_serialized_and_valid() {
        let outcome = embedded("{\"name\":\"Ana Ruiz\"}", 0, &mut |v| {
            let obj = v.as_object_mut().expect("object");
            obj.insert("name".to_string(), json!("[EMPLOYEE_1]"));
            Ok(true)
        })
        .unwrap();
        let Embedded::Changed(out) = outcome else {
            panic!("expected Changed");
        };
        let parsed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed["name"], json!("[EMPLOYEE_1]"));
    }

    #[test]
    fn compact_input_round_trips_byte_identical() {
        let original = "{\"a\":1,\"b\":[true,null]}";
        let outcome = embedded(original, 0, &mut |_v| Ok(true)).unwrap();
        let Embedded::Changed(out) = outcome else {
            panic!("expected Changed");
        };
        assert_eq!(out, original);
    }

    #[test]
    fn depth_limit_is_respected() {
        let mut called = false;
        let outcome = embedded("{\"a\":\"x\"}", MAX_EMBEDDED_DEPTH, &mut |_v| {
            called = true;
            Ok(true)
        })
        .unwrap();
        assert!(matches!(outcome, Embedded::NotJson));
        assert!(!called);
    }

    #[test]
    fn closure_error_propagates() {
        let err = embedded("{\"a\":1}", 0, &mut |_v| {
            Err(OppError::new(Reason::UnknownBlock))
        });
        assert!(matches!(
            err,
            Err(OppError {
                reason: Reason::UnknownBlock,
                ..
            })
        ));
    }
}
