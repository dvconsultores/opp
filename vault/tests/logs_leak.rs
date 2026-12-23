//! A10: nothing secret in logs, error bodies or panic output (spec 006, D15, D16,
//! FR-017, FR-023).
//!
//! The capture is the vault's own subscriber at `info`, its most verbose level, writing
//! to an in-memory sink. The tests of this file share that sink, so they run one at a
//! time.

mod common;

use std::process::Command;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{Key, Tag, XChaCha20Poly1305, XNonce};
use common::{
    alter_payload, capture, start_vault, start_vault_with, TestCaller, TestMasterKey, TestVault,
    VaultOptions, INTERNAL,
};
use serde_json::{json, Value};

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const ALLOWED_KEYS: [&str; 12] = [
    "id",
    "endpoint",
    "caller",
    "tenant",
    "fields",
    "items",
    "req_bytes",
    "res_bytes",
    "ms",
    "status",
    "error",
    "kid",
];
const ENDPOINTS: [&str; 7] = [
    "keys",
    "keys/rewrap",
    "seal",
    "open",
    "token",
    "healthz",
    "unknown",
];

/// Markers that stand in for sensitive input. They are placeholders, not real data.
const VALUE_A: &str = "V-00000000";
const VALUE_B: &str = "user@example.com";
const VALUE_MARKER: &str = "PLACEHOLDER-VALUE-ZX81";
const BODY_MARKER: &str = "PLACEHOLDER-BODY-QL68";
const PANIC_MARKER: &str = "PLACEHOLDER-PANIC-PAYLOAD-C64";

/// Every fixed error body, with `item` as the only variable part.
fn is_fixed_error_body(body: &str) -> bool {
    const FIXED: [&str; 7] = [
        r#"{"error":{"code":"invalid_request","message":"request is invalid"}}"#,
        r#"{"error":{"code":"unauthorized","message":"caller is not authorized"}}"#,
        r#"{"error":{"code":"too_large","message":"request body exceeds the configured limit"}}"#,
        r#"{"error":{"code":"cannot_open","message":"value cannot be opened"}}"#,
        r#"{"error":{"code":"internal","message":"internal error"}}"#,
        r#"{"error":{"code":"not_found","message":"no such endpoint"}}"#,
        r#"{"error":{"code":"method_not_allowed","message":"method not allowed for this endpoint"}}"#,
    ];
    if FIXED.contains(&body) {
        return true;
    }
    body.strip_prefix(
        r#"{"error":{"code":"cannot_open","message":"value cannot be opened","item":"#,
    )
    .and_then(|rest| rest.strip_suffix("}}"))
    .is_some_and(|item| !item.is_empty() && item.bytes().all(|b| b.is_ascii_digit()))
}

/// Recovers the plaintext data key from a wrapped key, with an independent
/// implementation of the pinned format, so that the scan can look for the data key too.
fn data_key_forms(
    master: &TestMasterKey,
    namespace: &str,
    tenant: &str,
    wrapped: &str,
) -> Vec<String> {
    let encoded = wrapped.rsplit('.').next().expect("payload");
    let mut payload = URL_SAFE_NO_PAD.decode(encoded).expect("base64url");
    assert_eq!(payload.len(), 72);
    let mut aad = Vec::new();
    for part in [namespace, tenant] {
        aad.extend_from_slice(&u32::try_from(part.len()).expect("length").to_be_bytes());
        aad.extend_from_slice(part.as_bytes());
    }
    let master_bytes = base64::engine::general_purpose::STANDARD
        .decode(master.base64())
        .expect("master key");
    let (nonce, rest) = payload.split_at_mut(24);
    let (body, tag) = rest.split_at_mut(32);
    XChaCha20Poly1305::new(Key::from_slice(&master_bytes))
        .decrypt_in_place_detached(XNonce::from_slice(nonce), &aad, body, Tag::from_slice(tag))
        .expect("the test can unwrap its own key");
    encodings(body)
}

fn encodings(bytes: &[u8]) -> Vec<String> {
    vec![
        base64::engine::general_purpose::STANDARD.encode(bytes),
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes),
        URL_SAFE_NO_PAD.encode(bytes),
        bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        bytes.iter().map(|byte| format!("{byte:02X}")).collect(),
    ]
}

