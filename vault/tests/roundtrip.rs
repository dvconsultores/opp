mod common;

use common::{start_vault, TestVault};
use serde_json::{json, Value};

const TENANT: &str = "acme";

fn items_of(body: &str) -> Vec<Value> {
    let parsed: Value = serde_json::from_str(body).expect("response body is JSON");
    parsed
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .expect("response has an items array")
}

fn ciphertext_of(item: &Value) -> String {
    item.get("ciphertext")
        .and_then(Value::as_str)
        .expect("item has a ciphertext string")
        .to_string()
}

fn value_of(item: &Value) -> String {
    item.get("value")
        .and_then(Value::as_str)
        .expect("item has a value string")
        .to_string()
}

async fn seal(vault: &TestVault, token: &str, wrapped_key: &str, items: &[Value]) -> Vec<Value> {
    let body = json!({
        "tenant": TENANT,
        "wrapped_key": wrapped_key,
        "items": items,
    });
    let (status, text) = vault.post("/v1/vault/seal", Some(token), &body).await;
    assert!(status == 200, "seal returns 200");
    items_of(&text)
}

async fn open(vault: &TestVault, token: &str, wrapped_key: &str, items: &[Value]) -> Vec<Value> {
    let body = json!({
        "tenant": TENANT,
        "wrapped_key": wrapped_key,
        "items": items,
    });
    let (status, text) = vault.post("/v1/vault/open", Some(token), &body).await;
    assert!(status == 200, "open returns 200");
    items_of(&text)
}

#[tokio::test]
async fn roundtrip_ascii_accented_emoji_empty_and_64k() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let wrapped_key = vault.new_key(caller, TENANT).await;

    let ascii = "V-00000000".to_string();
    let accented = "caf\u{e9} \u{fc}ber".to_string();
    let emoji = "\u{1f600}\u{1f680}".to_string();
    let empty = String::new();
    let large = "a".repeat(65_536);

    let inputs = [ascii, accented, emoji, empty, large];
    let fields = [
        "national_id",
        "email",
        "national_id",
        "email",
        "national_id",
    ];

    let seal_items: Vec<Value> = inputs
        .iter()
        .zip(fields.iter())
        .map(|(value, field)| json!({"field": field, "value": value}))
        .collect();

    let sealed = seal(&vault, &caller.token, &wrapped_key, &seal_items).await;
    assert!(
        sealed.len() == inputs.len(),
        "seal returns one item per input"
    );

    let open_items: Vec<Value> = sealed
        .iter()
        .zip(fields.iter())
        .map(|(item, field)| json!({"field": field, "ciphertext": ciphertext_of(item)}))
        .collect();

    let opened = open(&vault, &caller.token, &wrapped_key, &open_items).await;
    assert!(
        opened.len() == inputs.len(),
        "open returns one item per input"
    );

    for (index, (input, item)) in inputs.iter().zip(opened.iter()).enumerate() {
        assert!(
            value_of(item) == *input,
            "roundtrip case {index} returns the exact input bytes"
        );
    }
}

#[tokio::test]
async fn sealing_twice_differs() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let wrapped_key = vault.new_key(caller, TENANT).await;

    let item = json!({"field": "national_id", "value": "V-00000000"});

    let first = seal(
        &vault,
        &caller.token,
        &wrapped_key,
        std::slice::from_ref(&item),
    )
    .await;
    let second = seal(
        &vault,
        &caller.token,
        &wrapped_key,
        std::slice::from_ref(&item),
    )
    .await;

    assert!(first.len() == 1, "first seal returns one item");
    assert!(second.len() == 1, "second seal returns one item");

    let first_ciphertext = ciphertext_of(&first[0]);
    let second_ciphertext = ciphertext_of(&second[0]);

    assert!(
        first_ciphertext.starts_with("opp1."),
        "first ciphertext has the opp1. prefix"
    );
    assert!(
        second_ciphertext.starts_with("opp1."),
        "second ciphertext has the opp1. prefix"
    );
    assert!(
        first_ciphertext != second_ciphertext,
        "sealing the same value twice gives different ciphertexts"
    );
}

#[tokio::test]
async fn items_preserve_order() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let wrapped_key = vault.new_key(caller, TENANT).await;

    let inputs = [
        ("national_id", "V-00000000"),
        ("email", "user@example.com"),
        ("national_id", "V-00000001"),
        ("email", "user2@example.com"),
    ];

    let seal_items: Vec<Value> = inputs
        .iter()
        .map(|(field, value)| json!({"field": field, "value": value}))
        .collect();

    let sealed = seal(&vault, &caller.token, &wrapped_key, &seal_items).await;
    assert!(
        sealed.len() == inputs.len(),
        "seal returns the same number of items in request order"
    );

    let open_items: Vec<Value> = sealed
        .iter()
        .zip(inputs.iter())
        .map(|(item, (field, _))| json!({"field": field, "ciphertext": ciphertext_of(item)}))
        .collect();

    let opened = open(&vault, &caller.token, &wrapped_key, &open_items).await;
    assert!(
        opened.len() == inputs.len(),
        "open returns the same number of items in request order"
    );

    for (index, ((_, input), item)) in inputs.iter().zip(opened.iter()).enumerate() {
        assert!(
            value_of(item) == *input,
            "open item {index} matches the request order"
        );
    }
}

#[tokio::test]
async fn seal_token_true_returns_both() {
    let vault = start_vault().await;
    let caller = &vault.callers[0];
    let wrapped_key = vault.new_key(caller, TENANT).await;

    let seal_items = vec![
        json!({"field": "national_id", "value": "V-00000000", "token": true}),
        json!({"field": "email", "value": "user@example.com"}),
    ];

    let sealed = seal(&vault, &caller.token, &wrapped_key, &seal_items).await;
    assert!(sealed.len() == 2, "seal returns one item per input");

    let with_token = &sealed[0];
    assert!(
        with_token
            .get("ciphertext")
            .and_then(Value::as_str)
            .is_some(),
        "token: true item has a ciphertext"
    );
    let token = with_token
        .get("token")
        .and_then(Value::as_str)
        .expect("token: true item has a token string");
    assert!(
        token.starts_with("oppt1."),
        "token starts with the oppt1. prefix"
    );

    let without_token = &sealed[1];
    assert!(
        without_token
            .get("ciphertext")
            .and_then(Value::as_str)
            .is_some(),
        "item without token has a ciphertext"
    );
    assert!(
        without_token.get("token").is_none(),
        "item without token has no token key"
    );
}
