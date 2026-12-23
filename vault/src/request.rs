//! Strict request parsing and complete structural validation (D10, D13).
//!
//! Every request is parsed with unknown keys denied at every level and then validated
//! in full, every field of every item, before any key or cipher is touched. A failure
//! is always 400 `invalid_request`; the failure carries only what the request log may
//! record (a valid tenant and the item count), never input text.

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::config::Limits;
use crate::crypto::Normalize;

/// A plain value from a request, held in a zeroizing buffer. Not `Debug` or `Clone`.
pub struct Secret(Zeroizing<String>);

// Marker only: the sole field is `Zeroizing`, which wipes the value on drop.
impl zeroize::ZeroizeOnDrop for Secret {}

impl Secret {
    /// The value.
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SecretVisitor;

        impl Visitor<'_> for SecretVisitor {
            type Value = Secret;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a string")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Secret, E> {
                Ok(Secret(Zeroizing::new(value.to_owned())))
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<Secret, E> {
                Ok(Secret(Zeroizing::new(value)))
            }
        }

        deserializer.deserialize_string(SecretVisitor)
    }
}

/// `POST /v1/vault/keys`
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysRequest {
    /// The tenant the new data key is bound to.
    pub tenant: String,
}

/// `POST /v1/vault/keys/rewrap`
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RewrapRequest {
    /// The tenant the wrapped key is bound to.
    pub tenant: String,
    /// The wrapped key to rewrap.
    pub wrapped_key: String,
}

/// `POST /v1/vault/seal`
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealRequest {
    /// The tenant.
    pub tenant: String,
    /// The tenant's wrapped data key.
    pub wrapped_key: String,
    /// 1 to `max_items` items.
    pub items: Vec<SealItem>,
}

/// One item of a seal batch.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealItem {
    /// The field label.
    pub field: String,
    /// The value to seal, never normalised.
    pub value: Secret,
    /// Whether the response item also carries the search token.
    #[serde(default)]
    pub token: bool,
    /// Normalisation of the token input only.
    #[serde(default)]
    pub normalize: Normalize,
}

/// `POST /v1/vault/open`
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenRequest {
    /// The tenant.
    pub tenant: String,
    /// The tenant's wrapped data key.
    pub wrapped_key: String,
    /// 1 to `max_items` items.
    pub items: Vec<OpenItem>,
}

/// One item of an open batch.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenItem {
    /// The field label.
    pub field: String,
    /// The ciphertext to open.
    pub ciphertext: String,
}

/// `POST /v1/vault/token`
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenRequest {
    /// The tenant.
    pub tenant: String,
    /// The tenant's wrapped data key.
    pub wrapped_key: String,
    /// 1 to `max_items` items.
    pub items: Vec<TokenItem>,
}

/// One item of a token batch.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenItem {
    /// The field label.
    pub field: String,
    /// The value to tokenise.
    pub value: Secret,
    /// Normalisation of the token input.
    #[serde(default)]
    pub normalize: Normalize,
}

/// `POST /v1/vault/keys` response.
#[derive(Serialize)]
pub struct KeysResponse<'a> {
    /// The fresh data key, wrapped under the active master key.
    pub wrapped_key: &'a str,
}

/// `POST /v1/vault/keys/rewrap` response.
#[derive(Serialize)]
pub struct RewrapResponse<'a> {
    /// The same data key, wrapped under the active master key.
    pub wrapped_key: &'a str,
    /// The active kid.
    pub kid: &'a str,
}

/// `POST /v1/vault/seal` response.
#[derive(Serialize)]
pub struct SealResponse {
    /// One result per request item, in request order.
    pub items: Vec<SealResult>,
}

/// One sealed item.
#[derive(Serialize)]
pub struct SealResult {
    /// The ciphertext.
    pub ciphertext: String,
    /// The search token, present only when the item asked for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// `POST /v1/vault/open` response, borrowing the opened values.
#[derive(Serialize)]
pub struct OpenResponse<'a> {
    /// One result per request item, in request order.
    pub items: Vec<OpenResult<'a>>,
}

