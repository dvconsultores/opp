//! SC-009: the 001 SC-006 workload through OPP, 100 sequential requests, p95 < 50 ms.

mod common;

use std::time::{Duration, Instant};

use serde_json::json;

#[tokio::test]
#[ignore = "perf; run with --release -- --ignored perf_proxy"]
async fn perf_proxy_001_workload() {
    let mut entities = Vec::new();
    for index in 1..=200 {
        entities.push(json!({"type": "EMPLOYEE", "value": format!("Person {index}")}));
    }
    let mut rows = Vec::new();
    for index in 1..=1_000 {
        rows.push(json!({
            "name": format!("Person {}", (index % 200) + 1),
            "salary": 1_000 + index,
            "note": "ok"
        }));
    }
    let mut messages = Vec::new();
    for index in 1..=50 {
        let who = (index % 200) + 1;
        let content = if index == 1 {
            format!("Person {who} said hello. Rows: {{{{opp:data:payroll}}}}")
        } else {
            format!("Person {who} said hello again.")
        };
        messages.push(json!({"role": "user", "content": content}));
    }
    let body = json!({
        "model": "deepseek-chat",
        "messages": messages,
        "x-opp": {
            "entities": entities,
            "data": {"payroll": {
                "fields": {
                    "name": {"action": "mask", "type": "EMPLOYEE"},
                    "salary": {"action": "keep"},
                    "note": {"action": "keep"}
                },
                "rows": rows
            }}
        }
    });
    let payload = serde_json::to_vec(&body).expect("serialize");

    let pair = common::start_pair(common::Reply::json(
        r#"{"choices":[{"message":{"role":"assistant","content":"ok"}}]}"#,
    ))
    .await;
    let endpoint = common::url(&pair.server, "/v1/chat/completions");
    let client = common::client();

    let mut samples = Vec::with_capacity(100);
    for _ in 0..100 {
        let started = Instant::now();
        let response = client
            .post(&endpoint)
            .header("content-type", "application/json")
            .body(payload.clone())
            .send()
            .await
            .expect("send");
        assert_eq!(response.status().as_u16(), 200);
        let _ = response.bytes().await.expect("body");
        samples.push(started.elapsed());
    }
    samples.sort_unstable();
    let p95 = samples[(samples.len() as f64 * 0.95).ceil() as usize - 1];
    println!("p95 = {p95:?} over {} requests", samples.len());
    assert!(
        p95 < Duration::from_millis(50),
        "p95 {p95:?} exceeded 50 ms"
    );
}
