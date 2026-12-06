//! The upstream exchange (D9, D11, D12).

use reqwest::Response as UpstreamResponse;

/// Why reading the upstream reply failed.
#[derive(Debug, Clone, Copy)]
pub enum ReadError {
    /// The connection failed or was reset while reading.
    Unreachable,
    /// The reply exceeded the configured limit.
    TooLarge,
}

/// Reads the whole upstream body under `max_bytes`. Reading stops at the limit (D11).
pub async fn read_body(
    mut response: UpstreamResponse,
    max_bytes: usize,
) -> Result<Vec<u8>, ReadError> {
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                bytes.extend_from_slice(&chunk);
                if bytes.len() > max_bytes {
                    return Err(ReadError::TooLarge);
                }
            }
            Ok(None) => return Ok(bytes),
            Err(_) => return Err(ReadError::Unreachable),
        }
    }
}
