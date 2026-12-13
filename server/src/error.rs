//! Fixed proxy errors (D14) and the error body builder.
//!
//! Every body uses the 001 shape `{"error":{"type":"opp_error","code":…,"message":…,
//! "position":…}}` with a fixed message and never echoes input.

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use opp::OppError;
use serde_json::{json, Value};

/// A fixed proxy error: status, code and message from contracts/http.md.
#[derive(Debug, Clone, Copy)]
pub struct Fixed {
    /// HTTP status.
    pub status: u16,
    /// Stable machine-readable code.
    pub code: &'static str,
    /// Fixed human-readable message.
    pub message: &'static str,
}

/// Request body over the configured limit.
pub const BODY_TOO_LARGE: Fixed = Fixed {
    status: 413,
    code: "body_too_large",
    message: "request body exceeds the configured limit",
};
/// Body is not valid JSON.
pub const INVALID_JSON: Fixed = Fixed {
    status: 400,
    code: "invalid_json",
    message: "request body is not valid JSON",
};
/// Top-level `stream` is true.
pub const STREAMING_NOT_SUPPORTED: Fixed = Fixed {
    status: 400,
    code: "streaming_not_supported",
    message: "streaming is not supported; omit stream or set it to false",
};
/// Upstream could not be reached.
pub const UPSTREAM_UNREACHABLE: Fixed = Fixed {
    status: 502,
    code: "upstream_unreachable",
    message: "the upstream could not be reached",
};
/// Upstream did not answer in time.
pub const UPSTREAM_TIMEOUT: Fixed = Fixed {
    status: 504,
    code: "upstream_timeout",
    message: "the upstream did not answer in time",
};
/// A 2xx reply that is not valid JSON.
pub const UPSTREAM_INVALID_RESPONSE: Fixed = Fixed {
    status: 502,
    code: "upstream_invalid_response",
    message: "the upstream reply is not valid JSON",
};
/// Upstream reply over the configured limit.
pub const UPSTREAM_BODY_TOO_LARGE: Fixed = Fixed {
    status: 502,
    code: "upstream_body_too_large",
    message: "the upstream reply exceeds the configured limit",
};
/// Unknown path.
pub const NOT_FOUND: Fixed = Fixed {
    status: 404,
    code: "not_found",
    message: "no such endpoint",
};
/// Wrong method for a known path.
pub const METHOD_NOT_ALLOWED: Fixed = Fixed {
    status: 405,
    code: "method_not_allowed",
    message: "method not allowed for this endpoint",
};
/// Audio transcription is not configured.
pub const TRANSCRIPTION_NOT_CONFIGURED: Fixed = Fixed {
    status: 503,
    code: "transcription_not_configured",
    message: "audio transcription is not configured",
};
/// Audio over the configured limit.
pub const AUDIO_TOO_LARGE: Fixed = Fixed {
    status: 413,
    code: "audio_too_large",
    message: "audio exceeds the configured limit",
};
/// Not a multipart form-data request.
pub const INVALID_AUDIO_REQUEST: Fixed = Fixed {
    status: 400,
    code: "invalid_audio_request",
    message: "audio requests must be multipart form-data with a boundary",
};
/// Request id generation failed (the only 500).
pub const MASKING_FAILED: Fixed = Fixed {
    status: 500,
    code: "masking_failed",
    message: "masking could not be completed; nothing was forwarded",
};

/// Builds the error object.
pub fn error_json(code: &str, message: &str, position: Option<&str>) -> Value {
    match position {
        Some(position) => json!({
            "error": {"type": "opp_error", "code": code, "message": message, "position": position}
        }),
        None => json!({
            "error": {"type": "opp_error", "code": code, "message": message}
        }),
    }
}

/// Builds the body of a fixed error.
pub fn fixed_body(fixed: Fixed) -> Value {
    error_json(fixed.code, fixed.message, None)
}

