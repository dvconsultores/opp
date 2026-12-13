//! OPP (OpenPrivacyProxy) masking core.
//!
//! Replaces caller-declared sensitive values with typed placeholders before a chat
//! request leaves the network, and restores them in the response. Stateless: the mapping
//! lives for one request and is zeroized when it is dropped.

use std::fmt;

use serde_json::Value;

mod error;
mod map;
mod mapping;
mod mask;
mod placeholder;
mod restore;
mod stream;
mod text;

pub use error::{OppError, Position, Reason};
pub use mapping::Mapping;
pub use stream::{StreamField, StreamKey, StreamRestorer};

/// Deployment settings that affect masking.
#[derive(Debug, Clone, Copy, Default)]
pub struct Settings {
    /// Reject a row that has a field with no declared action instead of masking it.
    pub strict_fields: bool,
}

/// Non-sensitive counters, safe to log (constitution VII, FR-033).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Messages in the request.
    pub messages: usize,
    /// Entries in the mapping.
    pub entities: usize,
    /// Declared data blocks.
    pub blocks: usize,
    /// Field rules across all blocks.
    pub fields: usize,
    /// Rows across all blocks.
    pub rows: usize,
}

/// Result of masking a request.
pub struct Masked {
    /// The body to send upstream. It has no `x-opp` key.
    pub body: Value,
    /// Placeholder↔value pairs for restoring the response. Keep until then, then drop.
    pub mapping: Mapping,
    /// Counts for logging.
    pub counts: Counts,
}

impl fmt::Debug for Masked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Masked")
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}

/// Masks a chat request body.
///
/// Consumes the body: on error nothing remains that could be forwarded upstream.
pub fn mask_request(body: Value, settings: &Settings) -> Result<Masked, OppError> {
    mask::mask(body, settings)
}

/// Restores this request's placeholders in a complete (non-streaming) response.
///
/// Returns the number of replacements made. A placeholder that is not in the mapping is
/// left untouched; this function never fails.
pub fn restore_response(body: &mut Value, mapping: &Mapping) -> usize {
    restore::restore(body, mapping)
}
