//! `opp-vault keygen` (D17, contracts/cli.md).
//!
//! Generates a master key, its kid, a caller name and a bearer token, and renders the
//! four `key=value` lines. It reads no configuration. The caller of this module writes
//! the lines to stdout and nowhere else.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::config::{ACTIVE_KID, CALLERS, MASTER_KEYS};
use crate::keys::KEY_LEN;
use crate::logging::hex;

/// Randomness was not available; nothing was generated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeygenError;

/// The four output lines, each ending in a newline, in a zeroizing buffer.
pub fn generate() -> Result<Zeroizing<String>, KeygenError> {
    generate_with(|bytes| getrandom::fill(bytes).is_ok())
}

/// The injectable part of [`generate`]: the fill function decides success.
fn generate_with(
    mut fill: impl FnMut(&mut [u8]) -> bool,
) -> Result<Zeroizing<String>, KeygenError> {
    let mut kid = [0u8; 8];
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    let mut name = [0u8; 4];
    let mut token_bytes = Zeroizing::new([0u8; 32]);
    // All randomness is drawn before anything is rendered: a failure yields no partial line.
    if !(fill(&mut kid)
        && fill(key.as_mut_slice())
        && fill(&mut name)
        && fill(token_bytes.as_mut_slice()))
    {
        return Err(KeygenError);
    }
    let kid = hex(&kid);
    let mut token = Zeroizing::new(String::with_capacity(43));
    URL_SAFE_NO_PAD.encode_string(token_bytes.as_slice(), &mut token);
    let hash = hex(&Sha256::digest(token.as_bytes()));

    let mut out = Zeroizing::new(String::with_capacity(320));
    out.push_str(MASTER_KEYS);
    out.push('=');
    out.push_str(&kid);
    out.push(':');
    STANDARD.encode_string(key.as_slice(), &mut out);
    out.push('\n');
    out.push_str(ACTIVE_KID);
    out.push('=');
    out.push_str(&kid);
    out.push('\n');
    out.push_str(CALLERS);
    out.push_str("=caller-");
    out.push_str(&hex(&name));
    out.push(':');
    out.push_str(&hash);
    out.push('\n');
    out.push_str("bearer_token=");
    out.push_str(&token);
    out.push('\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::OsString;

    fn lines(output: &str) -> Vec<(&str, &str)> {
        assert!(output.ends_with('\n'));
        output
            .lines()
            .map(|line| line.split_once('=').expect("key=value"))
            .collect()
    }

    #[test]
    fn the_output_is_exactly_the_four_pinned_lines() {
        let output = generate().expect("keygen");
        let lines = lines(&output);
        let keys: Vec<&str> = lines.iter().map(|(key, _)| *key).collect();
        assert_eq!(
            keys,
            [
                "OPP_VAULT_MASTER_KEYS",
                "OPP_VAULT_ACTIVE_KID",
                "OPP_VAULT_CALLERS",
                "bearer_token"
            ]
        );
        let (kid, key) = lines[0].1.split_once(':').expect("kid:key");
        assert_eq!(kid.len(), 16);
        assert!(kid
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        assert_eq!(STANDARD.decode(key).expect("standard base64").len(), 32);
        assert_eq!(lines[1].1, kid);
        let (name, hash) = lines[2].1.split_once(':').expect("name:hash");
        assert_eq!(name.len(), "caller-".len() + 8);
        assert!(name.starts_with("caller-"));
        assert_eq!(hash.len(), 64);
        let token = lines[3].1;
        assert_eq!(token.len(), 43);
        assert_eq!(URL_SAFE_NO_PAD.decode(token).expect("base64url").len(), 32);
        assert_eq!(hash, hex(&Sha256::digest(token.as_bytes())));
        assert!(!output.contains(' '));
    }

    #[test]
    fn the_output_is_a_valid_configuration() {
        let output = generate().expect("keygen");
        let env: HashMap<String, OsString> = lines(&output)
            .into_iter()
            .map(|(key, value)| (key.to_string(), OsString::from(value)))
            .collect();
        let config = crate::config::from_lookup(|name| env.get(name).cloned()).expect("valid");
        assert_eq!(config.master_keys.len(), 1);
        assert_eq!(config.callers.len(), 1);
        let header = format!("Bearer {}", env["bearer_token"].to_str().expect("token"));
        let caller = crate::auth::authenticate(&config.callers, &[header.as_bytes()]);
        assert_eq!(caller.map(|c| c.name()), Some(config.callers[0].name()));
    }

    #[test]
    fn every_run_is_fresh() {
        let first = generate().expect("keygen");
        let second = generate().expect("keygen");
        for (a, b) in lines(&first).into_iter().zip(lines(&second)) {
            assert_eq!(a.0, b.0);
            assert!(a.1 != b.1, "a value repeated across runs");
        }
    }

    #[test]
    fn a_randomness_failure_yields_nothing() {
        for fail_at in 0..4 {
            let mut calls = 0;
            let result = generate_with(|bytes| {
                bytes.fill(0x11);
                calls += 1;
                calls <= fail_at
            });
            assert_eq!(result.err(), Some(KeygenError));
        }
    }
}