/// A JSON response with exactly `Content-Type: application/json` and the given status.
pub fn json_response(status: StatusCode, body: Value) -> Response {
    let bytes = serde_json::to_vec(&body).unwrap_or_default();
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

/// A response carrying a fixed error.
pub fn fixed_response(fixed: Fixed) -> Response {
    let status = StatusCode::from_u16(fixed.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    json_response(status, fixed_body(fixed))
}

/// A response carrying a masking-core rejection: its status, code, message and position.
pub fn core_response(error: OppError) -> Response {
    let status = StatusCode::from_u16(error.reason.status()).unwrap_or(StatusCode::BAD_REQUEST);
    let position = error.position.map(|position| position.to_string());
    let body = error_json(
        error.reason.code(),
        error.reason.message(),
        position.as_deref(),
    );
    json_response(status, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use opp::{Position, Reason};

    async fn body_of(response: Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("body");
        serde_json::from_slice(&bytes).expect("json body")
    }

    #[test]
    fn every_fixed_code_matches_the_contract() {
        let table: [(Fixed, u16, &str, &str); 13] = [
            (
                BODY_TOO_LARGE,
                413,
                "body_too_large",
                "request body exceeds the configured limit",
            ),
            (
                INVALID_JSON,
                400,
                "invalid_json",
                "request body is not valid JSON",
            ),
            (
                STREAMING_NOT_SUPPORTED,
                400,
                "streaming_not_supported",
                "streaming is not supported; omit stream or set it to false",
            ),
            (
                UPSTREAM_UNREACHABLE,
                502,
                "upstream_unreachable",
                "the upstream could not be reached",
            ),
            (
                UPSTREAM_TIMEOUT,
                504,
                "upstream_timeout",
                "the upstream did not answer in time",
            ),
            (
                UPSTREAM_INVALID_RESPONSE,
                502,
                "upstream_invalid_response",
                "the upstream reply is not valid JSON",
            ),
            (
                UPSTREAM_BODY_TOO_LARGE,
                502,
                "upstream_body_too_large",
                "the upstream reply exceeds the configured limit",
            ),
            (NOT_FOUND, 404, "not_found", "no such endpoint"),
            (
                METHOD_NOT_ALLOWED,
                405,
                "method_not_allowed",
                "method not allowed for this endpoint",
            ),
            (
                MASKING_FAILED,
                500,
                "masking_failed",
                "masking could not be completed; nothing was forwarded",
            ),
            (
                TRANSCRIPTION_NOT_CONFIGURED,
                503,
                "transcription_not_configured",
                "audio transcription is not configured",
            ),
            (
                AUDIO_TOO_LARGE,
                413,
                "audio_too_large",
                "audio exceeds the configured limit",
            ),
            (
                INVALID_AUDIO_REQUEST,
                400,
                "invalid_audio_request",
                "audio requests must be multipart form-data with a boundary",
            ),
        ];
        for (fixed, status, code, message) in table {
            assert_eq!(fixed.status, status);
            assert_eq!(fixed.code, code);
            assert_eq!(fixed.message, message);
            assert_eq!(fixed_body(fixed)["error"]["code"], code);
            assert_eq!(fixed_body(fixed)["error"]["message"], message);
            assert_eq!(fixed_body(fixed)["error"]["type"], "opp_error");
            assert!(fixed_body(fixed)["error"].get("position").is_none());
        }
    }

    #[tokio::test]
    async fn fixed_response_has_status_and_body() {
        let response = fixed_response(BODY_TOO_LARGE);
        assert_eq!(response.status().as_u16(), 413);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let body = body_of(response).await;
        assert_eq!(body["error"]["code"], "body_too_large");
        assert!(body["error"].get("position").is_none());
    }

    #[tokio::test]
    async fn core_response_carries_code_message_and_position() {
        let response = core_response(OppError {
            reason: Reason::UnknownBlock,
            position: Some(Position::Message(3)),
        });
        assert_eq!(response.status().as_u16(), 400);
        let body = body_of(response).await;
        assert_eq!(body["error"]["code"], "unknown_block");
        assert_eq!(
            body["error"]["message"],
            "a marker refers to a data block that is not declared"
        );
        assert_eq!(body["error"]["position"], "message 3");
    }

    #[tokio::test]
    async fn core_response_maps_500_and_omits_absent_position() {
        let response = core_response(OppError {
            reason: Reason::MaskingFailed,
            position: None,
        });
        assert_eq!(response.status().as_u16(), 500);
        let body = body_of(response).await;
        assert_eq!(body["error"]["code"], "masking_failed");
        assert!(body["error"].get("position").is_none());
    }
}
