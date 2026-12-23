//! `OPP_VAULT_*` configuration (D3, contracts/http.md "Configuration").
//!
//! Only the eight `OPP_VAULT_` variables are read. Every failure is a fixed message that
//! names the variable and the rule, never the value.

use std::ffi::OsString;
use std::net::SocketAddr;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use zeroize::Zeroizing;

use crate::keys::{is_valid_kid, Caller, MasterKey, KEY_LEN};

/// `OPP_VAULT_BIND`
pub const BIND: &str = "OPP_VAULT_BIND";
/// `OPP_VAULT_MASTER_KEYS`
pub const MASTER_KEYS: &str = "OPP_VAULT_MASTER_KEYS";
/// `OPP_VAULT_ACTIVE_KID`
pub const ACTIVE_KID: &str = "OPP_VAULT_ACTIVE_KID";
/// `OPP_VAULT_CALLERS`
pub const CALLERS: &str = "OPP_VAULT_CALLERS";
/// `OPP_VAULT_MAX_ITEMS`
pub const MAX_ITEMS: &str = "OPP_VAULT_MAX_ITEMS";
/// `OPP_VAULT_MAX_VALUE_BYTES`
pub const MAX_VALUE_BYTES: &str = "OPP_VAULT_MAX_VALUE_BYTES";
/// `OPP_VAULT_MAX_BODY_BYTES`
pub const MAX_BODY_BYTES: &str = "OPP_VAULT_MAX_BODY_BYTES";
/// `OPP_VAULT_LOG_LEVEL`
pub const LOG_LEVEL: &str = "OPP_VAULT_LOG_LEVEL";

/// The configured log level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    /// Only errors.
    Error,
    /// Errors and warnings.
    Warn,
    /// Everything the vault logs, including request lines (the most verbose level).
    Info,
}

impl LogLevel {
    /// The configuration spelling.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
        }
    }
}

/// The request limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Maximum items per batch.
    pub max_items: usize,
    /// Maximum UTF-8 byte length of one value.
    pub max_value_bytes: usize,
    /// Maximum request body size in bytes.
    pub max_body_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_items: 2000,
            max_value_bytes: 65536,
            max_body_bytes: 8_388_608,
        }
    }
}

/// The validated configuration, built once at start.
pub struct Config {
    /// Listen address.
    pub bind: SocketAddr,
    /// Loaded master keys (at least one, unique kids).
    pub master_keys: Vec<MasterKey>,
    /// The kid that wraps new data keys; one of `master_keys`.
    pub active_kid: String,
    /// Configured callers (at least one, unique names and hashes).
    pub callers: Vec<Caller>,
    /// Request limits.
    pub limits: Limits,
    /// Log level.
    pub log_level: LogLevel,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // No key material, token hash or kid list is printed.
        f.debug_struct("Config")
            .field("bind", &self.bind)
            .field("master_keys", &self.master_keys.len())
            .field("callers", &self.callers.len())
            .field("limits", &self.limits)
            .field("log_level", &self.log_level)
            .finish_non_exhaustive()
    }
}

/// A startup configuration error: the variable and, for a present invalid value, the
/// fixed reason. It never carries the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigError {
    /// The variable at fault.
    pub variable: &'static str,
    /// `None` when the required variable is absent or empty.
    pub reason: Option<&'static str>,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.reason {
            None => write!(f, "opp-vault: missing {}", self.variable),
            Some(reason) => write!(
                f,
                "opp-vault: invalid value for {}: {}",
                self.variable, reason
            ),
        }
    }
}

fn invalid(variable: &'static str, reason: &'static str) -> ConfigError {
    ConfigError {
        variable,
        reason: Some(reason),
    }
}

