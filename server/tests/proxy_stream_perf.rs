//! SC-007: per-event added latency through the stream, release only.

mod common;

use std::time::{Duration, Instant};

use serde_json::json;

#[tokio::test]
#[ignore = "perf; run with --release -- --ignored perf_stream"]
async fn perf_stream() {
    let events: Vec<String> = (0..100)
        .map(|index| {
            format!(
                "data: {}\n\n",
                json!({"id":"c","object":"chat.completion.chunk","created":1,"model":"m",
                       "choices":[{"index":0,"delta":{"content":format!("t{index} ")},"finish_reason":null}]})
            )
        })
        .chain(std::iter::once("data: [DONE]\n\n".to_string()))
        .collect();
    let refs: Vec<&str> = events.iter().map(String::as_str).collect();
    let pair = common::start_pair(common::Reply::sse(&refs)).await;
    let body = json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [{"role": "user", "content": "hello"}]
    });
    let mut response = common::post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let mut arrivals: Vec<Instant> = Vec::new();
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        arrivals.push(Instant::now());
        bytes.extend_from_slice(&chunk);
        if String::from_utf8_lossy(&bytes).contains("data: [DONE]") {
            break;
        }
    }
    let mut gaps: Vec<Duration> = arrivals.windows(2).map(|pair| pair[1] - pair[0]).collect();
    gaps.sort_unstable();
    let p95 = gaps[(gaps.len() as f64 * 0.95).ceil() as usize - 1];
    println!("p95 = {p95:?} over {} events", gaps.len());
    assert!(p95 < Duration::from_millis(5), "p95 {p95:?}");
}
