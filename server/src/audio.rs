//! Audio transcription relay (005): the multipart body stays opaque bytes.

use axum::body::{Body, Bytes};
use axum::extract::rejection::BytesRejection;
use axum::extract::{Extension, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;

use crate::app::AppState;
use crate::error;
use crate::logging::{RequestMeta, StreamHandover};
use crate::upstream;

/// `POST /v1/audio/transcriptions`.
pub async fn handler(
    State(state): State<AppState>,
    _handover: Extension<StreamHandover>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut meta = RequestMeta {
        req_bytes: declared,
        ..RequestMeta::default()
    };
    let Some(endpoint) = state.settings.transcription_endpoint() else {
        return finish(
            error::fixed_response(error::TRANSCRIPTION_NOT_CONFIGURED),
            meta,
        );
    };
    let Some(content_type) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            let media_type = value.split(';').next().unwrap_or_default().trim();
            media_type.eq_ignore_ascii_case("multipart/form-data") && value.contains("boundary=")
        })
        .map(str::to_string)
    else {
        return finish(error::fixed_response(error::INVALID_AUDIO_REQUEST), meta);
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
                    error::fixed_response(error::AUDIO_TOO_LARGE)
                } else {
                    error::fixed_response(error::INVALID_AUDIO_REQUEST)
                },
                meta,
            );
        }
    };
    meta.upstream_host = endpoint.host_str().map(str::to_string);
    let mut request = state
        .client
        .post(endpoint)
        .header(header::CONTENT_TYPE, content_type)
        .body(body);
    if let Some(value) = headers.get("x-opp-transcription-authorization") {
        request = request.header(header::AUTHORIZATION, value.clone());
    }
    let accept = headers
        .get(header::ACCEPT)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("*/*"));
    request = request.header(header::ACCEPT, accept);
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
        match tokio::time::timeout(state.settings.transcription_timeout, exchange).await {
            Err(_) => return finish(error::fixed_response(error::UPSTREAM_TIMEOUT), meta),
            Ok(Err(ExchangeError::TooLarge)) => {
                return finish(error::fixed_response(error::UPSTREAM_BODY_TOO_LARGE), meta)
            }
            Ok(Err(ExchangeError::Unreachable)) => {
                return finish(error::fixed_response(error::UPSTREAM_UNREACHABLE), meta)
            }
            Ok(Ok(exchange)) => exchange,
        };
    if status.is_success() {
        let is_sse = upstream_type
            .as_ref()
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value
                    .split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("text/event-stream")
            });
        if is_sse {
            return finish(
                error::fixed_response(error::UPSTREAM_INVALID_RESPONSE),
                meta,
            );
        }
    }
    let mut reply = Response::new(Body::from(bytes));
    *reply.status_mut() = status;
    if let Some(value) = upstream_type {
        reply.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    finish(reply, meta)
}

fn finish(mut response: Response, meta: RequestMeta) -> Response {
    response.extensions_mut().insert(meta);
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
