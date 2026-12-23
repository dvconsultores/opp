//! Compiles the shared harness and checks its own basics (T003).

mod common;

#[tokio::test]
async fn the_harness_starts_a_vault_with_generated_material() {
    let vault = common::start_vault().await;
    assert_eq!(vault.callers.len(), 2);
    assert_ne!(vault.callers[0].token, vault.callers[1].token);
    let (status, body) = vault.request("GET", "/healthz", None).await;
    assert_eq!(status, 200);
    assert_eq!(body, r#"{"status":"ok"}"#);
    let config = common::generated_config();
    assert!(config
        .master_keys
        .starts_with(&format!("{}:", config.active_kid)));
    assert_eq!(config.bearer_token.len(), 43);
}
