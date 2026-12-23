//! The chat-completions handler: parse, mask, forward, restore (D6, D7, D12).

use axum::body::{Body, Bytes};
use axum::extract::rejection::BytesRejection;
use axum::extract::{Extension, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::Value;

use crate::app::AppState;
use crate::error;
use crate::logging::{RequestMeta, StreamHandover};
use crate::upstream;

/// `POST /v1/chat/completions`.
pub async fn handler(
    State(state): State<AppState>,
    handover: Extension<StreamHandover>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    // The body limit is enforced while reading, before parsing (FR-005); a rejection
    // with status 413 is the configured limit, anything else is an unreadable body.
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut meta = RequestMeta {
        req_bytes: declared,
        ..RequestMeta::default()
    };
    let body = match body {
        Ok(body) => {
            meta.req_bytes = body.len();
            body
        }
        Err(rejection) => {
            let status = axum::response::IntoResponse::into_response(rejection).status();
            return finish(
                if status == StatusCode::PAYLOAD_TOO_LARGE {
                    error::fixed_response(error::BODY_TOO_LARGE)
                } else {
                    error::fixed_response(error::INVALID_JSON)
                },
                meta,
            );
        }
    };
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => return finish(error::fixed_response(error::INVALID_JSON), meta),
    };
    let settings = opp::Settings {
        strict_fields: state.settings.strict_fields,
    };
    let masked = match opp::mask_request(value, &settings) {
        Ok(masked) => masked,
        Err(err) => return finish(error::core_response(err), meta),
    };
    meta.counts = Some(masked.counts);
    let payload = match serde_json::to_vec(&masked.body) {
        Ok(payload) => payload,
        Err(_) => return finish(error::fixed_response(error::MASKING_FAILED), meta),
    };
    if masked.body.get("stream").and_then(Value::as_bool) == Some(true) {
        return crate::stream::start(
            &state.client,
            &state.settings,
            &headers,
            payload,
            masked,
            &handover.0,
            meta.req_bytes,
        )
        .await;
    }
    let Some(endpoint) = state.settings.chat_endpoint() else {
        return finish(error::fixed_response(error::UPSTREAM_UNREACHABLE), meta);
    };
    meta.upstream_host = endpoint.host_str().map(str::to_string);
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
    // One deadline covers the whole exchange: send, headers, body to the end (FR-013).
    let exchange = async {
        let response = request
            .send()
            .await
            .map_err(|_| ExchangeError::Unreachable)?;
        let status = response.status();
        let upstream_type = response.headers().get(header::CONTENT_TYPE).cloned();
        let bytes = upstream::read_body(response, state.settings.max_upstream_body_bytes)
            .await
            .map_err(ExchangeError::from)?;
        Ok::<_, ExchangeError>((status, upstream_type, bytes))
    };
    let (status, upstream_type, bytes) =
        match tokio::time::timeout(state.settings.upstream_timeout, exchange).await {
            Err(_) => return finish(error::fixed_response(error::UPSTREAM_TIMEOUT), meta),
            Ok(Err(ExchangeError::TooLarge)) => {
                return finish(error::fixed_response(error::UPSTREAM_BODY_TOO_LARGE), meta)
            }
            Ok(Err(ExchangeError::Unreachable)) => {
                return finish(error::fixed_response(error::UPSTREAM_UNREACHABLE), meta)
            }
            Ok(Ok(exchange)) => exchange,
        };
    if !status.is_success() {
        return finish(relay(status, bytes, upstream_type), meta);
    }
    let mut value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => {
            return finish(
                error::fixed_response(error::UPSTREAM_INVALID_RESPONSE),
                meta,
            )
        }
    };
    let _ = opp::restore_response(&mut value, &masked.mapping);
    let restored = match serde_json::to_vec(&value) {
        Ok(restored) => restored,
        Err(_) => return finish(error::fixed_response(error::MASKING_FAILED), meta),
    };
    finish(json_response(status, restored), meta)
}

fn finish(mut response: Response, meta: RequestMeta) -> Response {
    response.extensions_mut().insert(meta);
    response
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

#[derive(Debug, Clone, Copy)]
enum ExchangeError {
    Unreachable,
    TooLarge,
}

impl From<upstream::ReadError> for ExchangeError {
    fn from(error: upstream::ReadError) -> Self {
        match error {
            upstream::ReadError::Unreachable => Self::Unreachable,
            upstream::ReadError::TooLarge => Self::TooLarge,
        }
    }
}
