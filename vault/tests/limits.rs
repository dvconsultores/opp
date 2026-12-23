mod common;

use common::{start_vault_with, VaultOptions};
use serde_json::{json, Value};

fn err(code: &str, message: &str) -> String {
    format!(
        r#"{{"error":{{"code":"{}","message":"{}"}}}}"#,
        code, message
    )
}

fn invalid_request() -> String {
    err("invalid_request", "request is invalid")
}

fn too_large() -> String {
    err("too_large", "request body exceeds the configured limit")
}

fn unauthorized() -> String {
    err("unauthorized", "caller is not authorized")
}

fn not_found() -> String {
    err("not_found", "no such endpoint")
}

fn method_not_allowed() -> String {
    err("method_not_allowed", "method not allowed for this endpoint")
}

fn seal_body(tenant: &str, wrapped_key: &str, items: Value) -> Value {
    json!({
        "tenant": tenant,
        "wrapped_key": wrapped_key,
        "items": items
    })
}

fn open_body(tenant: &str, wrapped_key: &str, items: Value) -> Value {
    json!({
        "tenant": tenant,
        "wrapped_key": wrapped_key,
        "items": items
    })
}

fn token_body(tenant: &str, wrapped_key: &str, items: Value) -> Value {
    json!({
        "tenant": tenant,
        "wrapped_key": wrapped_key,
        "items": items
    })
}

fn seal_item(field: &str, value: &str) -> Value {
    json!({"field": field, "value": value})
}

fn open_item(field: &str, ciphertext: &str) -> Value {
    json!({"field": field, "ciphertext": ciphertext})
}

fn token_item(field: &str, value: &str) -> Value {
    json!({"field": field, "value": value})
}

#[tokio::test]
async fn item_count_bounds() {
    let vault = start_vault_with(VaultOptions {
        max_items: 2,
        ..Default::default()
    })
    .await;
    let caller = &vault.callers[0];
    let tenant = "acme";
    let wrapped_key = vault.new_key(caller, tenant).await;

    // seal
    let zero = seal_body(tenant, &wrapped_key, json!([]));
    let (status, body) = vault
        .post("/v1/vault/seal", Some(&caller.token), &zero)
        .await;
    assert!(status == 400, "seal zero items status");
    assert!(body == invalid_request(), "seal zero items body");

    let two = seal_body(
        tenant,
        &wrapped_key,
        json!([
            seal_item("national_id", "V-00000000"),
            seal_item("email", "user@example.com")
        ]),
    );
    let (status, _) = vault
        .post("/v1/vault/seal", Some(&caller.token), &two)
        .await;
    assert!(status == 200, "seal two items status");

    let three = seal_body(
        tenant,
        &wrapped_key,
        json!([
            seal_item("national_id", "V-00000000"),
            seal_item("email", "user@example.com"),
            seal_item("phone", "123")
        ]),
    );
    let (status, body) = vault
        .post("/v1/vault/seal", Some(&caller.token), &three)
        .await;
    assert!(status == 400, "seal three items status");
    assert!(body == invalid_request(), "seal three items body");

    // open: need a valid ciphertext for the two-item success case
    let seal_two = seal_body(
        tenant,
        &wrapped_key,
        json!([
            seal_item("national_id", "V-00000000"),
            seal_item("email", "user@example.com")
        ]),
    );
    let (_, seal_resp) = vault
        .post("/v1/vault/seal", Some(&caller.token), &seal_two)
        .await;
    let seal_resp: Value = serde_json::from_str(&seal_resp).expect("seal response JSON");
    let ciphertexts = seal_resp["items"].as_array().expect("seal items array");

    let zero = open_body(tenant, &wrapped_key, json!([]));
    let (status, body) = vault
        .post("/v1/vault/open", Some(&caller.token), &zero)
        .await;
    assert!(status == 400, "open zero items status");
    assert!(body == invalid_request(), "open zero items body");

    let two = open_body(
        tenant,
        &wrapped_key,
        json!([
            open_item(
                "national_id",
                ciphertexts[0]["ciphertext"].as_str().expect("ciphertext")
            ),
            open_item(
                "email",
                ciphertexts[1]["ciphertext"].as_str().expect("ciphertext")
            )
        ]),
    );
    let (status, _) = vault
        .post("/v1/vault/open", Some(&caller.token), &two)
        .await;
    assert!(status == 200, "open two items status");

    let three = open_body(
        tenant,
        &wrapped_key,
        json!([
            open_item(
                "national_id",
                ciphertexts[0]["ciphertext"].as_str().expect("ciphertext")
            ),
            open_item(
                "email",
                ciphertexts[1]["ciphertext"].as_str().expect("ciphertext")
            ),
            open_item("phone", "opp1.invalid")
        ]),
    );
    let (status, body) = vault
        .post("/v1/vault/open", Some(&caller.token), &three)
        .await;
    assert!(status == 400, "open three items status");
    assert!(body == invalid_request(), "open three items body");

    // token
    let zero = token_body(tenant, &wrapped_key, json!([]));
    let (status, body) = vault
        .post("/v1/vault/token", Some(&caller.token), &zero)
        .await;
    assert!(status == 400, "token zero items status");
    assert!(body == invalid_request(), "token zero items body");

    let two = token_body(
        tenant,
        &wrapped_key,
        json!([
            token_item("national_id", "V-00000000"),
            token_item("email", "user@example.com")
        ]),
    );
    let (status, _) = vault
        .post("/v1/vault/token", Some(&caller.token), &two)
        .await;
    assert!(status == 200, "token two items status");

    let three = token_body(
        tenant,
        &wrapped_key,
        json!([
            token_item("national_id", "V-00000000"),
            token_item("email", "user@example.com"),
            token_item("phone", "123")
        ]),
    );
    let (status, body) = vault
        .post("/v1/vault/token", Some(&caller.token), &three)
        .await;
    assert!(status == 400, "token three items status");
    assert!(body == invalid_request(), "token three items body");
}

