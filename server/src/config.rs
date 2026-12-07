//! Process configuration (D4, D5). `from_env` and the URL rules arrive in T005.

use std::net::SocketAddr;
use std::time::Duration;

use tracing::level_filters::LevelFilter;

/// Default upstream base URL (D4).
pub const DEFAULT_UPSTREAM_BASE_URL: &str = "https://api.deepseek.com";
/// Default listen address (D4): not a public address.
pub const DEFAULT_BIND: &str = "127.0.0.1:8080";
/// Default request body limit (D4).
pub const DEFAULT_MAX_BODY_BYTES: usize = 1_048_576;
/// Default upstream reply limit (D4).
pub const DEFAULT_MAX_UPSTREAM_BODY_BYTES: usize = 8_388_608;
/// Default upstream deadline in seconds (D4).
pub const DEFAULT_UPSTREAM_TIMEOUT_SECS: u64 = 120;

/// Validated configuration, fixed for the process lifetime.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Base URL of the OpenAI-compatible chat upstream (validated in T005).
    pub upstream_base_url: String,
    /// Address OPP listens on.
    pub bind: SocketAddr,
    /// Largest accepted request body.
    pub max_body_bytes: usize,
    /// Largest accepted upstream reply.
    pub max_upstream_body_bytes: usize,
    /// Deadline for one upstream exchange.
    pub upstream_timeout: Duration,
    /// Core strict mode for data-block fields.
    pub strict_fields: bool,
    /// Verbosity of OPP's own events.
    pub log_level: LevelFilter,
    /// Transcription upstream base URL; `None` when not configured.
    pub transcription_base_url: Option<String>,
    /// Largest accepted audio request body.
    pub max_audio_bytes: usize,
    /// Deadline for one transcription exchange.
    pub transcription_timeout: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            upstream_base_url: DEFAULT_UPSTREAM_BASE_URL.to_string(),
            bind: DEFAULT_BIND
                .parse()
                .unwrap_or(SocketAddr::from(([127, 0, 0, 1], 8080))),
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            max_upstream_body_bytes: DEFAULT_MAX_UPSTREAM_BODY_BYTES,
            upstream_timeout: Duration::from_secs(DEFAULT_UPSTREAM_TIMEOUT_SECS),
            strict_fields: false,
            log_level: LevelFilter::INFO,
            transcription_base_url: None,
            max_audio_bytes: DEFAULT_MAX_AUDIO_BYTES,
            transcription_timeout: Duration::from_secs(DEFAULT_TRANSCRIPTION_TIMEOUT_SECS),
        }
    }
}

impl Settings {
    /// The upstream request target: `{base}/chat/completions`, one trailing slash
    /// normalized (D5). `None` only if the stored base is not a valid URL.
    /// The transcription target: `{base}/audio/transcriptions` (005 D1).
    pub fn transcription_endpoint(&self) -> Option<reqwest::Url> {
        let base = self.transcription_base_url.as_deref()?;
        let base = base.trim_end_matches('/');
        reqwest::Url::parse(&format!("{base}/audio/transcriptions")).ok()
    }

    /// The transcription host, for logs and the external-host warning.
    pub fn transcription_host(&self) -> Option<String> {
        self.transcription_endpoint()
            .and_then(|url| url.host_str().map(str::to_string))
    }

    /// True when the transcription host is external by D5's rule.
    pub fn transcription_is_external(&self) -> bool {
        let Some(url) = self.transcription_endpoint() else {
            return false;
        };
        !is_internal_host(&url)
    }

    /// The chat endpoint (unchanged).
    pub fn chat_endpoint(&self) -> Option<reqwest::Url> {
        let base = self.upstream_base_url.trim_end_matches('/');
        reqwest::Url::parse(&format!("{base}/chat/completions")).ok()
    }
}