/// The text after the last `.`: the base64url payload of a versioned artefact.
fn payload_of(text: &str) -> String {
    text.rsplit('.').next().expect("payload").to_string()
}

struct Exchange {
    status: u16,
    body: String,
}

async fn post(
    vault: &TestVault,
    log: &mut Vec<Exchange>,
    path: &str,
    token: Option<&str>,
    body: &Value,
) -> Value {
    let (status, text) = vault.post(path, token, body).await;
    let parsed = serde_json::from_str(&text).unwrap_or(Value::Null);
    log.push(Exchange { status, body: text });
    parsed
}

async fn post_raw(
    vault: &TestVault,
    log: &mut Vec<Exchange>,
    path: &str,
    authorization: Option<&str>,
    body: Vec<u8>,
) {
    let (status, text) = vault.post_raw(path, authorization, body).await;
    log.push(Exchange { status, body: text });
}

fn new_lines(before: usize) -> Vec<String> {
    capture().lines().split_off(before)
}

#[tokio::test]
async fn logs_and_errors_never_contain_secret_material() {
    let _serial = SERIAL.lock().await;
    let sink = capture();
    let vault = start_vault_with(VaultOptions {
        max_items: 4,
        max_value_bytes: 64,
        max_body_bytes: 4096,
    })
    .await;
    let a: TestCaller = vault.callers[0].clone();
    let b: TestCaller = vault.callers[1].clone();
    let before = sink.lines().len();
    let mut exchanges: Vec<Exchange> = Vec::new();
    let x = &mut exchanges;
    let token = Some(a.token.as_str());

    // --- Success on every endpoint.
    let keys = post(
        &vault,
        x,
        "/v1/vault/keys",
        token,
        &json!({"tenant": "acme"}),
    )
    .await;
    let wrapped = keys["wrapped_key"]
        .as_str()
        .expect("wrapped_key")
        .to_string();
    let sealed = post(
        &vault,
        x,
        "/v1/vault/seal",
        token,
        &json!({"tenant": "acme", "wrapped_key": wrapped, "items": [
            {"field": "national_id", "value": VALUE_A, "token": true, "normalize": "alnum_upper"},
            {"field": "email", "value": VALUE_B},
            {"field": "email", "value": VALUE_MARKER, "token": true}
        ]}),
    )
    .await;
    let ciphertexts: Vec<String> = sealed["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["ciphertext"].as_str().expect("ciphertext").to_string())
        .collect();
    let seal_tokens: Vec<String> = sealed["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["token"].as_str().map(str::to_string))
        .collect();
    assert_eq!(seal_tokens.len(), 2);
    let opened = post(
        &vault,
        x,
        "/v1/vault/open",
        token,
        &json!({"tenant": "acme", "wrapped_key": wrapped, "items": [
            {"field": "national_id", "ciphertext": ciphertexts[0]},
            {"field": "email", "ciphertext": ciphertexts[1]},
            {"field": "email", "ciphertext": ciphertexts[2]}
        ]}),
    )
    .await;
    assert!(
        opened["items"][2]["value"] == VALUE_MARKER,
        "the success path really opens"
    );
    let tokens = post(
        &vault,
        x,
        "/v1/vault/token",
        token,
        &json!({"tenant": "acme", "wrapped_key": wrapped, "items": [
            {"field": "national_id", "value": VALUE_A, "normalize": "alnum_upper"},
            {"field": "email", "value": VALUE_MARKER, "normalize": "lower"}
        ]}),
    )
    .await;
    let search_tokens: Vec<String> = tokens["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["token"].as_str().expect("token").to_string())
        .collect();
    let rewrapped = post(
        &vault,
        x,
        "/v1/vault/keys/rewrap",
        token,
        &json!({"tenant": "acme", "wrapped_key": wrapped}),
    )
    .await;
    let rewrapped = rewrapped["wrapped_key"]
        .as_str()
        .expect("wrapped_key")
        .to_string();
    let (status, _) = vault.request("GET", "/healthz", None).await;
    assert_eq!(status, 200);
    let successes = 6;
    assert!(x.iter().all(|exchange| exchange.status == 200));

    // --- 400 invalid_request: each class, always carrying a marker that must not come back.
    let invalid: Vec<Vec<u8>> = vec![
        format!("{{\"tenant\":\"acme\",\"wrapped_key\":\"{wrapped}\",\"items\":[{{\"field\":\"email\",\"value\":\"{BODY_MARKER}\"").into_bytes(),
        [b"{\"tenant\":\"".as_slice(), BODY_MARKER.as_bytes(), &[0xff, 0xfe], b"\"}"].concat(),
        serde_json::to_vec(&json!([BODY_MARKER, wrapped])).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped, "namespace": BODY_MARKER,
            "items": [{"field": "email", "value": BODY_MARKER}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": BODY_MARKER, BODY_MARKER: 1}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": BODY_MARKER.to_owned() + " not a tenant", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": BODY_MARKER}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": BODY_MARKER.to_owned() + "/bad", "value": BODY_MARKER}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": BODY_MARKER, "normalize": BODY_MARKER}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": BODY_MARKER, "token": BODY_MARKER}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": BODY_MARKER.repeat(4)}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped, "items": []})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped, "items": [
            {"field": "email", "value": BODY_MARKER}, {"field": "email", "value": BODY_MARKER},
            {"field": "email", "value": BODY_MARKER}, {"field": "email", "value": BODY_MARKER},
            {"field": "email", "value": BODY_MARKER}]})).expect("json"),
        serde_json::to_vec(&json!({"tenant": "acme", "items": [{"field": "email", "value": BODY_MARKER}]})).expect("json"),
    ];
    let authorization = format!("Bearer {}", a.token);
    let invalid_count = invalid.len();
    for body in invalid {
        post_raw(&vault, x, "/v1/vault/seal", Some(&authorization), body).await;
        assert_eq!(x.last().expect("exchange").status, 400);
    }
    post(
        &vault,
        x,
        "/v1/vault/keys",
        token,
        &json!({"tenant": "acme", "note": BODY_MARKER}),
    )
    .await;
    post(
        &vault,
        x,
        "/v1/vault/keys/rewrap",
        token,
        &json!({"tenant": "acme", "wrapped_key": 7, "x": BODY_MARKER}),
    )
    .await;
    post(
        &vault,
        x,
        "/v1/vault/open",
        token,
        &json!({"tenant": "acme", "wrapped_key": wrapped,
        "items": [{"field": "email", "ciphertext": ciphertexts[1], "value": BODY_MARKER}]}),
    )
    .await;
    post(
        &vault,
        x,
        "/v1/vault/token",
        token,
        &json!({"tenant": "acme", "wrapped_key": wrapped,
        "items": [{"field": "email", "value": BODY_MARKER, "token": true}]}),
    )
    .await;
    let invalid_count = invalid_count + 4;

    // --- 401 unauthorized: missing, malformed and unknown credentials.
    let unknown = TestCaller::generate("caller-x");
    let unauthorized = [
        None,
        Some(format!("Basic {}", a.token)),
        Some(format!("bearer {}", a.token)),
        Some(format!("Bearer {} {BODY_MARKER}", a.token)),
        Some(format!("Bearer {}", unknown.token)),
        Some(format!("Bearer {BODY_MARKER}")),
    ];
    for header in &unauthorized {
        let body = serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": BODY_MARKER}]}))
        .expect("json");
        post_raw(&vault, x, "/v1/vault/seal", header.as_deref(), body).await;
        assert_eq!(x.last().expect("exchange").status, 401);
    }

    // --- 413 too_large.
    let big = serde_json::to_vec(&json!({"tenant": "acme", "wrapped_key": wrapped,
        "items": [{"field": "email", "value": BODY_MARKER.repeat(400)}]}))
    .expect("json");
    post_raw(&vault, x, "/v1/vault/seal", Some(&authorization), big).await;
    assert_eq!(x.last().expect("exchange").status, 413);

    // --- 422 cannot_open: every cause.
    let flipped = alter_payload(&ciphertexts[2], |payload| payload[30] ^= 0x01);
    let truncated = alter_payload(&ciphertexts[2], |payload| payload.truncate(39));
    let other_wrapped = vault.new_key(&a, "other").await;
    let wrapped_parts: Vec<&str> = wrapped.split('.').collect();
    let unknown_kid = format!("oppk1.unknown-kid.{}", wrapped_parts[2]);
    let cannot_open: Vec<(Option<&str>, &str, Value)> = vec![
        (
            token,
            "/v1/vault/open",
            json!({"tenant": "other", "wrapped_key": wrapped,
            "items": [{"field": "email", "ciphertext": ciphertexts[2]}]}),
        ),
        (
            token,
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "national_id", "ciphertext": ciphertexts[2]}]}),
        ),
        (
            Some(b.token.as_str()),
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "ciphertext": ciphertexts[2]}]}),
        ),
        (
            token,
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": other_wrapped,
            "items": [{"field": "email", "ciphertext": ciphertexts[2]}]}),
        ),
        (
            token,
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped, "items": [
            {"field": "email", "ciphertext": ciphertexts[2]}, {"field": "email", "ciphertext": flipped}]}),
        ),
        (
            token,
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "ciphertext": truncated}]}),
        ),
        (
            token,
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": unknown_kid,
            "items": [{"field": "email", "ciphertext": ciphertexts[2]}]}),
        ),
        (
            token,
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "ciphertext": format!("opp9.{BODY_MARKER}")}]}),
        ),
        (
            token,
            "/v1/vault/seal",
            json!({"tenant": "other", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": BODY_MARKER}]}),
        ),
        (
            token,
            "/v1/vault/token",
            json!({"tenant": "acme", "wrapped_key": format!("oppk9.{BODY_MARKER}"),
            "items": [{"field": "email", "value": BODY_MARKER}]}),
        ),
        (
            token,
            "/v1/vault/keys/rewrap",
            json!({"tenant": "other", "wrapped_key": wrapped}),
        ),
        (
            Some(b.token.as_str()),
            "/v1/vault/keys/rewrap",
            json!({"tenant": "acme", "wrapped_key": rewrapped}),
        ),
    ];
    let cannot_open_count = cannot_open.len();
    for (credential, path, body) in &cannot_open {
        post(&vault, x, path, *credential, body).await;
        assert_eq!(x.last().expect("exchange").status, 422, "{path}");
    }
    let other_key_request = 1; // the `new_key` call above, a success

    // --- 404 and 405, with markers in the path, the query and the body.
    for (method, path) in [
        ("GET", format!("/v1/vault/{BODY_MARKER}")),
        ("POST", format!("/{BODY_MARKER}?value={VALUE_MARKER}")),
        ("GET", "/v1/vault/seal".to_string()),
        ("DELETE", "/v1/vault/keys".to_string()),
        ("POST", "/healthz".to_string()),
    ] {
        let (status, text) = vault.request(method, &path, token).await;
        assert!(status == 404 || status == 405);
        x.push(Exchange { status, body: text });
    }

    // --- 500 internal: a handler panic whose payload carries a marker.
    vault
        .spy
        .panic_with(&format!("{PANIC_MARKER} {VALUE_MARKER} {}", a.token));
    post(
        &vault,
        x,
        "/v1/vault/keys",
        token,
        &json!({"tenant": "acme"}),
    )
    .await;
    assert_eq!(x.last().expect("exchange").status, 500);
    post(
        &vault,
        x,
        "/v1/vault/open",
        token,
        &json!({"tenant": "acme", "wrapped_key": wrapped,
        "items": [{"field": "email", "ciphertext": ciphertexts[2]}]}),
    )
    .await;
    assert_eq!(x.last().expect("exchange").status, 500);
    vault.spy.stop_panicking();

    let total = successes
        + other_key_request
        + invalid_count
        + unauthorized.len()
        + 1
        + cannot_open_count
        + 5
        + 2;
    let lines = new_lines(before);
    assert_eq!(lines.len(), total, "exactly one log line per request");

    // --- What must never appear.
    let master = &vault.master_keys[0];
    let mut forbidden: Vec<String> = vec![
        VALUE_A.to_string(),
        VALUE_B.to_string(),
        VALUE_MARKER.to_string(),
        VALUE_MARKER.to_lowercase(),
        "V00000000".to_string(),
        BODY_MARKER.to_string(),
        PANIC_MARKER.to_string(),
        a.token.clone(),
        b.token.clone(),
        unknown.token.clone(),
        a.hash_hex(),
        b.hash_hex(),
        "Bearer".to_string(),
        "bearer".to_string(),
        "Basic".to_string(),
        "uthorization".to_string(),
        "oppk1.".to_string(),
        "opp1.".to_string(),
        "oppt1.".to_string(),
        "panicked".to_string(),
    ];
    forbidden.extend(encodings(&a.hash()));
    forbidden.extend(encodings(&b.hash()));
    forbidden.extend([
        master.base64(),
        master.base64url(),
        master.hex(),
        master.hex().to_uppercase(),
    ]);
    forbidden.extend(data_key_forms(master, &a.name, "acme", &wrapped));
    forbidden.extend(data_key_forms(master, &a.name, "other", &other_wrapped));
    for artefact in ciphertexts
        .iter()
        .chain(&seal_tokens)
        .chain(&search_tokens)
        .chain([&wrapped, &rewrapped, &other_wrapped, &flipped, &truncated])
    {
        forbidden.push(artefact.clone());
        let payload = payload_of(artefact);
        if payload.len() >= 16 {
            forbidden.push(payload.clone());
            // A leak of part of an artefact counts as well.
            forbidden.push(payload[..16].to_string());
            forbidden.push(payload[payload.len() - 16..].to_string());
        }
    }

    // --- Error bodies: only the fixed bodies, and none of the forbidden material.
    let errors: Vec<&Exchange> = exchanges
        .iter()
        .filter(|exchange| exchange.status != 200)
        .collect();
    assert_eq!(errors.len(), total - successes - other_key_request);
    for (index, exchange) in errors.iter().enumerate() {
        assert!(
            is_fixed_error_body(&exchange.body),
            "error body {index} is not a fixed body"
        );
        for needle in &forbidden {
            assert!(
                !exchange.body.contains(needle.as_str()),
                "error body {index} leaks"
            );
        }
    }
    for status in [400u16, 401, 404, 405, 413, 422, 500] {
        assert!(
            errors.iter().any(|exchange| exchange.status == status),
            "status {status} was exercised"
        );
    }

    // --- Log lines: allowlisted keys only, and none of the forbidden material.
    let mut seen_endpoints = std::collections::HashSet::new();
    let mut seen_errors = std::collections::HashSet::new();
    for (index, line) in lines.iter().enumerate() {
        for needle in &forbidden {
            assert!(!line.contains(needle.as_str()), "log line {index} leaks");
        }
        let value: Value = serde_json::from_str(line).expect("a log line is one JSON object");
        let object = value.as_object().expect("object");
        for key in object.keys() {
            assert!(
                ALLOWED_KEYS.contains(&key.as_str()),
                "log line {index} has a key outside the allowlist"
            );
        }
        let id = value["id"].as_str().expect("id");
        assert_eq!(id.len(), 16);
        assert!(id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        let endpoint = value["endpoint"].as_str().expect("endpoint");
        assert!(ENDPOINTS.contains(&endpoint));
        seen_endpoints.insert(endpoint.to_string());
        let status = value["status"].as_u64().expect("status");
        assert!(value["req_bytes"].is_u64() && value["res_bytes"].is_u64() && value["ms"].is_u64());
        match value.get("error") {
            None => assert_eq!(status, 200, "log line {index}"),
            Some(code) => {
                assert_ne!(status, 200, "log line {index}");
                seen_errors.insert(code.as_str().expect("error code").to_string());
            }
        }
        if let Some(caller) = value.get("caller") {
            assert!(caller == a.name.as_str() || caller == b.name.as_str());
        }
        if status == 401 {
            assert!(
                value.get("caller").is_none(),
                "no caller on a failed authentication"
            );
            assert!(value.get("tenant").is_none() && value.get("fields").is_none());
        }
        if let Some(tenant) = value.get("tenant") {
            assert!(tenant == "acme" || tenant == "other");
        }
        if let Some(fields) = value.get("fields") {
            for field in fields.as_array().expect("fields") {
                assert!(field == "national_id" || field == "email");
            }
            assert!(value.get("items").is_some());
        }
        if let Some(kid) = value.get("kid") {
            assert!(kid == master.kid.as_str());
        }
    }
    assert_eq!(
        seen_endpoints.len(),
        ENDPOINTS.len(),
        "every endpoint label was logged"
    );
    for code in [
        "invalid_request",
        "unauthorized",
        "too_large",
        "cannot_open",
        "internal",
        "not_found",
        "method_not_allowed",
    ] {
        assert!(seen_errors.contains(code), "error code {code} was logged");
    }
    // The seal line records the distinct fields in first-appearance order and the count.
    let seal_line: Value = serde_json::from_str(&lines[1]).expect("json");
    assert_eq!(seal_line["endpoint"], "seal");
    assert_eq!(seal_line["fields"], json!(["national_id", "email"]));
    assert_eq!(seal_line["items"], 3);
    assert_eq!(seal_line["caller"], a.name.as_str());
    assert_eq!(seal_line["tenant"], "acme");
}

#[tokio::test]
async fn caught_panic_is_fixed_500_without_payload() {
    let _serial = SERIAL.lock().await;
    let sink = capture();
    let vault = start_vault().await;
    let caller = vault.callers[0].clone();
    let wrapped = vault.new_key(&caller, "acme").await;
    let before = sink.lines().len();

    vault
        .spy
        .panic_with(&format!("{PANIC_MARKER} {VALUE_MARKER}"));
    let requests = [
        ("/v1/vault/keys", json!({"tenant": "acme"})),
        (
            "/v1/vault/keys/rewrap",
            json!({"tenant": "acme", "wrapped_key": wrapped}),
        ),
        (
            "/v1/vault/seal",
            json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": VALUE_MARKER}]}),
        ),
        (
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "ciphertext": "opp1.AAAA"}]}),
        ),
        (
            "/v1/vault/token",
            json!({"tenant": "acme", "wrapped_key": wrapped,
            "items": [{"field": "email", "value": VALUE_MARKER}]}),
        ),
    ];
    for (path, body) in &requests {
        let (status, text) = vault.post(path, Some(&caller.token), body).await;
        assert_eq!(status, 500, "{path}");
        assert!(
            text == INTERNAL,
            "{path}: the fixed internal body and nothing else"
        );
    }
    let lines = new_lines(before);
    assert_eq!(
        lines.len(),
        requests.len(),
        "one line per panicking request"
    );
    for line in &lines {
        let value: Value = serde_json::from_str(line).expect("json");
        assert_eq!(value["status"], 500);
        assert_eq!(value["error"], "internal");
        assert!(!line.contains(PANIC_MARKER) && !line.contains(VALUE_MARKER));
        assert!(!line.contains("panic") && !line.contains(".rs"));
        for key in value.as_object().expect("object").keys() {
            assert!(ALLOWED_KEYS.contains(&key.as_str()));
        }
    }

    // The vault keeps serving after a caught panic.
    vault.spy.stop_panicking();
    let (status, _) = vault
        .post(
            "/v1/vault/keys",
            Some(&caller.token),
            &json!({"tenant": "acme"}),
        )
        .await;
    assert_eq!(status, 200);
}

