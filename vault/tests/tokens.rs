mod common;

use common::{start_vault, TestCaller, TestVault};
use serde_json::{json, Value};

async fn token(
    vault: &TestVault,
    caller: &TestCaller,
    tenant: &str,
    wrapped_key: &str,
    field: &str,
    value: &str,
    normalize: Option<&str>,
) -> String {
    let mut item = json!({"field": field, "value": value});
    if let Some(mode) = normalize {
        item["normalize"] = json!(mode);
    }
    let body = json!({
        "tenant": tenant,
        "wrapped_key": wrapped_key,
        "items": [item],
    });
    let (status, text) = vault
        .post("/v1/vault/token", Some(&caller.token), &body)
        .await;
    assert!(status == 200, "token request status");
    let parsed: Value = serde_json::from_str(&text).unwrap();
    let token = parsed["items"][0]["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("oppt1."), "token prefix");
    assert!(token.len() == 6 + 43, "token length");
    token
}

#[tokio::test]
async fn token_is_deterministic_and_separates_all_four_inputs() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let other_caller = &vault.callers[1];
    let tenant = "acme";
    let field = "national_id";
    let value = "V-00000000";

    let wrapped = vault.new_key(caller, tenant).await;
    let other_wrapped = vault.new_key(other_caller, tenant).await;
    let other_tenant_wrapped = vault.new_key(caller, "other").await;

    let first = token(&vault, caller, tenant, &wrapped, field, value, None).await;
    let second = token(&vault, caller, tenant, &wrapped, field, value, None).await;
    assert!(first == second, "same inputs give identical tokens");

    let changed_caller = token(
        &vault,
        other_caller,
        tenant,
        &other_wrapped,
        field,
        value,
        None,
    )
    .await;
    assert!(first != changed_caller, "changing caller changes token");

    let changed_tenant = token(
        &vault,
        caller,
        "other",
        &other_tenant_wrapped,
        field,
        value,
        None,
    )
    .await;
    assert!(first != changed_tenant, "changing tenant changes token");

    let changed_field = token(&vault, caller, tenant, &wrapped, "email", value, None).await;
    assert!(first != changed_field, "changing field changes token");

    let changed_value = token(&vault, caller, tenant, &wrapped, field, "V-00000001", None).await;
    assert!(first != changed_value, "changing value changes token");
}

#[tokio::test]
async fn normalize_table() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let tenant = "acme";
    let field = "national_id";
    let wrapped = vault.new_key(caller, tenant).await;

    let rows: &[(&str, &str, &str)] = &[
        ("none", " V-12.345.678 ", " V-12.345.678 "),
        ("trim", " V-12.345.678 ", "V-12.345.678"),
        ("lower", "  ÁnGel ", "ángel"),
        ("digits", "V-12.345.678", "12345678"),
        ("alnum_upper", "V-12.345.678", "V12345678"),
        ("alnum_upper", "v12345678", "V12345678"),
    ];

    for (mode, input, expected) in rows {
        let actual = token(&vault, caller, tenant, &wrapped, field, input, Some(mode)).await;
        let reference = token(
            &vault,
            caller,
            tenant,
            &wrapped,
            field,
            expected,
            Some("none"),
        )
        .await;
        assert!(
            actual == reference,
            "normalize mode {mode} matches expected output"
        );
    }

    let alnum_a = token(
        &vault,
        caller,
        tenant,
        &wrapped,
        field,
        "V-12.345.678",
        Some("alnum_upper"),
    )
    .await;
    let alnum_b = token(
        &vault,
        caller,
        tenant,
        &wrapped,
        field,
        "v12345678",
        Some("alnum_upper"),
    )
    .await;
    assert!(alnum_a == alnum_b, "alnum_upper examples match");

    let omitted = token(
        &vault,
        caller,
        tenant,
        &wrapped,
        field,
        " V-12.345.678 ",
        None,
    )
    .await;
    let explicit_none = token(
        &vault,
        caller,
        tenant,
        &wrapped,
        field,
        " V-12.345.678 ",
        Some("none"),
    )
    .await;
    assert!(omitted == explicit_none, "omitted normalize equals none");
}

#[tokio::test]
async fn seal_and_open_never_normalise_the_value() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let tenant = "acme";
    let field = "national_id";
    let wrapped = vault.new_key(caller, tenant).await;
    let original = " V-12.345.678 ";

    let seal_body = json!({
        "tenant": tenant,
        "wrapped_key": wrapped,
        "items": [{
            "field": field,
            "value": original,
            "token": true,
            "normalize": "alnum_upper",
        }],
    });
    let (status, text) = vault
        .post("/v1/vault/seal", Some(&caller.token), &seal_body)
        .await;
    assert!(status == 200, "seal status");
    let sealed: Value = serde_json::from_str(&text).unwrap();
    let ciphertext = sealed["items"][0]["ciphertext"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        sealed["items"][0]["token"].is_string(),
        "seal returns token when requested"
    );

    let open_body = json!({
        "tenant": tenant,
        "wrapped_key": wrapped,
        "items": [{"field": field, "ciphertext": ciphertext}],
    });
    let (status, text) = vault
        .post("/v1/vault/open", Some(&caller.token), &open_body)
        .await;
    assert!(status == 200, "open status");
    let opened: Value = serde_json::from_str(&text).unwrap();
    let value = opened["items"][0]["value"].as_str().unwrap();
    assert!(
        value == original,
        "opened value is the exact original string"
    );
}