/// Environment variable names (the public contract, FR-020).
pub const VAR_UPSTREAM_BASE_URL: &str = "OPP_UPSTREAM_BASE_URL";
/// Listen address variable.
pub const VAR_BIND: &str = "OPP_BIND";
/// Request body limit variable.
pub const VAR_MAX_BODY_BYTES: &str = "OPP_MAX_BODY_BYTES";
/// Upstream reply limit variable.
pub const VAR_MAX_UPSTREAM_BODY_BYTES: &str = "OPP_MAX_UPSTREAM_BODY_BYTES";
/// Upstream deadline variable.
pub const VAR_UPSTREAM_TIMEOUT_SECS: &str = "OPP_UPSTREAM_TIMEOUT_SECS";
/// Strict data-block field variable.
pub const VAR_STRICT_FIELDS: &str = "OPP_STRICT_FIELDS";
/// Log verbosity variable.
pub const VAR_LOG_LEVEL: &str = "OPP_LOG_LEVEL";
/// Transcription upstream base URL (no default).
pub const VAR_TRANSCRIPTION_BASE_URL: &str = "OPP_TRANSCRIPTION_BASE_URL";
/// Audio body limit variable.
pub const VAR_MAX_AUDIO_BYTES: &str = "OPP_MAX_AUDIO_BYTES";
/// Transcription deadline variable.
pub const VAR_TRANSCRIPTION_TIMEOUT_SECS: &str = "OPP_TRANSCRIPTION_TIMEOUT_SECS";

/// Default audio limit: 25 MiB.
pub const DEFAULT_MAX_AUDIO_BYTES: usize = 26_214_400;
/// Default transcription deadline in seconds.
pub const DEFAULT_TRANSCRIPTION_TIMEOUT_SECS: u64 = 300;

const REASON_INVALID_URL: &str = "must be a valid URL";
const REASON_HTTPS: &str = "must use https unless the host is internal";
const REASON_URL_PARTS: &str = "must not contain user info, a query or a fragment";
const REASON_BIND: &str = "must be a socket address";
const REASON_POSITIVE: &str = "must be a positive integer";
const REASON_BOOL: &str = "must be true or false";
const REASON_LEVEL: &str = "must be error, warn or info";
const REASON_ENCODING: &str = "must be valid UTF-8";

/// A rejected configuration value. It names the variable and never carries the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigError {
    /// The variable that failed, for example `OPP_BIND`.
    pub variable: &'static str,
    /// The fixed reason, from contracts/http.md.
    pub reason: &'static str,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "opp: invalid value for {}: {}",
            self.variable, self.reason
        )
    }
}

impl std::error::Error for ConfigError {}

/// Reads configuration from the process environment (FR-020).
pub fn from_env() -> Result<Settings, ConfigError> {
    from_lookup(|name| {
        let variable = match name {
            VAR_UPSTREAM_BASE_URL => VAR_UPSTREAM_BASE_URL,
            VAR_BIND => VAR_BIND,
            VAR_MAX_BODY_BYTES => VAR_MAX_BODY_BYTES,
            VAR_MAX_UPSTREAM_BODY_BYTES => VAR_MAX_UPSTREAM_BODY_BYTES,
            VAR_UPSTREAM_TIMEOUT_SECS => VAR_UPSTREAM_TIMEOUT_SECS,
            VAR_STRICT_FIELDS => VAR_STRICT_FIELDS,
            VAR_LOG_LEVEL => VAR_LOG_LEVEL,
            VAR_TRANSCRIPTION_BASE_URL => VAR_TRANSCRIPTION_BASE_URL,
            VAR_MAX_AUDIO_BYTES => VAR_MAX_AUDIO_BYTES,
            VAR_TRANSCRIPTION_TIMEOUT_SECS => VAR_TRANSCRIPTION_TIMEOUT_SECS,
            _ => return Ok(None),
        };
        match std::env::var_os(variable) {
            None => Ok(None),
            Some(value) => value.into_string().map(Some).map_err(|_| ConfigError {
                variable,
                reason: REASON_ENCODING,
            }),
        }
    })
}

