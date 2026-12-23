//! Master keys, callers and the key-source trait (D3, D4).
//!
//! The only long-lived secrets of the process are the master keys held here, in
//! zeroizing storage. Nothing in this module can print, clone or serialize key bytes.

use zeroize::Zeroizing;

/// The byte length of a master key and of a tenant data key.
pub const KEY_LEN: usize = 32;

/// True when `kid` matches `[A-Za-z0-9_-]{1,32}`.
pub fn is_valid_kid(kid: &str) -> bool {
    (1..=32).contains(&kid.len())
        && kid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A 32-byte master key identified by its `kid`.
///
/// Deliberately not `Clone`, `Debug`, `Display` or `Serialize` (D4).
pub struct MasterKey {
    kid: String,
    key: Zeroizing<[u8; KEY_LEN]>,
}

impl MasterKey {
    /// Builds a master key. `None` when `kid` is not a valid kid.
    pub fn new(kid: &str, key: Zeroizing<[u8; KEY_LEN]>) -> Option<Self> {
        if !is_valid_kid(kid) {
            return None;
        }
        Some(Self {
            kid: kid.to_string(),
            key,
        })
    }

    /// The key identifier.
    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The key bytes, for the vault's own cryptography only.
    pub(crate) fn bytes(&self) -> &[u8; KEY_LEN] {
        &self.key
    }
}

/// A configured caller: its name is its namespace (D9).
pub struct Caller {
    name: String,
    token_hash: [u8; 32],
}

impl Caller {
    /// Builds a caller from its name and the SHA-256 digest of its bearer token.
    pub fn new(name: &str, token_hash: [u8; 32]) -> Self {
        Self {
            name: name.to_string(),
            token_hash,
        }
    }

    /// The caller name, which is the caller's namespace.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The token digest, for constant-time comparison only.
    pub(crate) fn token_hash(&self) -> &[u8; 32] {
        &self.token_hash
    }
}

impl std::fmt::Debug for Caller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The token hash is never printed.
        f.debug_struct("Caller")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Where master keys come from. Only the environment source is built in this spec; a
/// later spec may add another source without changing the handlers (D4).
pub trait MasterKeySource: Send + Sync {
    /// The kid that wraps new data keys.
    fn active_kid(&self) -> &str;
    /// The loaded master key with this kid, if any.
    fn master_key(&self, kid: &str) -> Option<&MasterKey>;
}

/// Master keys loaded from `OPP_VAULT_MASTER_KEYS` at start.
pub struct EnvKeySource {
    keys: Vec<MasterKey>,
    active_kid: String,
}

impl EnvKeySource {
    /// Builds the source. `None` when `active_kid` is not one of `keys`.
    pub fn new(keys: Vec<MasterKey>, active_kid: &str) -> Option<Self> {
        if !keys.iter().any(|key| key.kid() == active_kid) {
            return None;
        }
        Some(Self {
            keys,
            active_kid: active_kid.to_string(),
        })
    }
}

impl MasterKeySource for EnvKeySource {
    fn active_kid(&self) -> &str {
        &self.active_kid
    }

    fn master_key(&self, kid: &str) -> Option<&MasterKey> {
        self.keys.iter().find(|key| key.kid() == kid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(kid: &str, fill: u8) -> MasterKey {
        MasterKey::new(kid, Zeroizing::new([fill; KEY_LEN])).expect("valid kid")
    }

    #[test]
    fn kid_pattern_is_enforced() {
        assert!(is_valid_kid("a"));
        assert!(is_valid_kid("Kid_01-x"));
        assert!(is_valid_kid(&"k".repeat(32)));
        assert!(!is_valid_kid(""));
        assert!(!is_valid_kid(&"k".repeat(33)));
        assert!(!is_valid_kid("a.b"));
        assert!(!is_valid_kid("a:b"));
        assert!(!is_valid_kid("a b"));
        assert!(MasterKey::new("a.b", Zeroizing::new([0; KEY_LEN])).is_none());
    }

    #[test]
    fn the_source_serves_loaded_keys_and_the_active_kid() {
        let source = EnvKeySource::new(vec![key("old", 1), key("new", 2)], "new").expect("source");
        assert_eq!(source.active_kid(), "new");
        assert_eq!(source.master_key("old").map(MasterKey::kid), Some("old"));
        assert_eq!(source.master_key("new").map(MasterKey::kid), Some("new"));
        assert!(source.master_key("missing").is_none());
    }

    #[test]
    fn an_unloaded_active_kid_is_refused() {
        assert!(EnvKeySource::new(vec![key("old", 1)], "new").is_none());
        assert!(EnvKeySource::new(Vec::new(), "new").is_none());
    }

    #[test]
    fn caller_debug_shows_the_name_and_never_the_hash() {
        let caller = Caller::new("caller-a", [0xab; 32]);
        let debug = format!("{caller:?}");
        assert!(debug.contains("caller-a"));
        assert!(!debug.contains("171"));
        assert!(!debug.to_lowercase().contains("ab, "));
        assert!(!debug.contains("token_hash"));
    }
}