/// One opened item.
#[derive(Serialize)]
pub struct OpenResult<'a> {
    /// The exact original value.
    pub value: &'a str,
}

/// `POST /v1/vault/token` response.
#[derive(Serialize)]
pub struct TokenResponse {
    /// One result per request item, in request order.
    pub items: Vec<TokenResult>,
}

/// One token.
#[derive(Serialize)]
pub struct TokenResult {
    /// The search token.
    pub token: String,
}

/// What the request log may record about a request that failed validation.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rejected {
    /// The tenant, when it was parsed and valid.
    pub tenant: Option<String>,
    /// The item count, when a batch's items array was parsed.
    pub items: Option<usize>,
}

/// True for a tenant or field label: 1 to 128 characters of `[A-Za-z0-9_.:-]`.
pub fn is_valid_label(label: &str) -> bool {
    (1..=128).contains(&label.len())
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'))
}

fn parse<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, Rejected> {
    serde_json::from_slice(body).map_err(|_| Rejected::default())
}

fn rejected(tenant: &str, items: Option<usize>) -> Rejected {
    Rejected {
        tenant: is_valid_label(tenant).then(|| tenant.to_string()),
        items,
    }
}

/// Validates a batch: the tenant, the item count and every item.
fn validate_batch<I>(
    tenant: &str,
    items: &[I],
    limits: &Limits,
    item_is_valid: impl Fn(&I) -> bool,
) -> Result<(), Rejected> {
    let valid = is_valid_label(tenant)
        && (1..=limits.max_items).contains(&items.len())
        && items.iter().all(item_is_valid);
    if valid {
        Ok(())
    } else {
        Err(rejected(tenant, Some(items.len())))
    }
}

/// Parses and validates a `keys` request.
pub fn parse_keys(body: &[u8]) -> Result<KeysRequest, Rejected> {
    let request: KeysRequest = parse(body)?;
    if !is_valid_label(&request.tenant) {
        return Err(Rejected::default());
    }
    Ok(request)
}

/// Parses and validates a `rewrap` request.
pub fn parse_rewrap(body: &[u8]) -> Result<RewrapRequest, Rejected> {
    let request: RewrapRequest = parse(body)?;
    if !is_valid_label(&request.tenant) {
        return Err(Rejected::default());
    }
    Ok(request)
}

/// Parses and validates a `seal` request.
pub fn parse_seal(body: &[u8], limits: &Limits) -> Result<SealRequest, Rejected> {
    let request: SealRequest = parse(body)?;
    validate_batch(&request.tenant, &request.items, limits, |item| {
        is_valid_label(&item.field) && item.value.as_str().len() <= limits.max_value_bytes
    })?;
    Ok(request)
}

/// Parses and validates an `open` request.
pub fn parse_open(body: &[u8], limits: &Limits) -> Result<OpenRequest, Rejected> {
    let request: OpenRequest = parse(body)?;
    validate_batch(&request.tenant, &request.items, limits, |item| {
        is_valid_label(&item.field)
    })?;
    Ok(request)
}

/// Parses and validates a `token` request.
pub fn parse_token(body: &[u8], limits: &Limits) -> Result<TokenRequest, Rejected> {
    let request: TokenRequest = parse(body)?;
    validate_batch(&request.tenant, &request.items, limits, |item| {
        is_valid_label(&item.field) && item.value.as_str().len() <= limits.max_value_bytes
    })?;
    Ok(request)
}