/// Reads configuration from any lookup function; missing variables take their defaults,
/// unreadable ones are errors (FR-021).
pub fn from_lookup<F: Fn(&str) -> Result<Option<String>, ConfigError>>(
    lookup: F,
) -> Result<Settings, ConfigError> {
    let mut settings = Settings::default();
    if let Some(raw) = lookup(VAR_UPSTREAM_BASE_URL)? {
        validate_upstream(&raw)?;
        settings.upstream_base_url = raw;
    }
    if let Some(raw) = lookup(VAR_BIND)? {
        settings.bind = raw.parse().map_err(|_| ConfigError {
            variable: VAR_BIND,
            reason: REASON_BIND,
        })?;
    }
    if let Some(raw) = lookup(VAR_MAX_BODY_BYTES)? {
        settings.max_body_bytes = parse_positive(VAR_MAX_BODY_BYTES, &raw)?;
    }
    if let Some(raw) = lookup(VAR_MAX_UPSTREAM_BODY_BYTES)? {
        settings.max_upstream_body_bytes = parse_positive(VAR_MAX_UPSTREAM_BODY_BYTES, &raw)?;
    }
    if let Some(raw) = lookup(VAR_UPSTREAM_TIMEOUT_SECS)? {
        settings.upstream_timeout =
            Duration::from_secs(parse_positive_u64(VAR_UPSTREAM_TIMEOUT_SECS, &raw)?);
    }
    if let Some(raw) = lookup(VAR_STRICT_FIELDS)? {
        settings.strict_fields = match raw.as_str() {
            "true" => true,
            "false" => false,
            _ => {
                return Err(ConfigError {
                    variable: VAR_STRICT_FIELDS,
                    reason: REASON_BOOL,
                })
            }
        };
    }
    if let Some(raw) = lookup(VAR_TRANSCRIPTION_BASE_URL)? {
        validate_url_for(VAR_TRANSCRIPTION_BASE_URL, &raw)?;
        settings.transcription_base_url = Some(raw);
    }
    if let Some(raw) = lookup(VAR_MAX_AUDIO_BYTES)? {
        settings.max_audio_bytes = parse_positive(VAR_MAX_AUDIO_BYTES, &raw)?;
    }
    if let Some(raw) = lookup(VAR_TRANSCRIPTION_TIMEOUT_SECS)? {
        settings.transcription_timeout =
            Duration::from_secs(parse_positive_u64(VAR_TRANSCRIPTION_TIMEOUT_SECS, &raw)?);
    }
    if let Some(raw) = lookup(VAR_LOG_LEVEL)? {
        settings.log_level = match raw.as_str() {
            "error" => LevelFilter::ERROR,
            "warn" => LevelFilter::WARN,
            "info" => LevelFilter::INFO,
            _ => {
                return Err(ConfigError {
                    variable: VAR_LOG_LEVEL,
                    reason: REASON_LEVEL,
                })
            }
        };
    }
    Ok(settings)
}

fn parse_positive(variable: &'static str, raw: &str) -> Result<usize, ConfigError> {
    raw.parse::<usize>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or(ConfigError {
            variable,
            reason: REASON_POSITIVE,
        })
}

fn parse_positive_u64(variable: &'static str, raw: &str) -> Result<u64, ConfigError> {
    raw.parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or(ConfigError {
            variable,
            reason: REASON_POSITIVE,
        })
}

/// D5 for the chat upstream.
fn validate_upstream(raw: &str) -> Result<(), ConfigError> {
    validate_url_for(VAR_UPSTREAM_BASE_URL, raw)
}

/// D5: https always; http only for an internal host; no user info, query or fragment.
fn validate_url_for(variable: &'static str, raw: &str) -> Result<(), ConfigError> {
    let url = reqwest::Url::parse(raw).map_err(|_| ConfigError {
        variable,
        reason: REASON_INVALID_URL,
    })?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ConfigError {
            variable,
            reason: REASON_URL_PARTS,
        });
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ConfigError {
            variable,
            reason: REASON_URL_PARTS,
        });
    }
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_internal_host(&url) => Ok(()),
        _ => Err(ConfigError {
            variable,
            reason: REASON_HTTPS,
        }),
    }
}

fn is_internal_host(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => internal_v4(v4),
            std::net::IpAddr::V6(v6) => internal_v6(v6),
        };
    }
    !host.is_empty() && !host.contains('.')
}

fn internal_v4(ip: std::net::Ipv4Addr) -> bool {
    let octets = ip.octets();
    ip.is_loopback()
        || octets[0] == 10
        || (octets[0] == 172 && (16..=31).contains(&octets[1]))
        || (octets[0] == 192 && octets[1] == 168)
        || (octets[0] == 169 && octets[1] == 254)
}