const UTF8: &str = "must be valid UTF-8";
const POSITIVE: &str = "must be a positive integer";
const KEY_ENTRIES: &str = "must be comma-separated kid:base64 entries";
const KID_RULE: &str = "kid must be 1 to 32 characters of [A-Za-z0-9_-]";
const KEY_RULE: &str = "each master key must be exactly 32 bytes of base64";
const KIDS_UNIQUE: &str = "kids must be unique";
const ACTIVE_RULE: &str = "must name a loaded master key";
const CALLER_ENTRIES: &str = "must be comma-separated name:sha256hex entries";
const NAME_RULE: &str = "caller name must be 1 to 32 characters of [a-z0-9-]";
const HASH_RULE: &str = "caller hash must be 64 lowercase hex characters";
const NAMES_UNIQUE: &str = "caller names must be unique";
const HASHES_UNIQUE: &str = "caller hashes must be unique";

/// Reads the configuration from the process environment.
pub fn from_env() -> Result<Config, ConfigError> {
    from_lookup(|name| std::env::var_os(name))
}

/// Reads the configuration through `get`, which returns the raw value of a variable.
pub fn from_lookup(get: impl Fn(&str) -> Option<OsString>) -> Result<Config, ConfigError> {
    // The raw text is held in a zeroizing buffer; the process environment itself is not
    // under the vault's control.
    let text = |variable: &'static str| -> Result<Option<Zeroizing<String>>, ConfigError> {
        match get(variable) {
            None => Ok(None),
            Some(raw) => match raw.into_string() {
                Ok(value) => Ok(Some(Zeroizing::new(value))),
                Err(_) => Err(invalid(variable, UTF8)),
            },
        }
    };
    let required = |variable: &'static str| -> Result<Zeroizing<String>, ConfigError> {
        match text(variable)? {
            Some(value) if !value.is_empty() => Ok(value),
            _ => Err(ConfigError {
                variable,
                reason: None,
            }),
        }
    };

    let bind = match text(BIND)? {
        None => SocketAddr::from(([127, 0, 0, 1], 8090)),
        Some(value) => value
            .parse::<SocketAddr>()
            .map_err(|_| invalid(BIND, "must be a socket address"))?,
    };

    let master_keys = parse_master_keys(&required(MASTER_KEYS)?)?;

    let active_kid = required(ACTIVE_KID)?;
    if !master_keys
        .iter()
        .any(|key| key.kid() == active_kid.as_str())
    {
        return Err(invalid(ACTIVE_KID, ACTIVE_RULE));
    }

    let callers = parse_callers(&required(CALLERS)?)?;

    let defaults = Limits::default();
    let positive = |variable: &'static str, default: usize| -> Result<usize, ConfigError> {
        match text(variable)? {
            None => Ok(default),
            Some(value) => parse_positive(&value).ok_or(invalid(variable, POSITIVE)),
        }
    };
    let limits = Limits {
        max_items: positive(MAX_ITEMS, defaults.max_items)?,
        max_value_bytes: positive(MAX_VALUE_BYTES, defaults.max_value_bytes)?,
        max_body_bytes: positive(MAX_BODY_BYTES, defaults.max_body_bytes)?,
    };

    let log_level = match text(LOG_LEVEL)? {
        None => LogLevel::Info,
        Some(value) => match value.as_str() {
            "error" => LogLevel::Error,
            "warn" => LogLevel::Warn,
            "info" => LogLevel::Info,
            _ => return Err(invalid(LOG_LEVEL, "must be error, warn or info")),
        },
    };

    Ok(Config {
        bind,
        master_keys,
        active_kid: active_kid.as_str().to_string(),
        callers,
        limits,
        log_level,
    })
}

/// A positive integer written with ASCII digits only.
fn parse_positive(raw: &str) -> Option<usize> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<usize>().ok().filter(|value| *value > 0)
}

