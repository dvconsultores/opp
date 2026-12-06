//! US1: the reply comes back restored.

mod common;

use common::{assistant_content, post_chat};
use serde_json::json;

#[tokio::test]
async fn response_is_restored() {
    let pair = common::start_pair(common::Reply::echo()).await;
    let body = json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "Hello Ana Ruiz"}],
        "x-opp": {"entities": [{"type": "EMPLOYEE", "value": "Ana Ruiz"}]}
    });
    let response = post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let bytes = response.bytes().await.expect("reply bytes");
    let reply: serde_json::Value = serde_json::from_slice(&bytes).expect("reply json");
    assert_eq!(assistant_content(&reply), "Hello Ana Ruiz");
    let captured = pair.mock.captured();
    assert!(!captured[0].contains_ci("Ana Ruiz"));
    assert!(String::from_utf8_lossy(&captured[0].body).contains("[EMPLOYEE_"));
}