fn internal_v6(ip: std::net::Ipv6Addr) -> bool {
    let segments = ip.segments();
    ip.is_loopback() || (segments[0] & 0xfe00) == 0xfc00 || (segments[0] & 0xffc0) == 0xfe80
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with(vars: &[(&str, &str)]) -> Result<Settings, ConfigError> {
        from_lookup(|name| {
            Ok(vars
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string()))
        })
    }

    #[test]
    fn unreadable_values_are_rejected_by_variable() {
        let error = from_lookup(|name| {
            if name == VAR_BIND {
                Err(ConfigError {
                    variable: VAR_BIND,
                    reason: REASON_ENCODING,
                })
            } else {
                Ok(None)
            }
        })
        .expect_err("an unreadable value must be rejected");
        assert_eq!(error.variable, VAR_BIND);
        assert!(error.reason.contains("UTF-8"));
        assert!(error.to_string().contains(VAR_BIND));
    }

    fn ok(vars: &[(&str, &str)]) -> Settings {
        settings_with(vars).expect("configuration should be valid")
    }

    fn err(vars: &[(&str, &str)]) -> ConfigError {
        settings_with(vars).expect_err("configuration should be rejected")
    }

    #[test]
    fn defaults_apply() {
        let settings = ok(&[]);
        assert_eq!(settings.upstream_base_url, DEFAULT_UPSTREAM_BASE_URL);
        assert_eq!(settings.bind.to_string(), DEFAULT_BIND);
        assert_eq!(settings.max_body_bytes, DEFAULT_MAX_BODY_BYTES);
        assert_eq!(
            settings.max_upstream_body_bytes,
            DEFAULT_MAX_UPSTREAM_BODY_BYTES
        );
        assert_eq!(
            settings.upstream_timeout.as_secs(),
            DEFAULT_UPSTREAM_TIMEOUT_SECS
        );
        assert!(!settings.strict_fields);
        assert_eq!(settings.log_level, LevelFilter::INFO);
    }

    #[test]
    fn every_variable_is_accepted() {
        let settings = ok(&[
            (VAR_UPSTREAM_BASE_URL, "http://vllm:8000/v1"),
            (VAR_BIND, "0.0.0.0:9090"),
            (VAR_MAX_BODY_BYTES, "2048"),
            (VAR_MAX_UPSTREAM_BODY_BYTES, "4096"),
            (VAR_UPSTREAM_TIMEOUT_SECS, "7"),
            (VAR_STRICT_FIELDS, "true"),
            (VAR_LOG_LEVEL, "warn"),
        ]);
        assert_eq!(settings.upstream_base_url, "http://vllm:8000/v1");
        assert_eq!(settings.bind.port(), 9090);
        assert_eq!(settings.max_body_bytes, 2048);
        assert_eq!(settings.max_upstream_body_bytes, 4096);
        assert_eq!(settings.upstream_timeout.as_secs(), 7);
        assert!(settings.strict_fields);
        assert_eq!(settings.log_level, LevelFilter::WARN);
    }

    #[test]
    fn invalid_values_are_rejected_by_variable() {
        let cases: [(&str, &str, &str); 7] = [
            (VAR_UPSTREAM_BASE_URL, "", REASON_INVALID_URL),
            (VAR_BIND, "not-an-address", REASON_BIND),
            (VAR_MAX_BODY_BYTES, "0", REASON_POSITIVE),
            (VAR_MAX_UPSTREAM_BODY_BYTES, "-1", REASON_POSITIVE),
            (VAR_UPSTREAM_TIMEOUT_SECS, "0", REASON_POSITIVE),
            (VAR_STRICT_FIELDS, "yes", REASON_BOOL),
            (VAR_LOG_LEVEL, "debug", REASON_LEVEL),
        ];
        for (variable, value, reason) in cases {
            let error = err(&[(variable, value)]);
            assert_eq!(error.variable, variable);
            assert_eq!(error.reason, reason);
            let rendered = error.to_string();
            assert!(rendered.contains(variable));
            if !value.is_empty() {
                assert!(!rendered.contains(value), "the value leaked: {rendered}");
            }
        }
    }

    #[test]
    fn url_rules() {
        for accepted in [
            "https://api.deepseek.com",
            "https://api.openai.com/v1",
            "http://127.0.0.1:9000",
            "http://10.0.0.5",
            "http://172.16.0.1",
            "http://172.31.255.255",
            "http://192.168.1.10",
            "http://169.254.1.1",
            "http://[::1]:8080",
            "http://[fc00::1]",
            "http://[fe80::1]",
            "http://vllm:8000",
            "http://localhost:1234",
        ] {
            assert!(
                validate_upstream(accepted).is_ok(),
                "{accepted} should be accepted"
            );
        }
        for (rejected, reason) in [
            ("http://example.com", REASON_HTTPS),
            ("http://api.deepseek.com", REASON_HTTPS),
            ("http://172.32.0.1", REASON_HTTPS),
            ("http://sub.vllm", REASON_HTTPS),
            ("ftp://127.0.0.1", REASON_HTTPS),
            ("https://user:pass@api.example.com", REASON_URL_PARTS),
            ("https://api.example.com?x=1", REASON_URL_PARTS),
            ("https://api.example.com#frag", REASON_URL_PARTS),
            ("not a url", REASON_INVALID_URL),
        ] {
            let error = validate_upstream(rejected).expect_err(rejected);
            assert_eq!(error.reason, reason, "{rejected}");
        }
    }

    #[test]
    fn chat_endpoint_joins_the_version_path() {
        let versioned = Settings {
            upstream_base_url: "https://api.openai.com/v1".to_string(),
            ..Settings::default()
        };
        assert_eq!(
            versioned.chat_endpoint().map(|url| url.to_string()),
            Some("https://api.openai.com/v1/chat/completions".to_string())
        );
        let trailing = Settings {
            upstream_base_url: "http://127.0.0.1:9/".to_string(),
            ..Settings::default()
        };
        assert_eq!(
            trailing.chat_endpoint().map(|url| url.to_string()),
            Some("http://127.0.0.1:9/chat/completions".to_string())
        );
    }

    #[test]
    fn transcription_defaults_and_validation() {
        let settings = ok(&[]);
        assert!(settings.transcription_base_url.is_none());
        assert_eq!(settings.max_audio_bytes, 26_214_400);
        assert_eq!(settings.transcription_timeout.as_secs(), 300);
        let settings = ok(&[
            (VAR_TRANSCRIPTION_BASE_URL, "https://stt.example.com/v1"),
            (VAR_MAX_AUDIO_BYTES, "1024"),
            (VAR_TRANSCRIPTION_TIMEOUT_SECS, "30"),
        ]);
        assert_eq!(
            settings.transcription_base_url.as_deref(),
            Some("https://stt.example.com/v1")
        );
        assert_eq!(settings.max_audio_bytes, 1024);
        assert_eq!(settings.transcription_timeout.as_secs(), 30);
        assert_eq!(
            settings.transcription_endpoint().map(|url| url.to_string()),
            Some("https://stt.example.com/v1/audio/transcriptions".to_string())
        );
        assert_eq!(
            settings.transcription_host().as_deref(),
            Some("stt.example.com")
        );
        assert!(settings.transcription_is_external());
        let local = Settings {
            transcription_base_url: Some("http://whisper:9000".to_string()),
            ..Settings::default()
        };
        assert!(!local.transcription_is_external());
    }

    #[test]
    fn transcription_url_uses_d5_rules() {
        for accepted in ["http://whisper:9000", "http://127.0.0.1:9"] {
            assert!(
                settings_with(&[(VAR_TRANSCRIPTION_BASE_URL, accepted)]).is_ok(),
                "{accepted}"
            );
        }
        for (rejected, reason) in [
            ("http://public.example.com", REASON_HTTPS),
            ("https://user:pass@x.example.com", REASON_URL_PARTS),
            ("https://x.example.com?q=1", REASON_URL_PARTS),
            ("not a url", REASON_INVALID_URL),
        ] {
            let error =
                settings_with(&[(VAR_TRANSCRIPTION_BASE_URL, rejected)]).expect_err(rejected);
            assert_eq!(error.reason, reason, "{rejected}");
            assert_eq!(error.variable, VAR_TRANSCRIPTION_BASE_URL);
        }
    }

    #[test]
    fn transcription_sizes_and_timeout_must_be_positive() {
        let error = settings_with(&[(VAR_MAX_AUDIO_BYTES, "0")]).expect_err("zero");
        assert_eq!(error.variable, VAR_MAX_AUDIO_BYTES);
        let error = settings_with(&[(VAR_TRANSCRIPTION_TIMEOUT_SECS, "-1")]).expect_err("negative");
        assert_eq!(error.variable, VAR_TRANSCRIPTION_TIMEOUT_SECS);
        assert_eq!(error.reason, REASON_POSITIVE);
    }
}