fn parse_master_keys(raw: &str) -> Result<Vec<MasterKey>, ConfigError> {
    let mut keys: Vec<MasterKey> = Vec::new();
    for entry in raw.split(',') {
        let (kid, encoded) = entry
            .split_once(':')
            .ok_or(invalid(MASTER_KEYS, KEY_ENTRIES))?;
        if !is_valid_kid(kid) {
            return Err(invalid(MASTER_KEYS, KID_RULE));
        }
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        // One spare byte so an over-long key is detected instead of being a decode error
        // with a different cause; both are the same fixed reason.
        let mut decoded = Zeroizing::new([0u8; KEY_LEN + 16]);
        let length = STANDARD
            .decode_slice(encoded.as_bytes(), decoded.as_mut_slice())
            .map_err(|_| invalid(MASTER_KEYS, KEY_RULE))?;
        if length != KEY_LEN {
            return Err(invalid(MASTER_KEYS, KEY_RULE));
        }
        for (target, source) in key.iter_mut().zip(decoded.iter()) {
            *target = *source;
        }
        if keys.iter().any(|loaded| loaded.kid() == kid) {
            return Err(invalid(MASTER_KEYS, KIDS_UNIQUE));
        }
        keys.push(MasterKey::new(kid, key).ok_or(invalid(MASTER_KEYS, KID_RULE))?);
    }
    Ok(keys)
}

fn is_valid_caller_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// 64 lowercase hex characters to 32 bytes.
fn parse_hash(raw: &str) -> Option<[u8; 32]> {
    let bytes = raw.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        }
    };
    let mut out = [0u8; 32];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (target, [high, low]) in out.iter_mut().zip(pairs) {
        *target = (nibble(*high)? << 4) | nibble(*low)?;
    }
    Some(out)
}