#[tokio::test]
async fn value_size_bounds() {
    let vault = start_vault_with(VaultOptions {
        max_value_bytes: 16,
        ..Default::default()
    })
    .await;
    let caller = &vault.callers[0];
    let tenant = "acme";
    let wrapped_key = vault.new_key(caller, tenant).await;

    // seal: empty value
    let empty = seal_body(tenant, &wrapped_key, json!([seal_item("national_id", "")]));
    let (status, _) = vault
        .post("/v1/vault/seal", Some(&caller.token), &empty)
        .await;
    assert!(status == 200, "seal empty value status");

    // seal: exactly 16 bytes
    let exact = seal_body(
        tenant,
        &wrapped_key,
        json!([seal_item("national_id", "1234567890123456")]),
    );
    let (status, _) = vault
        .post("/v1/vault/seal", Some(&caller.token), &exact)
        .await;
    assert!(status == 200, "seal exact value status");

    // seal: 17 bytes
    let over = seal_body(
        tenant,
        &wrapped_key,
        json!([seal_item("national_id", "12345678901234567")]),
    );
    let (status, body) = vault
        .post("/v1/vault/seal", Some(&caller.token), &over)
        .await;
    assert!(status == 400, "seal over value status");
    assert!(body == invalid_request(), "seal over value body");

    // seal: multi-byte character counted in bytes (16 bytes: 5 chars * 3 bytes + 1 byte)
    let multibyte = seal_body(
        tenant,
        &wrapped_key,
        json!([seal_item("national_id", "€€€€€1")]),
    );
    let (status, _) = vault
        .post("/v1/vault/seal", Some(&caller.token), &multibyte)
        .await;
    assert!(status == 200, "seal multibyte exact status");

    // seal: multi-byte character over (17 bytes: 5 chars * 3 bytes + 2 bytes)
    let multibyte_over = seal_body(
        tenant,
        &wrapped_key,
        json!([seal_item("national_id", "€€€€€12")]),
    );
    let (status, body) = vault
        .post("/v1/vault/seal", Some(&caller.token), &multibyte_over)
        .await;
    assert!(status == 400, "seal multibyte over status");
    assert!(body == invalid_request(), "seal multibyte over body");

    // token: empty value
    let empty = token_body(tenant, &wrapped_key, json!([token_item("national_id", "")]));
    let (status, _) = vault
        .post("/v1/vault/token", Some(&caller.token), &empty)
        .await;
    assert!(status == 200, "token empty value status");

    // token: exactly 16 bytes
    let exact = token_body(
        tenant,
        &wrapped_key,
        json!([token_item("national_id", "1234567890123456")]),
    );
    let (status, _) = vault
        .post("/v1/vault/token", Some(&caller.token), &exact)
        .await;
    assert!(status == 200, "token exact value status");

    // token: 17 bytes
    let over = token_body(
        tenant,
        &wrapped_key,
        json!([token_item("national_id", "12345678901234567")]),
    );
    let (status, body) = vault
        .post("/v1/vault/token", Some(&caller.token), &over)
        .await;
    assert!(status == 400, "token over value status");
    assert!(body == invalid_request(), "token over value body");
}

