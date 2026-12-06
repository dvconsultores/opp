//! The upstream exchange (D9, D11, D12).
//!
//! The deadline and the reply size limit are completed in T015; reading uses
//! `Response::chunk()`, which needs no extra reqwest feature.

use reqwest::Response as UpstreamResponse;

use crate::error;

/// Reads the whole upstream body. On an IO failure, returns a ready 502 reply.
pub async fn read_body(
    mut response: UpstreamResponse,
) -> Result<Vec<u8>, axum::response::Response> {
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
            Ok(None) => return Ok(bytes),
            Err(_) => return Err(error::fixed_response(error::UPSTREAM_UNREACHABLE)),
        }
    }
}
