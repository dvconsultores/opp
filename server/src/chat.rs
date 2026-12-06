//! The chat-completions handler: parse, mask, forward, restore (D6, D7, D12).
//!
//! The body limit, the `stream` check and the failure classification are completed in
//! T013 and T015; this task implements the valid-request path.

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::Value;

use crate::app::AppState;
use crate::error;
use crate::upstream;

/// `POST /v1/chat/completions`.
pub async fn handler(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => return error::fixed_response(error::INVALID_JSON),
    };
    let settings = opp::Settings {
        strict_fields: state.settings.strict_fields,
    };
    let masked = match opp::mask_request(value, &settings) {
        Ok(masked) => masked,
        Err(err) => return error::core_response(err),
    };
    let payload = match serde_json::to_vec(&masked.body) {
        Ok(payload) => payload,
        Err(_) => return error::fixed_response(error::MASKING_FAILED),
    };
    let Some(endpoint) = state.settings.chat_endpoint() else {
        return error::fixed_response(error::UPSTREAM_UNREACHABLE);
    };
    let mut request = state
        .client
        .post(endpoint)
        .header(header::CONTENT_TYPE, "application/json")
        .body(payload);
    if let Some(value) = headers.get(header::AUTHORIZATION) {
        request = request.header(header::AUTHORIZATION, value.clone());
    }
    // Always set Accept: the caller's value when present, otherwise application/json,
    // so reqwest's vacant-header default (`*/*`) never applies (FR-015).
    let accept = headers
        .get(header::ACCEPT)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("application/json"));
    request = request.header(header::ACCEPT, accept);
    let response = match request.send().await {
        Ok(response) => response,
        Err(_) => return error::fixed_response(error::UPSTREAM_UNREACHABLE),
    };
    let status = response.status();
    let upstream_type = response.headers().get(header::CONTENT_TYPE).cloned();
    let bytes = match upstream::read_body(response).await {
        Ok(bytes) => bytes,
        Err(response) => return response,
    };
    if !status.is_success() {
        return relay(status, bytes, upstream_type);
    }
    let mut value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return error::fixed_response(error::UPSTREAM_INVALID_RESPONSE),
    };
    let _ = opp::restore_response(&mut value, &masked.mapping);
    let restored = match serde_json::to_vec(&value) {
        Ok(restored) => restored,
        Err(_) => return error::fixed_response(error::MASKING_FAILED),
    };
    json_response(status, restored)
}

fn json_response(status: StatusCode, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn relay(status: StatusCode, bytes: Vec<u8>, content_type: Option<HeaderValue>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    if let Some(value) = content_type {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
}