#[tokio::test]
async fn body_size_413_before_parse() {
    let vault = start_vault_with(VaultOptions {
        max_body_bytes: 512,
        ..Default::default()
    })
    .await;
    let caller = &vault.callers[0];
    let tenant = "acme";
    let wrapped_key = vault.new_key(caller, tenant).await;

    // Body over 512 bytes, valid JSON
    let mut big_value = String::from("V");
    big_value.push_str(&"x".repeat(600));
    let big_body = seal_body(
        tenant,
        &wrapped_key,
        json!([seal_item("national_id", &big_value)]),
    );
    let big_bytes = serde_json::to_vec(&big_body).expect("serialize big body");
    assert!(big_bytes.len() > 512, "big body should exceed limit");
    let (status, body) = vault
        .post_raw(
            "/v1/vault/seal",
            Some(&format!("Bearer {}", caller.token)),
            big_bytes,
        )
        .await;
    assert!(status == 413, "oversized valid JSON status");
    assert!(body == too_large(), "oversized valid JSON body");

    // Body over 512 bytes, not valid JSON
    let invalid_bytes = vec![b'x'; 600];
    let (status, body) = vault
        .post_raw(
            "/v1/vault/seal",
            Some(&format!("Bearer {}", caller.token)),
            invalid_bytes,
        )
        .await;
    assert!(status == 413, "oversized invalid JSON status");
    assert!(body == too_large(), "oversized invalid JSON body");

    // Body exactly 512 bytes: not 413 (may be 400 or 200 depending on content)
    let exact_body = seal_body(
        tenant,
        &wrapped_key,
        json!([seal_item("national_id", "V-00000000")]),
    );
    let exact_bytes = serde_json::to_vec(&exact_body).expect("serialize exact body");
    // Pad with spaces inside a string value to reach exactly 512 bytes
    let current_len = exact_bytes.len();
    let padding_needed = 512 - current_len;
    let padded_value = format!("V-00000000{}", " ".repeat(padding_needed));
    let padded_body = seal_body(
        tenant,
        &wrapped_key,
        json!([seal_item("national_id", &padded_value)]),
    );
    let padded_bytes = serde_json::to_vec(&padded_body).expect("serialize padded body");
    assert!(
        padded_bytes.len() == 512,
        "padded body should be exactly 512 bytes"
    );
    let (status, _) = vault
        .post_raw(
            "/v1/vault/seal",
            Some(&format!("Bearer {}", caller.token)),
            padded_bytes,
        )
        .await;
    assert!(status != 413, "exact 512-byte body should not be 413");
}