/// Child half of `panic_output_is_silent`: runs alone in its own process, with the
/// vault's panic hook installed exactly as the binary installs it.
#[tokio::test]
#[ignore = "run by panic_output_is_silent in a child process"]
async fn panic_output_child() {
    opp_vault::logging::install_panic_hook();
    let vault = start_vault().await;
    let caller = vault.callers[0].clone();
    vault
        .spy
        .panic_with(&format!("{PANIC_MARKER} {VALUE_MARKER}"));
    let (status, text) = vault
        .post(
            "/v1/vault/keys",
            Some(&caller.token),
            &json!({"tenant": "acme"}),
        )
        .await;
    // No assertion macro here: with the silent hook a failure would say nothing. The
    // parent checks the exit code and these two markers.
    if status == 500 && text == INTERNAL {
        println!("child-saw-fixed-500");
    }
}

#[test]
fn panic_output_is_silent() {
    let output = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--ignored",
            "--exact",
            "panic_output_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .output()
        .expect("spawn the child test");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the child test passed");
    assert!(
        stdout.contains("child-saw-fixed-500"),
        "the child saw the fixed 500"
    );
    for stream in [&stdout, &stderr] {
        assert!(
            !stream.contains(PANIC_MARKER),
            "the panic payload was printed"
        );
        assert!(
            !stream.contains(VALUE_MARKER),
            "the panic payload was printed"
        );
        assert!(
            !stream.contains("panicked at"),
            "the panic location was printed"
        );
        assert!(
            !stream.contains("common/mod.rs"),
            "the panic location was printed"
        );
    }
}
