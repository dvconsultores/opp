//! US1: the header allowlist in both directions, as exact sets (G1).

mod common;

use std::collections::BTreeSet;

use common::{post_chat, Captured, Reply};
use serde_json::json;

fn names(captured: &Captured) -> BTreeSet<String> {
    captured
        .headers
        .iter()
        .map(|(name, _)| name.clone())
        .collect()
}

fn body_hello() -> serde_json::Value {
    json!({
        "model": "deepseek-chat",
        "messages": [{"role": "user", "content": "hello"}]
    })
}

#[tokio::test]
async fn header_allowlist_both_directions() {
    let mut reply = Reply::json(r#"{"choices":[]}"#);
    reply.extra_headers = vec![
        ("set-cookie".to_string(), "session=1".to_string()),
        ("x-ratelimit-remaining".to_string(), "7".to_string()),
    ];
    let pair = common::start_pair(reply).await;
    let response = post_chat(
        &pair.server,
        body_hello(),
        &[
            ("authorization", "Bearer test-token"),
            ("accept", "application/json"),
            ("cookie", "session=1"),
            ("x-forwarded-for", "203.0.113.9"),
            ("x-custom", "custom"),
        ],
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);

    let captured = pair.mock.captured();
    assert_eq!(captured.len(), 1);
    assert_eq!(
        captured[0].header("authorization"),
        Some("Bearer test-token"),
        "Authorization must pass through unchanged"
    );
    assert_eq!(captured[0].header("content-type"), Some("application/json"));
    assert_eq!(captured[0].header("accept"), Some("application/json"));
    assert_eq!(captured[0].header("cookie"), None, "cookie was forwarded");
    assert_eq!(
        captured[0].header("x-forwarded-for"),
        None,
        "x-forwarded-for was forwarded"
    );
    assert_eq!(
        captured[0].header("x-custom"),
        None,
        "x-custom was forwarded"
    );

    let headers = response.headers();
    assert_eq!(
        headers
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/json")
    );
    assert_eq!(
        headers.get("set-cookie"),
        None,
        "set-cookie reached the caller"
    );
    assert_eq!(
        headers.get("x-ratelimit-remaining"),
        None,
        "rate-limit header reached the caller"
    );
}

#[tokio::test]
async fn upstream_header_set_is_exact() {
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    let response = post_chat(
        &pair.server,
        body_hello(),
        &[
            ("authorization", "Bearer test-token"),
            ("accept", "application/json"),
            ("cookie", "session=1"),
            ("x-forwarded-for", "203.0.113.9"),
            ("x-custom", "custom"),
        ],
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);

    let captured = pair.mock.captured();
    assert_eq!(captured.len(), 1);
    let received = names(&captured[0]);
    // Allowlist plus the framing headers the HTTP client itself generates.
    let allowed: BTreeSet<&str> = [
        "authorization",
        "content-type",
        "accept",
        "host",
        "content-length",
    ]
    .into_iter()
    .collect();
    for name in &received {
        assert!(
            allowed.contains(name.as_str()),
            "unexpected outbound header: {name}"
        );
    }
    for required in ["authorization", "content-type", "accept"] {
        assert!(
            received.contains(required),
            "missing outbound header: {required}"
        );
    }
}

#[tokio::test]
async fn upstream_accept_defaults_to_json_when_caller_sends_none() {
    let pair = common::start_pair(Reply::json(r#"{"choices":[]}"#)).await;
    // A raw client: reqwest always sends its own `accept: */*`, which would count as
    // the caller sending one.
    let status = common::post_without_accept(
        &pair.server,
        r#"{"model":"deepseek-chat","messages":[{"role":"user","content":"hi"}]}"#,
    )
    .await;
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    let captured = pair.mock.captured();
    assert_eq!(
        captured[0].header("accept"),
        Some("application/json"),
        "OPP must set Accept explicitly instead of leaving it to reqwest"
    );
    let received = names(&captured[0]);
    let allowed: BTreeSet<&str> = [
        "authorization",
        "content-type",
        "accept",
        "host",
        "content-length",
    ]
    .into_iter()
    .collect();
    for name in &received {
        assert!(
            allowed.contains(name.as_str()),
            "unexpected outbound header: {name}"
        );
    }
}

#[tokio::test]
async fn caller_header_set_is_exact() {
    let upstream_date = "Mon, 01 Jan 1990 00:00:00 GMT";
    let mut reply = Reply::json(r#"{"choices":[]}"#);
    reply.extra_headers = vec![
        ("date".to_string(), upstream_date.to_string()),
        ("server".to_string(), "upstream-server".to_string()),
        ("set-cookie".to_string(), "session=1".to_string()),
        ("x-ratelimit-remaining".to_string(), "7".to_string()),
    ];
    let pair = common::start_pair(reply).await;
    let response = post_chat(&pair.server, body_hello(), &[]).await;
    assert_eq!(response.status().as_u16(), 200);

    let headers = response.headers();
    let received: BTreeSet<String> = headers
        .iter()
        .map(|(name, _)| name.as_str().to_string())
        .collect();
    // Only OPP's Content-Type plus headers the HTTP layer adds when framing a reply.
    let allowed = ["content-type", "content-length", "date"];
    for name in &received {
        assert!(
            allowed.contains(&name.as_str()),
            "unexpected caller header: {name}"
        );
    }
    assert!(received.contains("content-type"), "content-type missing");
    for leaked in ["server", "set-cookie", "x-ratelimit-remaining"] {
        assert!(!received.contains(leaked), "{leaked} reached the caller");
    }
    if let Some(date) = headers.get("date").and_then(|value| value.to_str().ok()) {
        assert_ne!(date, upstream_date, "the upstream date reached the caller");
    }
}