fn parse_callers(raw: &str) -> Result<Vec<Caller>, ConfigError> {
    let mut callers: Vec<Caller> = Vec::new();
    for entry in raw.split(',') {
        let (name, hash) = entry
            .split_once(':')
            .ok_or(invalid(CALLERS, CALLER_ENTRIES))?;
        if !is_valid_caller_name(name) {
            return Err(invalid(CALLERS, NAME_RULE));
        }
        let hash = parse_hash(hash).ok_or(invalid(CALLERS, HASH_RULE))?;
        if callers.iter().any(|caller| caller.name() == name) {
            return Err(invalid(CALLERS, NAMES_UNIQUE));
        }
        if callers.iter().any(|caller| caller.token_hash() == &hash) {
            return Err(invalid(CALLERS, HASHES_UNIQUE));
        }
        callers.push(Caller::new(name, hash));
    }
    Ok(callers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A marker that must never appear in an error message.
    const MARKER: &str = "MARKERMARKER";

    fn random_key() -> String {
        let mut bytes = [0u8; KEY_LEN];
        getrandom::fill(&mut bytes).expect("random");
        STANDARD.encode(bytes)
    }

    fn random_hash() -> String {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("random");
        crate::logging::hex(&bytes)
    }

    fn valid() -> HashMap<&'static str, OsString> {
        let mut env = HashMap::new();
        env.insert(MASTER_KEYS, format!("kid1:{}", random_key()).into());
        env.insert(ACTIVE_KID, "kid1".into());
        env.insert(CALLERS, format!("caller-a:{}", random_hash()).into());
        env
    }

    fn load(env: &HashMap<&'static str, OsString>) -> Result<Config, ConfigError> {
        from_lookup(|name| env.get(name).cloned())
    }

    fn error_for(variable: &'static str, value: &str) -> ConfigError {
        let mut env = valid();
        env.insert(variable, value.into());
        let error = load(&env).expect_err("must fail");
        assert_eq!(error.variable, variable);
        assert_no_value(&error, value);
        error
    }

    fn assert_no_value(error: &ConfigError, value: &str) {
        let message = error.to_string();
        assert!(!message.contains(MARKER), "message echoes input");
        if value.len() > 4 {
            assert!(!message.contains(value), "message echoes input");
        }
        assert!(message.starts_with("opp-vault: "));
        assert!(!message.contains('\n'));
    }

    #[test]
    fn defaults_apply() {
        let config = load(&valid()).expect("valid");
        assert_eq!(config.bind, "127.0.0.1:8090".parse().expect("addr"));
        assert_eq!(config.limits, Limits::default());
        assert_eq!(config.limits.max_items, 2000);
        assert_eq!(config.limits.max_value_bytes, 65536);
        assert_eq!(config.limits.max_body_bytes, 8_388_608);
        assert_eq!(config.log_level, LogLevel::Info);
        assert_eq!(config.active_kid, "kid1");
        assert_eq!(config.master_keys.len(), 1);
        assert_eq!(config.callers.len(), 1);
        assert_eq!(config.callers[0].name(), "caller-a");
    }

    #[test]
    fn every_variable_is_read() {
        let mut env = valid();
        env.insert(BIND, "0.0.0.0:9000".into());
        env.insert(MAX_ITEMS, "5".into());
        env.insert(MAX_VALUE_BYTES, "16".into());
        env.insert(MAX_BODY_BYTES, "512".into());
        env.insert(LOG_LEVEL, "warn".into());
        let config = load(&env).expect("valid");
        assert_eq!(config.bind, "0.0.0.0:9000".parse().expect("addr"));
        assert_eq!(
            config.limits,
            Limits {
                max_items: 5,
                max_value_bytes: 16,
                max_body_bytes: 512
            }
        );
        assert_eq!(config.log_level, LogLevel::Warn);
    }

    #[test]
    fn several_keys_and_callers_load() {
        let mut env = valid();
        env.insert(
            MASTER_KEYS,
            format!("old:{},new_2:{}", random_key(), random_key()).into(),
        );
        env.insert(ACTIVE_KID, "new_2".into());
        env.insert(
            CALLERS,
            format!("caller-a:{},caller-b:{}", random_hash(), random_hash()).into(),
        );
        let config = load(&env).expect("valid");
        assert_eq!(config.master_keys.len(), 2);
        assert_eq!(config.callers.len(), 2);
        assert_eq!(config.active_kid, "new_2");
    }

    #[test]
    fn missing_or_empty_required_variables_are_fixed_errors() {
        for variable in [MASTER_KEYS, ACTIVE_KID, CALLERS] {
            let mut env = valid();
            env.remove(variable);
            let error = load(&env).expect_err("missing");
            assert_eq!(error.to_string(), format!("opp-vault: missing {variable}"));
            env.insert(variable, OsString::new());
            let error = load(&env).expect_err("empty");
            assert_eq!(error.to_string(), format!("opp-vault: missing {variable}"));
        }
    }

    #[test]
    fn invalid_master_keys_are_rejected_with_fixed_reasons() {
        let key = random_key();
        let short = STANDARD.encode([7u8; 31]);
        let long = STANDARD.encode([7u8; 33]);
        let unpadded = key.trim_end_matches('=').to_string();
        let cases: Vec<(String, &str)> = vec![
            (MARKER.to_string(), KEY_ENTRIES),
            (format!("kid1:{key},"), KEY_ENTRIES),
            (format!(",kid1:{key}"), KEY_ENTRIES),
            (format!(":{key}"), KID_RULE),
            (format!("kid.1:{key}"), KID_RULE),
            (format!(" kid1:{key}"), KID_RULE),
            (format!("{}:{key}", "k".repeat(33)), KID_RULE),
            (format!("kid1:{short}"), KEY_RULE),
            (format!("kid1:{long}"), KEY_RULE),
            (format!("kid1:{unpadded}"), KEY_RULE),
            (format!("kid1:{MARKER}!"), KEY_RULE),
            ("kid1:".to_string(), KEY_RULE),
            (format!("kid1:{key} "), KEY_RULE),
            (format!("kid1:{key},kid1:{}", random_key()), KIDS_UNIQUE),
        ];
        for (value, reason) in cases {
            let error = error_for(MASTER_KEYS, &value);
            assert_eq!(error.reason, Some(reason));
            assert!(!error.to_string().contains(&key));
        }
    }

    #[test]
    fn the_active_kid_must_be_loaded() {
        let error = error_for(ACTIVE_KID, "other");
        assert_eq!(
            error.to_string(),
            "opp-vault: invalid value for OPP_VAULT_ACTIVE_KID: must name a loaded master key"
        );
    }

    #[test]
    fn invalid_callers_are_rejected_with_fixed_reasons() {
        let hash = random_hash();
        let cases: Vec<(String, &str)> = vec![
            (MARKER.to_string(), CALLER_ENTRIES),
            (format!("caller-a:{hash},"), CALLER_ENTRIES),
            (format!(":{hash}"), NAME_RULE),
            (format!("Caller:{hash}"), NAME_RULE),
            (format!("caller_a:{hash}"), NAME_RULE),
            (format!("{}:{hash}", "c".repeat(33)), NAME_RULE),
            ("caller-a:00".to_string(), HASH_RULE),
            (
                format!(
                    "caller-a:{}",
                    hash.to_uppercase().replace(char::is_numeric, "A")
                ),
                HASH_RULE,
            ),
            (format!("caller-a:{hash}0"), HASH_RULE),
            (format!("caller-a:{}g", &hash[..63]), HASH_RULE),
            (
                format!("caller-a:{hash},caller-a:{}", random_hash()),
                NAMES_UNIQUE,
            ),
            (format!("caller-a:{hash},caller-b:{hash}"), HASHES_UNIQUE),
        ];
        for (value, reason) in cases {
            let error = error_for(CALLERS, &value);
            assert_eq!(error.reason, Some(reason));
            assert!(!error.to_string().contains(&hash));
        }
    }

    #[test]
    fn numeric_limits_must_be_positive_integers() {
        for variable in [MAX_ITEMS, MAX_VALUE_BYTES, MAX_BODY_BYTES] {
            for value in [
                "0",
                "-1",
                "+1",
                "1.5",
                "",
                " 1",
                "ten",
                "99999999999999999999999",
            ] {
                let error = error_for(variable, value);
                assert_eq!(
                    error.to_string(),
                    format!("opp-vault: invalid value for {variable}: must be a positive integer")
                );
            }
        }
    }

    #[test]
    fn bind_and_log_level_are_validated() {
        for value in ["localhost:8090", "127.0.0.1", "", MARKER] {
            let error = error_for(BIND, value);
            assert_eq!(
                error.to_string(),
                "opp-vault: invalid value for OPP_VAULT_BIND: must be a socket address"
            );
        }
        for value in ["debug", "trace", "INFO", "", MARKER] {
            let error = error_for(LOG_LEVEL, value);
            assert_eq!(
                error.to_string(),
                "opp-vault: invalid value for OPP_VAULT_LOG_LEVEL: must be error, warn or info"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_values_are_rejected() {
        use std::os::unix::ffi::OsStringExt;
        for variable in [
            BIND,
            MASTER_KEYS,
            ACTIVE_KID,
            CALLERS,
            MAX_ITEMS,
            MAX_VALUE_BYTES,
            MAX_BODY_BYTES,
            LOG_LEVEL,
        ] {
            let mut env = valid();
            env.insert(variable, OsString::from_vec(vec![0x66, 0xff, 0x66]));
            let error = load(&env).expect_err("non UTF-8");
            assert_eq!(
                error.to_string(),
                format!("opp-vault: invalid value for {variable}: must be valid UTF-8")
            );
        }
    }

    #[test]
    fn only_vault_variables_are_looked_up() {
        let env = valid();
        let seen = std::sync::Mutex::new(Vec::new());
        let _ = from_lookup(|name| {
            seen.lock().expect("seen").push(name.to_string());
            env.get(name).cloned()
        });
        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 8);
        assert!(seen.iter().all(|name| name.starts_with("OPP_VAULT_")));
    }

    #[test]
    fn config_debug_prints_no_secret() {
        let mut env = valid();
        let key = random_key();
        let hash = random_hash();
        env.insert(MASTER_KEYS, format!("kid1:{key}").into());
        env.insert(CALLERS, format!("caller-a:{hash}").into());
        let debug = format!("{:?}", load(&env).expect("valid"));
        assert!(!debug.contains(&key));
        assert!(!debug.contains(&hash));
        assert!(!debug.contains("token_hash"));
    }
}
