mod common;

#[tokio::test]
async fn the_mock_upstream_records_a_request() {
    let mock = common::MockUpstream::start(common::Reply::json(r#"{"choices":[]}"#)).await;
    let response = common::client()
        .post(format!("{}/chat/completions", mock.url))
        .header("authorization", "Bearer test")
        .body(r#"{"messages":[]}"#)
        .send()
        .await
        .expect("send");
    assert_eq!(response.status().as_u16(), 200);
    let captured = mock.captured();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].method, "POST");
    assert!(captured[0].uri.contains("/chat/completions"));
    assert_eq!(captured[0].body, br#"{"messages":[]}"#);
}