/// The distinct labels of `fields`, in first-appearance order.
pub fn distinct_fields<'a>(fields: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut distinct = Vec::new();
    for field in fields {
        if seen.insert(field) {
            distinct.push(field.to_string());
        }
    }
    distinct
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn limits() -> Limits {
        Limits {
            max_items: 3,
            max_value_bytes: 16,
            max_body_bytes: 4096,
        }
    }

    fn bytes(value: &serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(value).expect("json")
    }

    /// Runs `body` through the parser of every batch endpoint that accepts its item shape.
    fn seal_ok(value: &serde_json::Value) -> bool {
        parse_seal(&bytes(value), &limits()).is_ok()
    }

    fn open_ok(value: &serde_json::Value) -> bool {
        parse_open(&bytes(value), &limits()).is_ok()
    }

    fn token_ok(value: &serde_json::Value) -> bool {
        parse_token(&bytes(value), &limits()).is_ok()
    }

    fn seal_body(item: serde_json::Value) -> serde_json::Value {
        json!({"tenant": "acme", "wrapped_key": "oppk1.kid.x", "items": [item]})
    }

    #[test]
    fn labels_follow_the_pinned_pattern() {
        for good in ["a", "acme", "A_b.c:d-9", &"x".repeat(128)] {
            assert!(is_valid_label(good));
        }
        for bad in ["", &"x".repeat(129), "a b", "a/b", "ñ", "a\n", "a,b", "a@b"] {
            assert!(!is_valid_label(bad));
        }
    }

    #[test]
    fn valid_requests_parse_with_defaults() {
        let request = parse_seal(
            &bytes(&json!({"tenant": "acme", "wrapped_key": "w", "items": [
                {"field": "national_id", "value": "V-00000000", "token": true, "normalize": "alnum_upper"},
                {"field": "email", "value": "user@example.com"}
            ]})),
            &limits(),
        )
        .expect("valid");
        assert_eq!(request.items.len(), 2);
        assert!(request.items[0].token);
        assert_eq!(request.items[0].normalize, Normalize::AlnumUpper);
        assert!(!request.items[1].token);
        assert_eq!(request.items[1].normalize, Normalize::None);
        assert!(request.items[1].value.as_str() == "user@example.com");

        let token = parse_token(
            &bytes(&json!({"tenant": "acme", "wrapped_key": "w", "items": [
                {"field": "email", "value": ""}
            ]})),
            &limits(),
        )
        .expect("valid");
        assert_eq!(token.items[0].normalize, Normalize::None);

        assert!(open_ok(
            &json!({"tenant": "acme", "wrapped_key": "w", "items": [
                {"field": "email", "ciphertext": "anything"}
            ]})
        ));
        assert!(parse_keys(br#"{"tenant":"acme"}"#).is_ok());
        assert!(parse_rewrap(br#"{"tenant":"acme","wrapped_key":"anything"}"#).is_ok());
    }

    #[test]
    fn malformed_json_and_utf8_are_rejected() {
        let cases: [&[u8]; 10] = [
            b"",
            b"{",
            b"not json",
            b"[]",
            b"null",
            b"\"acme\"",
            b"{\"tenant\":\"acme\"} trailing",
            b"{\"tenant\":\"ac\xffme\"}",
            b"{\"tenant\":\"acme\",\"tenant\":\"acme\"}",
            b"{'tenant':'acme'}",
        ];
        for case in cases {
            assert_eq!(parse_keys(case).err(), Some(Rejected::default()));
            assert!(parse_rewrap(case).is_err());
            assert!(parse_seal(case, &limits()).is_err());
            assert!(parse_open(case, &limits()).is_err());
            assert!(parse_token(case, &limits()).is_err());
        }
    }

    #[test]
    fn unknown_keys_are_rejected_at_every_level() {
        assert!(parse_keys(br#"{"tenant":"acme","namespace":"caller-b"}"#).is_err());
        assert!(parse_keys(br#"{"tenant":"acme","wrapped_key":"w"}"#).is_err());
        assert!(parse_rewrap(br#"{"tenant":"acme","wrapped_key":"w","items":[]}"#).is_err());
        let root = json!({"tenant": "acme", "wrapped_key": "w", "namespace": "caller-b",
            "items": [{"field": "email", "value": "x"}]});
        assert!(!seal_ok(&root));
        assert!(!token_ok(&root));
        assert!(!seal_ok(&seal_body(
            json!({"field": "email", "value": "x", "extra": 1})
        )));
        assert!(!token_ok(&seal_body(
            json!({"field": "email", "value": "x", "token": true})
        )));
        assert!(!open_ok(&seal_body(
            json!({"field": "email", "ciphertext": "c", "value": "x"})
        )));
        assert!(!open_ok(&seal_body(
            json!({"field": "email", "ciphertext": "c", "normalize": "none"})
        )));
    }

    #[test]
    fn wrong_types_and_missing_fields_are_rejected() {
        let bad_roots = [
            json!({"wrapped_key": "w", "items": [{"field": "email", "value": "x"}]}),
            json!({"tenant": "acme", "items": [{"field": "email", "value": "x"}]}),
            json!({"tenant": "acme", "wrapped_key": "w"}),
            json!({"tenant": 1, "wrapped_key": "w", "items": [{"field": "email", "value": "x"}]}),
            json!({"tenant": "acme", "wrapped_key": null, "items": [{"field": "email", "value": "x"}]}),
            json!({"tenant": "acme", "wrapped_key": ["w"], "items": [{"field": "email", "value": "x"}]}),
            json!({"tenant": "acme", "wrapped_key": "w", "items": {"field": "email", "value": "x"}}),
            json!({"tenant": "acme", "wrapped_key": "w", "items": "x"}),
            json!({"tenant": "acme", "wrapped_key": "w", "items": ["x"]}),
        ];
        for root in &bad_roots {
            assert!(!seal_ok(root));
            assert!(!token_ok(root));
            assert!(!open_ok(root));
        }
        let bad_items = [
            json!({"value": "x"}),
            json!({"field": "email"}),
            json!({"field": 1, "value": "x"}),
            json!({"field": "email", "value": 1}),
            json!({"field": "email", "value": null}),
            json!({"field": "email", "value": ["x"]}),
            json!({"field": "email", "value": "x", "normalize": "upper"}),
            json!({"field": "email", "value": "x", "normalize": 1}),
            json!({"field": "email", "value": "x", "normalize": null}),
        ];
        for item in &bad_items {
            assert!(!seal_ok(&seal_body(item.clone())));
            assert!(!token_ok(&seal_body(item.clone())));
        }
        for token in [json!("true"), json!(1), json!(null), json!([true])] {
            assert!(!seal_ok(&seal_body(
                json!({"field": "email", "value": "x", "token": token})
            )));
        }
        for item in [
            json!({"field": "email"}),
            json!({"ciphertext": "c"}),
            json!({"field": "email", "ciphertext": 1}),
            json!({"field": "email", "ciphertext": null}),
        ] {
            assert!(!open_ok(&seal_body(item)));
        }
        assert!(parse_keys(br#"{}"#).is_err());
        assert!(parse_keys(br#"{"tenant":null}"#).is_err());
        assert!(parse_rewrap(br#"{"tenant":"acme"}"#).is_err());
        assert!(parse_rewrap(br#"{"tenant":"acme","wrapped_key":1}"#).is_err());
    }

    #[test]
    fn tenant_and_field_bounds_are_enforced() {
        for bad in ["", "a b", &"x".repeat(129)] {
            let keys = bytes(&json!({"tenant": bad}));
            assert!(parse_keys(&keys).is_err());
            let rewrap = bytes(&json!({"tenant": bad, "wrapped_key": "w"}));
            assert!(parse_rewrap(&rewrap).is_err());
            let root = json!({"tenant": bad, "wrapped_key": "w",
                "items": [{"field": "email", "value": "x"}]});
            assert!(!seal_ok(&root));
            assert!(!token_ok(&root));
            assert!(!seal_ok(&seal_body(json!({"field": bad, "value": "x"}))));
            assert!(!token_ok(&seal_body(json!({"field": bad, "value": "x"}))));
            assert!(!open_ok(&seal_body(
                json!({"field": bad, "ciphertext": "c"})
            )));
        }
        let longest = "x".repeat(128);
        assert!(seal_ok(&json!({"tenant": longest, "wrapped_key": "w",
            "items": [{"field": longest, "value": "x"}]})));
    }

    #[test]
    fn value_size_is_counted_in_utf8_bytes() {
        for good in ["", "x", &"x".repeat(16), "ññññññññ"] {
            assert!(seal_ok(&seal_body(
                json!({"field": "email", "value": good})
            )));
            assert!(token_ok(&seal_body(
                json!({"field": "email", "value": good})
            )));
        }
        for bad in [&"x".repeat(17), "ññññññññx", "🙂🙂🙂🙂🙂"] {
            assert!(!seal_ok(&seal_body(
                json!({"field": "email", "value": bad})
            )));
            assert!(!token_ok(&seal_body(
                json!({"field": "email", "value": bad})
            )));
        }
    }

    #[test]
    fn item_count_bounds_are_enforced() {
        let batch = |count: usize| {
            let items: Vec<_> = (0..count)
                .map(|_| json!({"field": "email", "value": "x", "ciphertext": "c"}))
                .collect();
            json!({"tenant": "acme", "wrapped_key": "w", "items": items})
        };
        let strip = |mut value: serde_json::Value, key: &str| {
            for item in value["items"].as_array_mut().expect("items") {
                item.as_object_mut().expect("item").remove(key);
            }
            value
        };
        for (count, ok) in [(0, false), (1, true), (3, true), (4, false)] {
            assert_eq!(seal_ok(&strip(batch(count), "ciphertext")), ok);
            assert_eq!(token_ok(&strip(batch(count), "ciphertext")), ok);
            assert_eq!(open_ok(&strip(batch(count), "value")), ok);
        }
    }

    #[test]
    fn a_rejection_records_only_a_valid_tenant_and_the_item_count() {
        let over = bytes(&json!({"tenant": "acme", "wrapped_key": "w", "items": [
            {"field": "email", "value": "x"}, {"field": "email", "value": "x"},
            {"field": "email", "value": "x"}, {"field": "email", "value": "x"}
        ]}));
        assert_eq!(
            parse_seal(&over, &limits()).err(),
            Some(Rejected {
                tenant: Some("acme".to_string()),
                items: Some(4)
            })
        );
        let bad_tenant = bytes(
            &json!({"tenant": "not a tenant", "wrapped_key": "w", "items": [
                {"field": "email", "value": "x"}
            ]}),
        );
        assert_eq!(
            parse_token(&bad_tenant, &limits()).err(),
            Some(Rejected {
                tenant: None,
                items: Some(1)
            })
        );
        assert_eq!(parse_open(b"{", &limits()).err(), Some(Rejected::default()));
    }

    #[test]
    fn distinct_fields_keep_first_appearance_order() {
        let fields = ["email", "national_id", "email", "phone", "national_id"];
        assert_eq!(
            distinct_fields(fields.into_iter()),
            ["email", "national_id", "phone"]
        );
        assert!(distinct_fields(std::iter::empty()).is_empty());
    }

    #[test]
    fn responses_serialize_to_the_contract_shapes() {
        let seal = SealResponse {
            items: vec![
                SealResult {
                    ciphertext: "opp1.a".to_string(),
                    token: Some("oppt1.b".to_string()),
                },
                SealResult {
                    ciphertext: "opp1.c".to_string(),
                    token: None,
                },
            ],
        };
        assert_eq!(
            serde_json::to_string(&seal).expect("json"),
            r#"{"items":[{"ciphertext":"opp1.a","token":"oppt1.b"},{"ciphertext":"opp1.c"}]}"#
        );
        let open = OpenResponse {
            items: vec![OpenResult { value: "" }, OpenResult { value: "a\"b" }],
        };
        assert_eq!(
            serde_json::to_string(&open).expect("json"),
            r#"{"items":[{"value":""},{"value":"a\"b"}]}"#
        );
        assert_eq!(
            serde_json::to_string(&RewrapResponse {
                wrapped_key: "oppk1.k.x",
                kid: "k"
            })
            .expect("json"),
            r#"{"wrapped_key":"oppk1.k.x","kid":"k"}"#
        );
        assert_eq!(
            serde_json::to_string(&KeysResponse {
                wrapped_key: "oppk1.k.x"
            })
            .expect("json"),
            r#"{"wrapped_key":"oppk1.k.x"}"#
        );
        assert_eq!(
            serde_json::to_string(&TokenResponse {
                items: vec![TokenResult {
                    token: "oppt1.b".to_string()
                }]
            })
            .expect("json"),
            r#"{"items":[{"token":"oppt1.b"}]}"#
        );
    }
}