#[tokio::test]
async fn invalid_request_shapes() {
    let vault = start_vault_with(VaultOptions::default()).await;
    let caller = &vault.callers[0];
    let tenant = "acme";
    let wrapped_key = vault.new_key(caller, tenant).await;

    // Helper to run a raw body and assert 400 invalid_request
    async fn assert_invalid(
        vault: &common::TestVault,
        caller: &common::TestCaller,
        path: &str,
        body: Vec<u8>,
        case: &str,
    ) {
        let (status, resp) = vault
            .post_raw(path, Some(&format!("Bearer {}", caller.token)), body)
            .await;
        assert!(status == 400, "{case} status");
        assert!(resp == invalid_request(), "{case} body");
    }

    // Malformed JSON
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        b"{not json".to_vec(),
        "malformed JSON",
    )
    .await;

    // Invalid UTF-8
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        vec![0xff, 0xfe, 0xfd],
        "invalid UTF-8",
    )
    .await;

    // Non-object top level
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        b"[]".to_vec(),
        "non-object top level",
    )
    .await;
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        b"\"string\"".to_vec(),
        "string top level",
    )
    .await;
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        b"123".to_vec(),
        "number top level",
    )
    .await;

    // Wrong types
    let wrong_tenant_type = json!({"tenant": 123, "wrapped_key": wrapped_key, "items": [seal_item("national_id", "V-00000000")]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&wrong_tenant_type).expect("serialize"),
        "wrong tenant type",
    )
    .await;

    let wrong_wrapped_key_type = json!({"tenant": tenant, "wrapped_key": 123, "items": [seal_item("national_id", "V-00000000")]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&wrong_wrapped_key_type).expect("serialize"),
        "wrong wrapped_key type",
    )
    .await;

    let wrong_items_type =
        json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": "not array"});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&wrong_items_type).expect("serialize"),
        "wrong items type",
    )
    .await;

    let wrong_item_type =
        json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": ["not object"]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&wrong_item_type).expect("serialize"),
        "wrong item type",
    )
    .await;

    let wrong_field_type = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": 123, "value": "V-00000000"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&wrong_field_type).expect("serialize"),
        "wrong field type",
    )
    .await;

    let wrong_value_type = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "value": 123}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&wrong_value_type).expect("serialize"),
        "wrong value type",
    )
    .await;

    // Missing required fields
    let missing_tenant =
        json!({"wrapped_key": wrapped_key, "items": [seal_item("national_id", "V-00000000")]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&missing_tenant).expect("serialize"),
        "missing tenant",
    )
    .await;

    let missing_wrapped_key =
        json!({"tenant": tenant, "items": [seal_item("national_id", "V-00000000")]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&missing_wrapped_key).expect("serialize"),
        "missing wrapped_key",
    )
    .await;

    let missing_items = json!({"tenant": tenant, "wrapped_key": wrapped_key});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&missing_items).expect("serialize"),
        "missing items",
    )
    .await;

    let missing_field =
        json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"value": "V-00000000"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&missing_field).expect("serialize"),
        "missing field",
    )
    .await;

    let missing_value =
        json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&missing_value).expect("serialize"),
        "missing value",
    )
    .await;

    // Unknown keys at root and item level (including "namespace")
    let unknown_root = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [seal_item("national_id", "V-00000000")], "extra": true});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&unknown_root).expect("serialize"),
        "unknown root key",
    )
    .await;

    let unknown_item = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "value": "V-00000000", "extra": true}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&unknown_item).expect("serialize"),
        "unknown item key",
    )
    .await;

    let namespace_key = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [seal_item("national_id", "V-00000000")], "namespace": "acme"});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&namespace_key).expect("serialize"),
        "namespace key",
    )
    .await;

    // Tenant and field: empty, 129 chars, invalid character
    let empty_tenant = json!({"tenant": "", "wrapped_key": wrapped_key, "items": [seal_item("national_id", "V-00000000")]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&empty_tenant).expect("serialize"),
        "empty tenant",
    )
    .await;

    let long_tenant = "a".repeat(129);
    let long_tenant_body = json!({"tenant": long_tenant, "wrapped_key": wrapped_key, "items": [seal_item("national_id", "V-00000000")]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&long_tenant_body).expect("serialize"),
        "129-char tenant",
    )
    .await;

    let invalid_tenant = json!({"tenant": "bad tenant!", "wrapped_key": wrapped_key, "items": [seal_item("national_id", "V-00000000")]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&invalid_tenant).expect("serialize"),
        "invalid tenant char",
    )
    .await;

    let empty_field = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "", "value": "V-00000000"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&empty_field).expect("serialize"),
        "empty field",
    )
    .await;

    let long_field = "f".repeat(129);
    let long_field_body = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": long_field, "value": "V-00000000"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&long_field_body).expect("serialize"),
        "129-char field",
    )
    .await;

    let invalid_field = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "bad field!", "value": "V-00000000"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&invalid_field).expect("serialize"),
        "invalid field char",
    )
    .await;

    // Unknown normalize
    let unknown_normalize = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "value": "V-00000000", "normalize": "unknown"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&unknown_normalize).expect("serialize"),
        "unknown normalize",
    )
    .await;

    // Non-string normalize
    let non_string_normalize = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "value": "V-00000000", "normalize": 123}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&non_string_normalize).expect("serialize"),
        "non-string normalize",
    )
    .await;

    // Non-boolean token
    let non_bool_token = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "value": "V-00000000", "token": "yes"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/seal",
        serde_json::to_vec(&non_bool_token).expect("serialize"),
        "non-boolean token",
    )
    .await;

    // Additional endpoint-specific invalid shapes
    // /v1/vault/keys
    let keys_missing_tenant = json!({});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/keys",
        serde_json::to_vec(&keys_missing_tenant).expect("serialize"),
        "keys missing tenant",
    )
    .await;

    let keys_namespace = json!({"tenant": tenant, "namespace": "acme"});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/keys",
        serde_json::to_vec(&keys_namespace).expect("serialize"),
        "keys namespace key",
    )
    .await;

    let keys_wrong_tenant_type = json!({"tenant": 123});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/keys",
        serde_json::to_vec(&keys_wrong_tenant_type).expect("serialize"),
        "keys wrong tenant type",
    )
    .await;

    // /v1/vault/keys/rewrap
    let rewrap_missing_wrapped_key = json!({"tenant": tenant});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/keys/rewrap",
        serde_json::to_vec(&rewrap_missing_wrapped_key).expect("serialize"),
        "rewrap missing wrapped_key",
    )
    .await;

    let rewrap_non_string_wrapped_key = json!({"tenant": tenant, "wrapped_key": 123});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/keys/rewrap",
        serde_json::to_vec(&rewrap_non_string_wrapped_key).expect("serialize"),
        "rewrap non-string wrapped_key",
    )
    .await;

    let rewrap_unknown_key = json!({"tenant": tenant, "wrapped_key": wrapped_key, "extra": true});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/keys/rewrap",
        serde_json::to_vec(&rewrap_unknown_key).expect("serialize"),
        "rewrap unknown key",
    )
    .await;

    // /v1/vault/open
    let open_missing_ciphertext =
        json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/open",
        serde_json::to_vec(&open_missing_ciphertext).expect("serialize"),
        "open missing ciphertext",
    )
    .await;

    let open_non_string_ciphertext = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "ciphertext": 123}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/open",
        serde_json::to_vec(&open_non_string_ciphertext).expect("serialize"),
        "open non-string ciphertext",
    )
    .await;

    let open_unknown_item_key = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "ciphertext": "opp1.invalid", "value": "V-00000000"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/open",
        serde_json::to_vec(&open_unknown_item_key).expect("serialize"),
        "open unknown item key",
    )
    .await;

    // /v1/vault/token
    let token_missing_value =
        json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/token",
        serde_json::to_vec(&token_missing_value).expect("serialize"),
        "token missing value",
    )
    .await;

    let token_unknown_item_key = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "value": "V-00000000", "token": true}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/token",
        serde_json::to_vec(&token_unknown_item_key).expect("serialize"),
        "token unknown item key",
    )
    .await;

    let token_unknown_normalize = json!({"tenant": tenant, "wrapped_key": wrapped_key, "items": [{"field": "national_id", "value": "V-00000000", "normalize": "unknown"}]});
    assert_invalid(
        &vault,
        caller,
        "/v1/vault/token",
        serde_json::to_vec(&token_unknown_normalize).expect("serialize"),
        "token unknown normalize",
    )
    .await;
}

