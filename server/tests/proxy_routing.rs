//! US5: health, 404 and 405 (T018).

mod common;

use common::{client, response_json, url};

#[tokio::test]
async fn healthz_exact_body() {
    let pair = common::start_pair(common::Reply::json("{}")).await;
    let response = client()
        .get(url(&pair.server, "/healthz"))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/json")
    );
    let bytes = response.bytes().await.expect("body");
    assert_eq!(bytes.as_ref(), br#"{"status":"ok"}"#);
}

#[tokio::test]
async fn unknown_path_404() {
    let pair = common::start_pair(common::Reply::json("{}")).await;
    let response = client()
        .get(url(&pair.server, "/nope"))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 404);
    let value = response_json(response).await;
    assert_eq!(value["error"]["code"], "not_found");
    assert_eq!(value["error"]["type"], "opp_error");
}

#[tokio::test]
async fn wrong_method_405() {
    let pair = common::start_pair(common::Reply::json("{}")).await;

    let response = client()
        .post(url(&pair.server, "/healthz"))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 405);
    let value = response_json(response).await;
    assert_eq!(value["error"]["code"], "method_not_allowed");

    let response = client()
        .get(url(&pair.server, "/v1/chat/completions"))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 405);

    // axum serves HEAD on GET routes by default; D15 pins 405, so an explicit HEAD
    // handler must win.
    let response = client()
        .head(url(&pair.server, "/healthz"))
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 405, "HEAD /healthz must be 405");
}
