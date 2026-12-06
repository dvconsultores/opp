//! US1 / SC-004: concurrent requests with different maps never mix their values (G3).

mod common;

use common::{assistant_content, client, url};
use serde_json::json;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_maps_do_not_mix() {
    let mut reply = common::Reply::echo();
    // Hold every reply until the mock has seen all 50 requests (D20).
    reply.hold = true;
    let pair = common::start_pair(reply).await;
    let endpoint = url(&pair.server, "/v1/chat/completions");

    let mut handles = Vec::new();
    for index in 0..50usize {
        let endpoint = endpoint.clone();
        handles.push(tokio::spawn(async move {
            let value = format!("Person {index}");
            let body = json!({
                "model": "deepseek-chat",
                "messages": [{"role": "user", "content": value.clone()}],
                "x-opp": {"entities": [{"type": "EMPLOYEE", "value": value}]}
            });
            let payload = serde_json::to_vec(&body).expect("serialize body");
            let response = client()
                .post(endpoint)
                .header("content-type", "application/json")
                .body(payload)
                .send()
                .await
                .expect("send");
            assert_eq!(response.status().as_u16(), 200);
            let bytes = response.bytes().await.expect("reply bytes");
            let reply: serde_json::Value = serde_json::from_slice(&bytes).expect("reply json");
            let content = assistant_content(&reply).to_string();
            // Equality with its own value is the mixing check: any other request's
            // value would have to be a different string.
            assert_eq!(content, value, "request {index} got {content}");
            assert!(
                !content.contains('['),
                "request {index} still has a placeholder: {content}"
            );
        }));
    }

    assert!(
        pair.mock
            .wait_for_captured(50, Duration::from_secs(10))
            .await,
        "the mock did not see 50 requests in flight before any reply"
    );
    pair.mock.release();
    for handle in handles {
        handle.await.expect("join");
    }
}
