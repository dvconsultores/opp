//! Fixed errors and the single error-body builder (D13, D15, contracts/http.md).
//!
//! Every error body is produced by [`VaultError::body`]. No error carries input: the
//! only variable part of any body is the 1-based `item` of a batch `cannot_open`.

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;

/// Every error the vault can answer with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultError {
    /// 400: the request failed structural validation.
    InvalidRequest,
    /// 401: no valid caller credential.
    Unauthorized,
    /// 413: the body is over the configured limit.
    TooLarge,
    /// 422: an unwrap or open failed. `item` is the 1-based index of the first failing
    /// item on a batch endpoint and `None` on `rewrap`.
    CannotOpen {
        /// 1-based index of the first failing batch item.
        item: Option<usize>,
    },
    /// 500: anything else.
    Internal,
    /// 404: unknown path.
    NotFound,
    /// 405: wrong method on a known path.
    MethodNotAllowed,
}

/// The fixed error code attached to an error response, for the request log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorCode(pub &'static str);

impl VaultError {
    /// The HTTP status.
    pub fn status(&self) -> u16 {
        match self {
            Self::InvalidRequest => 400,
            Self::Unauthorized => 401,
            Self::TooLarge => 413,
            Self::CannotOpen { .. } => 422,
            Self::Internal => 500,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
        }
    }

    /// The fixed code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::Unauthorized => "unauthorized",
            Self::TooLarge => "too_large",
            Self::CannotOpen { .. } => "cannot_open",
            Self::Internal => "internal",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
        }
    }

    /// The fixed message.
    pub fn message(&self) -> &'static str {
        match self {
            Self::InvalidRequest => "request is invalid",
            Self::Unauthorized => "caller is not authorized",
            Self::TooLarge => "request body exceeds the configured limit",
            Self::CannotOpen { .. } => "value cannot be opened",
            Self::Internal => "internal error",
            Self::NotFound => "no such endpoint",
            Self::MethodNotAllowed => "method not allowed for this endpoint",
        }
    }

    /// The one error-body builder. Codes and messages are fixed ASCII without characters
    /// that need JSON escaping, so the body is assembled directly.
    pub fn body(&self) -> String {
        let mut body = String::with_capacity(96);
        body.push_str(r#"{"error":{"code":""#);
        body.push_str(self.code());
        body.push_str(r#"","message":""#);
        body.push_str(self.message());
        body.push('"');
        if let Self::CannotOpen { item: Some(item) } = self {
            body.push_str(r#","item":"#);
            body.push_str(&item.to_string());
        }
        body.push_str("}}");
        body
    }

    /// The HTTP response: status, `Content-Type: application/json`, the fixed body.
    pub fn response(&self) -> Response {
        let mut response = Response::new(Body::from(self.body()));
        *response.status_mut() =
            StatusCode::from_u16(self.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        response.extensions_mut().insert(ErrorCode(self.code()));
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [VaultError; 8] = [
        VaultError::InvalidRequest,
        VaultError::Unauthorized,
        VaultError::TooLarge,
        VaultError::CannotOpen { item: None },
        VaultError::CannotOpen { item: Some(1) },
        VaultError::Internal,
        VaultError::NotFound,
        VaultError::MethodNotAllowed,
    ];

    #[test]
    fn every_code_status_and_message_matches_the_contract() {
        let table = [
            (
                VaultError::InvalidRequest,
                400,
                "invalid_request",
                "request is invalid",
            ),
            (
                VaultError::Unauthorized,
                401,
                "unauthorized",
                "caller is not authorized",
            ),
            (
                VaultError::TooLarge,
                413,
                "too_large",
                "request body exceeds the configured limit",
            ),
            (
                VaultError::CannotOpen { item: None },
                422,
                "cannot_open",
                "value cannot be opened",
            ),
            (VaultError::Internal, 500, "internal", "internal error"),
            (VaultError::NotFound, 404, "not_found", "no such endpoint"),
            (
                VaultError::MethodNotAllowed,
                405,
                "method_not_allowed",
                "method not allowed for this endpoint",
            ),
        ];
        for (error, status, code, message) in table {
            assert_eq!(error.status(), status);
            assert_eq!(error.code(), code);
            assert_eq!(error.message(), message);
        }
    }

    #[test]
    fn the_body_has_exactly_the_fixed_shape() {
        assert_eq!(
            VaultError::InvalidRequest.body(),
            r#"{"error":{"code":"invalid_request","message":"request is invalid"}}"#
        );
        for error in ALL {
            let value: serde_json::Value = serde_json::from_str(&error.body()).expect("json");
            let root = value.as_object().expect("object");
            assert_eq!(root.len(), 1);
            let inner = root["error"].as_object().expect("error object");
            let expected = if matches!(error, VaultError::CannotOpen { item: Some(_) }) {
                3
            } else {
                2
            };
            assert_eq!(inner.len(), expected);
            assert_eq!(inner["code"], error.code());
            assert_eq!(inner["message"], error.message());
        }
    }

    #[test]
    fn cannot_open_bodies_differ_only_in_item() {
        let first = VaultError::CannotOpen { item: Some(1) }.body();
        let seventh = VaultError::CannotOpen { item: Some(7) }.body();
        assert_eq!(
            first,
            r#"{"error":{"code":"cannot_open","message":"value cannot be opened","item":1}}"#
        );
        assert_eq!(first.replace("\"item\":1", "\"item\":7"), seventh);
        assert_eq!(first, VaultError::CannotOpen { item: Some(1) }.body());
    }

    #[test]
    fn rewrap_cannot_open_has_no_item() {
        let body = VaultError::CannotOpen { item: None }.body();
        assert_eq!(
            body,
            r#"{"error":{"code":"cannot_open","message":"value cannot be opened"}}"#
        );
        assert!(!body.contains("item"));
    }

    #[test]
    fn only_batch_cannot_open_carries_an_item() {
        for error in ALL {
            let has_item = error.body().contains("\"item\"");
            assert_eq!(
                has_item,
                matches!(error, VaultError::CannotOpen { item: Some(_) })
            );
        }
    }

    #[test]
    fn the_response_carries_status_content_type_and_code() {
        for error in ALL {
            let response = error.response();
            assert_eq!(response.status().as_u16(), error.status());
            assert_eq!(
                response.headers().get(header::CONTENT_TYPE),
                Some(&HeaderValue::from_static("application/json"))
            );
            assert_eq!(
                response.extensions().get::<ErrorCode>(),
                Some(&ErrorCode(error.code()))
            );
        }
    }
}
