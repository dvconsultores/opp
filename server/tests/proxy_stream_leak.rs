//! G2: no declared value in the bytes sent upstream for a stream request.

mod common;

use common::{post_chat, Reply};
use serde_json::json;

#[tokio::test]
async fn no_declared_value_in_streamed_outbound_bytes() {
    let pair = common::start_pair(Reply::sse(&["data: [DONE]\n\n"])).await;
    let body = json!({
        "model": "deepseek-chat", "stream": true,
        "messages": [
            {"role": "system", "content": "You are a payroll assistant for Lumen Foods."},
            {"role": "user", "content": "Summarize Ana Ruiz for November."},
            {"role": "assistant", "content": "Ana Ruiz earned 5200.", "tool_calls": [{
                "id": "call_1", "type": "function",
                "function": {"name": "lookup", "arguments": "{\"employee\":\"Ana Ruiz\",\"company\":\"Lumen Foods\"}"}
            }]},
            {"role": "user", "content": "Rows: {{opp:data:payroll}}"}
        ],
        "x-opp": {
            "entities": [
                {"type": "EMPLOYEE", "value": "Ana Ruiz"},
                {"type": "COMPANY", "value": "Lumen Foods"}
            ],
            "data": {"payroll": {
                "fields": {
                    "name": {"action": "mask", "type": "EMPLOYEE"},
                    "employer": {"action": "mask", "type": "COMPANY"},
                    "salary": {"action": "keep"},
                    "national_id": {"action": "drop"}
                },
                "rows": [{"name": "Ana Ruiz", "employer": "Lumen Foods", "salary": 5200,
                          "national_id": "X-000-TEST"}]
            }}
        }
    });
    let response = post_chat(&pair.server, body, &[]).await;
    assert_eq!(response.status().as_u16(), 200);
    let captured = pair.mock.captured();
    assert_eq!(captured.len(), 1);
    for value in ["Ana Ruiz", "Lumen Foods", "X-000-TEST", "ana ruiz"] {
        assert!(
            !captured[0].contains_ci(value),
            "{value} leaked into the streamed outbound request"
        );
    }
    let text = String::from_utf8_lossy(&captured[0].body);
    assert!(!text.contains("x-opp"));
    assert!(text.contains("[EMPLOYEE_"));
    assert!(text.contains("[COMPANY_"));
}
