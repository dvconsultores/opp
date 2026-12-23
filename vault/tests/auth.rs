//! A8: caller authentication and namespace binding (spec 006, D9).

mod common;

use common::{cannot_open_body, start_vault, CANNOT_OPEN_NO_ITEM, INVALID_REQUEST, UNAUTHORIZED};
use serde_json::json;

const PATHS: [&str; 5] = [
    "/v1/vault/keys",
    "/v1/vault/keys/rewrap",
    "/v1/vault/seal",
    "/v1/vault/open",
    "/v1/vault/token",
];

/// Header values that must all be refused. `{token}` is replaced by a valid token.
const BAD_HEADERS: [&str; 12] = [
    "",
    "Bearer",
    "Bearer ",
    "{token}",
    "bearer {token}",
    "BEARER {token}",
    "Basic {token}",
    "Token {token}",
    "Bearer  {token}",
    "Bearer {token} x",
    "Bearer {token}x",
    "Bearer not-a-configured-token",
];

#[tokio::test]
async fn missing_wrong_scheme_unknown_token_401() {
    let vault = start_vault().await;
    let token = vault.callers[0].token.clone();
    let body = serde_json::to_vec(&json!({"tenant": "acme"})).expect("json");
    for path in PATHS {
        let (status, text) = vault.post_raw(path, None, body.clone()).await;
        assert_eq!(status, 401, "{path}: missing header");
        assert!(text == UNAUTHORIZED, "{path}: missing header body");
        for header in BAD_HEADERS {
            let value = header.replace("{token}", &token);
            let (status, text) = vault.post_raw(path, Some(&value), body.clone()).await;
            assert_eq!(status, 401, "{path}: bad header form");
            assert!(text == UNAUTHORIZED, "{path}: bad header body");
        }
    }
}

#[tokio::test]
async fn auth_failure_does_no_crypto_work() {
    let vault = start_vault().await;
    let caller = vault.callers[0].clone();
    let wrapped = vault.new_key(&caller, "acme").await;
    let ciphertext = vault
        .seal_values(&caller, "acme", &wrapped, &[("email", "user@example.com")])
        .await
        .remove(0);
    let baseline = vault.spy.accesses();
    assert!(
        baseline > 0,
        "the spy sees key work for authenticated requests"
    );

    // Fully valid requests, sent without a valid credential.
    let requests = [
        ("/v1/vault/keys", json!({"tenant": "acme"})),
        (
            "/v1/vault/keys/rewrap",
            json!({"tenant": "acme", "wrapped_key": wrapped}),
        ),
        (
            "/v1/vault/seal",
            json!({"tenant": "acme", "wrapped_key": wrapped,
                "items": [{"field": "email", "value": "user@example.com", "token": true}]}),
        ),
        (
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped,
                "items": [{"field": "email", "ciphertext": ciphertext}]}),
        ),
        (
            "/v1/vault/token",
            json!({"tenant": "acme", "wrapped_key": wrapped,
                "items": [{"field": "email", "value": "user@example.com"}]}),
        ),
    ];
    for (path, body) in &requests {
        let bytes = serde_json::to_vec(body).expect("json");
        let (status, _) = vault.post_raw(path, None, bytes.clone()).await;
        assert_eq!(status, 401);
        for header in BAD_HEADERS {
            let value = header.replace("{token}", &caller.token);
            let (status, _) = vault.post_raw(path, Some(&value), bytes.clone()).await;
            assert_eq!(status, 401);
        }
    }
    assert_eq!(
        vault.spy.accesses(),
        baseline,
        "an unauthenticated request touches no master key"
    );

    // The same requests with the credential do reach the key source.
    for (path, body) in &requests {
        let before = vault.spy.accesses();
        let (status, _) = vault.post(path, Some(&caller.token), body).await;
        assert_eq!(status, 200, "{path}");
        assert!(
            vault.spy.accesses() > before,
            "{path}: key work was counted"
        );
    }
}

#[tokio::test]
async fn healthz_needs_no_auth() {
    let vault = start_vault().await;
    for token in [
        None,
        Some("not-a-configured-token"),
        Some(vault.callers[0].token.as_str()),
    ] {
        let (status, body) = vault.request("GET", "/healthz", token).await;
        assert_eq!(status, 200);
        assert_eq!(body, r#"{"status":"ok"}"#);
    }
    assert_eq!(
        vault.content_type("GET", "/healthz").await.as_deref(),
        Some("application/json")
    );
    assert_eq!(vault.spy.accesses(), 0, "health does no key work");
}

#[tokio::test]
async fn namespace_comes_from_caller() {
    let vault = start_vault().await;
    let a = vault.callers[0].clone();
    let b = vault.callers[1].clone();
    let wrapped = vault.new_key(&a, "acme").await;
    let ciphertext = vault
        .seal_values(&a, "acme", &wrapped, &[("email", "user@example.com")])
        .await
        .remove(0);
    let item = [("email", ciphertext.as_str())];

    // Caller B's valid credential opens nothing of caller A's.
    let (status, body) = vault.open_raw(&b, "acme", &wrapped, &item).await;
    assert_eq!(status, 422);
    assert!(body == cannot_open_body(1));
    let (status, body) = vault
        .post(
            "/v1/vault/keys/rewrap",
            Some(&b.token),
            &json!({"tenant": "acme", "wrapped_key": wrapped}),
        )
        .await;
    assert_eq!(status, 422);
    assert!(body == CANNOT_OPEN_NO_ITEM);
    let (status, _) = vault
        .token_raw(&b, "acme", &wrapped, "email", "user@example.com")
        .await;
    assert_eq!(status, 422);

    // A request body cannot choose a namespace: the key is unknown on every endpoint.
    let with_namespace = [
        (
            "/v1/vault/keys",
            json!({"tenant": "acme", "namespace": a.name}),
        ),
        (
            "/v1/vault/keys/rewrap",
            json!({"tenant": "acme", "wrapped_key": wrapped, "namespace": a.name}),
        ),
        (
            "/v1/vault/seal",
            json!({"tenant": "acme", "wrapped_key": wrapped, "namespace": a.name,
                "items": [{"field": "email", "value": "user@example.com"}]}),
        ),
        (
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped, "namespace": a.name,
                "items": [{"field": "email", "ciphertext": ciphertext}]}),
        ),
        (
            "/v1/vault/open",
            json!({"tenant": "acme", "wrapped_key": wrapped,
                "items": [{"field": "email", "ciphertext": ciphertext, "namespace": a.name}]}),
        ),
        (
            "/v1/vault/token",
            json!({"tenant": "acme", "wrapped_key": wrapped, "namespace": a.name,
                "items": [{"field": "email", "value": "user@example.com"}]}),
        ),
    ];
    for (path, body) in &with_namespace {
        for caller in [&a, &b] {
            let (status, text) = vault.post(path, Some(&caller.token), body).await;
            assert_eq!(status, 400, "{path}");
            assert!(text == INVALID_REQUEST, "{path}");
        }
    }

    // Caller A still opens its own value.
    let (status, _) = vault.open_raw(&a, "acme", &wrapped, &item).await;
    assert_eq!(status, 200);
}