#[tokio::test]
async fn unknown_path_404_and_wrong_method_405() {
    let vault = start_vault_with(VaultOptions::default()).await;
    let caller = &vault.callers[0];

    // Unknown path: 404 not_found, with and without credential
    let (status, body) = vault
        .request("GET", "/v1/vault/unknown", Some(&caller.token))
        .await;
    assert!(status == 404, "unknown path with credential status");
    assert!(body == not_found(), "unknown path with credential body");

    let (status, body) = vault.request("GET", "/v1/vault/unknown", None).await;
    assert!(status == 404, "unknown path without credential status");
    assert!(body == not_found(), "unknown path without credential body");

    // Wrong methods on known paths: 405 method_not_allowed
    let known_paths = [
        "/v1/vault/keys",
        "/v1/vault/keys/rewrap",
        "/v1/vault/seal",
        "/v1/vault/open",
        "/v1/vault/token",
    ];
    let wrong_methods = ["GET", "PUT", "DELETE"];

    for path in known_paths.iter() {
        for method in wrong_methods.iter() {
            let (status, body) = vault.request(method, path, Some(&caller.token)).await;
            assert!(status == 405, "{method} {path} with credential status");
            assert!(
                body == method_not_allowed(),
                "{method} {path} with credential body"
            );

            let (status, body) = vault.request(method, path, None).await;
            assert!(status == 405, "{method} {path} without credential status");
            assert!(
                body == method_not_allowed(),
                "{method} {path} without credential body"
            );
        }
    }

    // POST on /healthz: 405 method_not_allowed
    let (status, body) = vault.request("POST", "/healthz", Some(&caller.token)).await;
    assert!(status == 405, "POST /healthz with credential status");
    assert!(
        body == method_not_allowed(),
        "POST /healthz with credential body"
    );

    let (status, body) = vault.request("POST", "/healthz", None).await;
    assert!(status == 405, "POST /healthz without credential status");
    assert!(
        body == method_not_allowed(),
        "POST /healthz without credential body"
    );
}

#[tokio::test]
async fn authentication_comes_before_validation() {
    let vault = start_vault_with(VaultOptions::default()).await;

    // Invalid body without credential: 401 unauthorized
    let invalid_body = b"{not json".to_vec();
    let (status, body) = vault.post_raw("/v1/vault/seal", None, invalid_body).await;
    assert!(status == 401, "invalid body without credential status");
    assert!(
        body == unauthorized(),
        "invalid body without credential body"
    );

    // Oversized body without credential: 401 unauthorized
    let oversized_body = vec![b'x'; 600];
    let (status, body) = vault.post_raw("/v1/vault/seal", None, oversized_body).await;
    assert!(status == 401, "oversized body without credential status");
    assert!(
        body == unauthorized(),
        "oversized body without credential body"
    );
}
