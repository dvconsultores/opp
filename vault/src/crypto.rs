//! Cryptographic primitives and versioned formats (D5–D8, D14, contracts/crypto.md).
//!
//! - Wrapped key `oppk1.<kid>.<base64url>`: XChaCha20-Poly1305 under a master key, with
//!   associated data `lp(namespace) || lp(tenant)`.
//! - Ciphertext `opp1.<base64url>`: XChaCha20-Poly1305 under the tenant data key, with
//!   associated data `lp(namespace) || lp(tenant) || lp(field)`.
//! - Token `oppt1.<base64url>`: HMAC-SHA256 keyed by an HKDF-SHA256 key derived from the
//!   data key with info `"opp-token" || lp(namespace) || lp(field)`.
//!
//! Every unwrap or open failure is the single [`CryptoError::CannotOpen`]; callers
//! cannot tell causes apart. Buffers this module owns that hold a key or a plain value
//! are zeroizing. The internal state of the `hmac`, `hkdf` and `sha2` types is dropped,
//! not wiped: those crates offer no zeroization at the pinned versions.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{Key, Tag, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::keys::{is_valid_kid, MasterKey, MasterKeySource, KEY_LEN};

const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
/// Decoded wrapped-key payload: nonce, 32-byte data key, tag.
const WRAPPED_LEN: usize = NONCE_LEN + KEY_LEN + TAG_LEN;
/// Smallest decoded ciphertext payload: nonce and tag around an empty value.
const MIN_SEALED_LEN: usize = NONCE_LEN + TAG_LEN;

const WRAPPED_VERSION: &str = "oppk1";
const SEALED_PREFIX: &str = "opp1.";
const TOKEN_PREFIX: &str = "oppt1.";
const TOKEN_DOMAIN: &[u8] = b"opp-token";

/// The two ways a cryptographic operation can fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoError {
    /// Any unwrap or open failure, whatever the cause.
    CannotOpen,
    /// A randomness failure or another internal failure.
    Internal,
}

/// A tenant data key, unwrapped for one request. Not `Clone`, `Debug` or `Serialize`;
/// wiped on drop.
pub struct DataKey(Zeroizing<[u8; KEY_LEN]>);

// Marker only: the sole field is `Zeroizing`, which wipes the key bytes on drop.
impl zeroize::ZeroizeOnDrop for DataKey {}

impl DataKey {
    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(self.0.as_slice()))
    }
}

/// How a token input is normalised (D14). Never applied to a sealed or opened value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Normalize {
    /// No change.
    #[default]
    None,
    /// Remove leading and trailing Unicode whitespace.
    Trim,
    /// `trim`, then Unicode lowercase.
    Lower,
    /// Keep ASCII digits only.
    Digits,
    /// Keep ASCII letters and digits, uppercased.
    AlnumUpper,
}

impl Normalize {
    /// The normalised token input, in a zeroizing buffer.
    pub fn apply(&self, value: &str) -> Zeroizing<String> {
        match self {
            Self::None => Zeroizing::new(value.to_owned()),
            Self::Trim => Zeroizing::new(value.trim().to_owned()),
            Self::Lower => Zeroizing::new(value.trim().to_lowercase()),
            Self::Digits => {
                let mut out = Zeroizing::new(String::with_capacity(value.len()));
                out.extend(value.chars().filter(char::is_ascii_digit));
                out
            }
            Self::AlnumUpper => {
                let mut out = Zeroizing::new(String::with_capacity(value.len()));
                out.extend(
                    value
                        .chars()
                        .filter(char::is_ascii_alphanumeric)
                        .map(|c| c.to_ascii_uppercase()),
                );
                out
            }
        }
    }
}

/// Appends `lp(part)`: the `u32` big-endian byte length, then the bytes.
fn push_lp(out: &mut Vec<u8>, part: &str) -> Result<(), CryptoError> {
    let length = u32::try_from(part.len()).map_err(|_| CryptoError::Internal)?;
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(part.as_bytes());
    Ok(())
}

/// `lp(namespace) || lp(tenant)`.
fn wrap_aad(namespace: &str, tenant: &str) -> Result<Vec<u8>, CryptoError> {
    let mut aad = Vec::with_capacity(8 + namespace.len() + tenant.len());
    push_lp(&mut aad, namespace)?;
    push_lp(&mut aad, tenant)?;
    Ok(aad)
}

/// `lp(namespace) || lp(tenant) || lp(field)`.
fn seal_aad(namespace: &str, tenant: &str, field: &str) -> Result<Vec<u8>, CryptoError> {
    let mut aad = Vec::with_capacity(12 + namespace.len() + tenant.len() + field.len());
    push_lp(&mut aad, namespace)?;
    push_lp(&mut aad, tenant)?;
    push_lp(&mut aad, field)?;
    Ok(aad)
}

fn random(buffer: &mut [u8]) -> Result<(), CryptoError> {
    getrandom::fill(buffer).map_err(|_| CryptoError::Internal)
}

/// A fresh random 32-byte tenant data key.
pub fn generate_data_key() -> Result<DataKey, CryptoError> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    random(key.as_mut_slice())?;
    Ok(DataKey(key))
}

/// Wraps `data_key` under `master` for this namespace and tenant, with a fresh nonce.
pub fn wrap(
    master: &MasterKey,
    namespace: &str,
    tenant: &str,
    data_key: &DataKey,
) -> Result<String, CryptoError> {
    let aad = wrap_aad(namespace, tenant)?;
    let mut payload = Zeroizing::new([0u8; WRAPPED_LEN]);
    let (nonce, rest) = payload.split_at_mut(NONCE_LEN);
    let (body, tag_out) = rest.split_at_mut(KEY_LEN);
    random(nonce)?;
    body.copy_from_slice(data_key.0.as_slice());
    let cipher = XChaCha20Poly1305::new(Key::from_slice(master.bytes()));
    let tag = cipher
        .encrypt_in_place_detached(XNonce::from_slice(nonce), &aad, body)
        .map_err(|_| CryptoError::Internal)?;
    tag_out.copy_from_slice(tag.as_slice());
    let mut text = String::with_capacity(WRAPPED_VERSION.len() + master.kid().len() + 2 + 96);
    text.push_str(WRAPPED_VERSION);
    text.push('.');
    text.push_str(master.kid());
    text.push('.');
    URL_SAFE_NO_PAD.encode_string(payload.as_slice(), &mut text);
    Ok(text)
}

/// Unwraps a wrapped key with whichever loaded master key its `kid` names. Returns the
/// data key and the kid used. Every failure is [`CryptoError::CannotOpen`].
pub fn unwrap_key<'a>(
    source: &'a dyn MasterKeySource,
    namespace: &str,
    tenant: &str,
    text: &str,
) -> Result<(DataKey, &'a str), CryptoError> {
    let mut parts = text.split('.');
    let (Some(version), Some(kid), Some(encoded), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(CryptoError::CannotOpen);
    };
    if version != WRAPPED_VERSION || !is_valid_kid(kid) {
        return Err(CryptoError::CannotOpen);
    }
    let mut payload = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| CryptoError::CannotOpen)?,
    );
    if payload.len() != WRAPPED_LEN {
        return Err(CryptoError::CannotOpen);
    }
    let master = source.master_key(kid).ok_or(CryptoError::CannotOpen)?;
    let aad = wrap_aad(namespace, tenant)?;
    let (nonce, rest) = payload.split_at_mut(NONCE_LEN);
    let (body, tag) = rest.split_at_mut(KEY_LEN);
    let cipher = XChaCha20Poly1305::new(Key::from_slice(master.bytes()));
    cipher
        .decrypt_in_place_detached(XNonce::from_slice(nonce), &aad, body, Tag::from_slice(tag))
        .map_err(|_| CryptoError::CannotOpen)?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    key.copy_from_slice(body);
    Ok((DataKey(key), master.kid()))
}

/// Seals the exact bytes of `value` for this namespace, tenant and field, with a fresh
/// nonce. The value is never normalised.
pub fn seal(
    key: &DataKey,
    namespace: &str,
    tenant: &str,
    field: &str,
    value: &str,
) -> Result<String, CryptoError> {
    let aad = seal_aad(namespace, tenant, field)?;
    // The buffer holds the plain value only until it is encrypted in place.
    let mut payload = Zeroizing::new(Vec::with_capacity(NONCE_LEN + value.len() + TAG_LEN));
    payload.resize(NONCE_LEN, 0);
    random(payload.as_mut_slice())?;
    payload.extend_from_slice(value.as_bytes());
    let (nonce, body) = payload.split_at_mut(NONCE_LEN);
    let tag = key
        .cipher()
        .encrypt_in_place_detached(XNonce::from_slice(nonce), &aad, body)
        .map_err(|_| CryptoError::Internal)?;
    payload.extend_from_slice(tag.as_slice());
    let mut text = String::with_capacity(SEALED_PREFIX.len() + payload.len().div_ceil(3) * 4);
    text.push_str(SEALED_PREFIX);
    URL_SAFE_NO_PAD.encode_string(payload.as_slice(), &mut text);
    Ok(text)
}

/// An opened value: the exact original UTF-8 bytes, held in a zeroizing buffer.
pub struct Opened {
    payload: Zeroizing<Vec<u8>>,
}

// Marker only: the sole field is `Zeroizing`, which wipes the plain value on drop.
impl zeroize::ZeroizeOnDrop for Opened {}

impl Opened {
    /// The opened value.
    pub fn as_str(&self) -> &str {
        // The range was validated as UTF-8 when the value was opened.
        self.payload
            .get(NONCE_LEN..self.payload.len().saturating_sub(TAG_LEN))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or("")
    }
}

/// Opens a ciphertext for this namespace, tenant and field. Every failure is
/// [`CryptoError::CannotOpen`].
pub fn open(
    key: &DataKey,
    namespace: &str,
    tenant: &str,
    field: &str,
    text: &str,
) -> Result<Opened, CryptoError> {
    let encoded = text
        .strip_prefix(SEALED_PREFIX)
        .ok_or(CryptoError::CannotOpen)?;
    let mut payload = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| CryptoError::CannotOpen)?,
    );
    if payload.len() < MIN_SEALED_LEN {
        return Err(CryptoError::CannotOpen);
    }
    let aad = seal_aad(namespace, tenant, field)?;
    let body_len = payload.len() - MIN_SEALED_LEN;
    let (nonce, rest) = payload.split_at_mut(NONCE_LEN);
    let (body, tag) = rest.split_at_mut(body_len);
    key.cipher()
        .decrypt_in_place_detached(XNonce::from_slice(nonce), &aad, body, Tag::from_slice(tag))
        .map_err(|_| CryptoError::CannotOpen)?;
    if std::str::from_utf8(body).is_err() {
        return Err(CryptoError::CannotOpen);
    }
    Ok(Opened { payload })
}

/// The deterministic search token for a normalised value (D7).
pub fn token(
    key: &DataKey,
    namespace: &str,
    field: &str,
    normalised: &str,
) -> Result<String, CryptoError> {
    let mut info = Vec::with_capacity(TOKEN_DOMAIN.len() + 8 + namespace.len() + field.len());
    info.extend_from_slice(TOKEN_DOMAIN);
    push_lp(&mut info, namespace)?;
    push_lp(&mut info, field)?;
    let mut token_key = Zeroizing::new([0u8; KEY_LEN]);
    Hkdf::<Sha256>::new(None, key.0.as_slice())
        .expand(&info, token_key.as_mut_slice())
        .map_err(|_| CryptoError::Internal)?;
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(token_key.as_slice())
        .map_err(|_| CryptoError::Internal)?;
    mac.update(normalised.as_bytes());
    let output = mac.finalize().into_bytes();
    let mut text = String::with_capacity(TOKEN_PREFIX.len() + 43);
    text.push_str(TOKEN_PREFIX);
    URL_SAFE_NO_PAD.encode_string(output.as_slice(), &mut text);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::EnvKeySource;

    fn master(kid: &str) -> MasterKey {
        let mut bytes = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(bytes.as_mut_slice()).expect("random");
        MasterKey::new(kid, bytes).expect("kid")
    }

    fn source() -> EnvKeySource {
        EnvKeySource::new(vec![master("kid1")], "kid1").expect("source")
    }

    /// A data key together with a source that can unwrap it for `caller-a` / `acme`.
    fn fixture() -> (EnvKeySource, DataKey, String) {
        let source = source();
        let key = generate_data_key().expect("key");
        let wrapped = wrap(
            source.master_key("kid1").expect("master"),
            "caller-a",
            "acme",
            &key,
        )
        .expect("wrap");
        (source, key, wrapped)
    }

    fn decode(text: &str, prefix: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD
            .decode(text.strip_prefix(prefix).expect("prefix"))
            .expect("base64url")
    }

    #[test]
    fn length_prefixed_parts_are_unambiguous() {
        let mut out = Vec::new();
        push_lp(&mut out, "ab").expect("lp");
        assert_eq!(out, [0, 0, 0, 2, b'a', b'b']);
        assert_eq!(
            wrap_aad("ns", "t").expect("aad"),
            [0, 0, 0, 2, b'n', b's', 0, 0, 0, 1, b't']
        );
        assert_ne!(
            seal_aad("ns", "a", "bc").expect("aad"),
            seal_aad("ns", "ab", "c").expect("aad")
        );
        assert_ne!(
            wrap_aad("a", "bc").expect("aad"),
            wrap_aad("ab", "c").expect("aad")
        );
        let mut empty = Vec::new();
        push_lp(&mut empty, "").expect("lp");
        assert_eq!(empty, [0, 0, 0, 0]);
    }

    #[test]
    fn round_trip_is_byte_exact() {
        let (_, key, _) = fixture();
        let big = "x".repeat(65536);
        for value in [
            "V-00000000",
            "Ángel Ñandú",
            "user 🙂🔐",
            "",
            " padded ",
            big.as_str(),
        ] {
            let sealed = seal(&key, "caller-a", "acme", "national_id", value).expect("seal");
            assert!(sealed.starts_with("opp1."));
            assert_eq!(
                decode(&sealed, "opp1.").len(),
                NONCE_LEN + value.len() + TAG_LEN
            );
            let opened = open(&key, "caller-a", "acme", "national_id", &sealed).expect("open");
            assert!(opened.as_str() == value, "round trip differs");
        }
    }

    #[test]
    fn sealing_twice_differs() {
        let (_, key, _) = fixture();
        let first = seal(&key, "caller-a", "acme", "email", "user@example.com").expect("seal");
        let second = seal(&key, "caller-a", "acme", "email", "user@example.com").expect("seal");
        assert!(first != second);
        assert!(decode(&first, "opp1.")[..NONCE_LEN] != decode(&second, "opp1.")[..NONCE_LEN]);
    }

    #[test]
    fn a_sealed_value_opens_only_in_its_own_context() {
        let (_, key, _) = fixture();
        let other_key = generate_data_key().expect("key");
        let sealed = seal(&key, "caller-a", "acme", "email", "user@example.com").expect("seal");
        let attempts = [
            open(&key, "caller-b", "acme", "email", &sealed),
            open(&key, "caller-a", "other", "email", &sealed),
            open(&key, "caller-a", "acme", "national_id", &sealed),
            open(&other_key, "caller-a", "acme", "email", &sealed),
            open(&key, "caller-a", "acm", "eemail", &sealed),
        ];
        for attempt in attempts {
            assert_eq!(attempt.err(), Some(CryptoError::CannotOpen));
        }
        assert!(open(&key, "caller-a", "acme", "email", &sealed).is_ok());
    }

    #[test]
    fn tampered_truncated_and_malformed_ciphertexts_fail_the_same_way() {
        let (_, key, _) = fixture();
        let sealed = seal(&key, "caller-a", "acme", "email", "user@example.com").expect("seal");
        let payload = decode(&sealed, "opp1.");
        let mut cases: Vec<String> = Vec::new();
        for index in [0, NONCE_LEN, payload.len() - 1] {
            let mut flipped = payload.clone();
            flipped[index] ^= 0x01;
            cases.push(format!("opp1.{}", URL_SAFE_NO_PAD.encode(&flipped)));
        }
        for length in [0, 1, MIN_SEALED_LEN - 1, MIN_SEALED_LEN, payload.len() - 1] {
            cases.push(format!(
                "opp1.{}",
                URL_SAFE_NO_PAD.encode(&payload[..length])
            ));
        }
        let encoded = sealed.strip_prefix("opp1.").expect("prefix");
        cases.push(encoded.to_string());
        cases.push(format!("opp2.{encoded}"));
        cases.push(format!("oppk1.{encoded}"));
        cases.push(format!("OPP1.{encoded}"));
        cases.push(format!("opp1.{encoded}="));
        cases.push(format!("opp1.{encoded}=="));
        cases.push(format!("opp1.{encoded}!"));
        cases.push(format!("opp1.{encoded}.x"));
        cases.push(format!("opp1. {encoded}"));
        cases.push("opp1.".to_string());
        cases.push(String::new());
        for case in cases {
            assert_eq!(
                open(&key, "caller-a", "acme", "email", &case).err(),
                Some(CryptoError::CannotOpen)
            );
        }
    }

    #[test]
    fn standard_alphabet_characters_are_rejected() {
        let (_, key, _) = fixture();
        for bad in ["opp1.+++", "opp1.///", "opp1.AAAA+AAA", "opp1.AAAA/AAA"] {
            assert_eq!(
                open(&key, "caller-a", "acme", "email", bad).err(),
                Some(CryptoError::CannotOpen)
            );
        }
    }

    #[test]
    fn non_utf8_plaintext_cannot_be_opened() {
        let (_, key, _) = fixture();
        // Seal raw invalid UTF-8 with the same construction the vault uses.
        let aad = seal_aad("caller-a", "acme", "email").expect("aad");
        let mut payload = vec![0u8; NONCE_LEN];
        getrandom::fill(&mut payload).expect("random");
        payload.extend_from_slice(&[0xff, 0xfe, 0xfd]);
        let (nonce, body) = payload.split_at_mut(NONCE_LEN);
        let tag = key
            .cipher()
            .encrypt_in_place_detached(XNonce::from_slice(nonce), &aad, body)
            .expect("encrypt");
        payload.extend_from_slice(tag.as_slice());
        let text = format!("opp1.{}", URL_SAFE_NO_PAD.encode(&payload));
        assert_eq!(
            open(&key, "caller-a", "acme", "email", &text).err(),
            Some(CryptoError::CannotOpen)
        );
    }

    #[test]
    fn a_wrapped_key_has_the_pinned_format_and_unwraps_to_the_same_key() {
        let (source, key, wrapped) = fixture();
        let parts: Vec<&str> = wrapped.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "oppk1");
        assert_eq!(parts[1], "kid1");
        assert_eq!(
            URL_SAFE_NO_PAD.decode(parts[2]).expect("base64url").len(),
            72
        );
        let (unwrapped, kid) = unwrap_key(&source, "caller-a", "acme", &wrapped).expect("unwrap");
        assert_eq!(kid, "kid1");
        let sealed = seal(&key, "caller-a", "acme", "email", "user@example.com").expect("seal");
        let opened = open(&unwrapped, "caller-a", "acme", "email", &sealed).expect("open");
        assert!(opened.as_str() == "user@example.com");
    }

    #[test]
    fn wrapping_twice_differs_and_fresh_keys_differ() {
        let (source, key, wrapped) = fixture();
        let again = wrap(
            source.master_key("kid1").expect("master"),
            "caller-a",
            "acme",
            &key,
        )
        .expect("wrap");
        assert!(wrapped != again);
        let first = generate_data_key().expect("key");
        let second = generate_data_key().expect("key");
        assert!(first.0.as_slice() != second.0.as_slice());
    }

    #[test]
    fn a_wrapped_key_unwraps_only_in_its_own_context() {
        let (source, _, wrapped) = fixture();
        let other_source = source_with("kid1");
        let attempts = [
            unwrap_key(&source, "caller-b", "acme", &wrapped).err(),
            unwrap_key(&source, "caller-a", "other", &wrapped).err(),
            unwrap_key(&source, "caller-", "aacme", &wrapped).err(),
            unwrap_key(&other_source, "caller-a", "acme", &wrapped).err(),
        ];
        for attempt in attempts {
            assert_eq!(attempt, Some(CryptoError::CannotOpen));
        }
    }

    fn source_with(kid: &str) -> EnvKeySource {
        EnvKeySource::new(vec![master(kid)], kid).expect("source")
    }

    #[test]
    fn malformed_wrapped_keys_fail_the_same_way() {
        let (source, _, wrapped) = fixture();
        let encoded = wrapped.rsplit('.').next().expect("payload").to_string();
        let payload = URL_SAFE_NO_PAD.decode(&encoded).expect("base64url");
        let mut flipped = payload.clone();
        flipped[NONCE_LEN + 3] ^= 0x80;
        let cases = [
            format!("oppk1.missing.{encoded}"),
            format!("oppk2.kid1.{encoded}"),
            format!("opp1.kid1.{encoded}"),
            format!("oppk1.kid1.{encoded}="),
            format!("oppk1.kid1.{encoded}.extra"),
            format!("oppk1.kid 1.{encoded}"),
            format!("oppk1..{encoded}"),
            format!("oppk1.kid1.{}", URL_SAFE_NO_PAD.encode(&payload[..71])),
            format!(
                "oppk1.kid1.{}",
                URL_SAFE_NO_PAD.encode([&payload[..], &[0u8]].concat())
            ),
            format!("oppk1.kid1.{}", URL_SAFE_NO_PAD.encode(&flipped)),
            "oppk1.kid1.".to_string(),
            "oppk1.kid1".to_string(),
            format!("kid1.{encoded}"),
            String::new(),
        ];
        for case in cases {
            assert_eq!(
                unwrap_key(&source, "caller-a", "acme", &case).err(),
                Some(CryptoError::CannotOpen)
            );
        }
    }

    #[test]
    fn tokens_are_deterministic_and_separated() {
        let (_, key, _) = fixture();
        let other_key = generate_data_key().expect("key");
        let base = token(&key, "caller-a", "national_id", "V00000000").expect("token");
        assert!(base.starts_with("oppt1."));
        assert_eq!(base.len(), "oppt1.".len() + 43);
        assert_eq!(decode(&base, "oppt1.").len(), 32);
        assert!(base == token(&key, "caller-a", "national_id", "V00000000").expect("token"));
        let different = [
            token(&key, "caller-b", "national_id", "V00000000").expect("token"),
            token(&other_key, "caller-a", "national_id", "V00000000").expect("token"),
            token(&key, "caller-a", "email", "V00000000").expect("token"),
            token(&key, "caller-a", "national_id", "V00000001").expect("token"),
            token(&key, "caller-", "anational_id", "V00000000").expect("token"),
        ];
        for other in different {
            assert!(other != base);
        }
        assert!(token(&key, "caller-a", "email", "")
            .expect("token")
            .starts_with("oppt1."));
    }

    #[test]
    fn the_token_follows_the_pinned_derivation() {
        let (_, key, _) = fixture();
        let mut info = b"opp-token".to_vec();
        info.extend_from_slice(&[0, 0, 0, 8]);
        info.extend_from_slice(b"caller-a");
        info.extend_from_slice(&[0, 0, 0, 5]);
        info.extend_from_slice(b"email");
        let mut okm = [0u8; 32];
        Hkdf::<Sha256>::new(None, key.0.as_slice())
            .expand(&info, &mut okm)
            .expect("expand");
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&okm).expect("mac");
        mac.update(b"user@example.com");
        let expected = format!(
            "oppt1.{}",
            URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
        );
        assert!(token(&key, "caller-a", "email", "user@example.com").expect("token") == expected);
    }

    #[test]
    fn normalise_table() {
        let table = [
            (Normalize::None, " V-12.345.678 ", " V-12.345.678 "),
            (Normalize::Trim, " V-12.345.678 ", "V-12.345.678"),
            (
                Normalize::Trim,
                "\t\u{a0}user@example.com\n",
                "user@example.com",
            ),
            (Normalize::Lower, "  ÁnGel ", "ángel"),
            (Normalize::Lower, "User@Example.COM", "user@example.com"),
            (Normalize::Digits, "V-12.345.678", "12345678"),
            (Normalize::Digits, "٣4 five", "4"),
            (Normalize::AlnumUpper, "V-12.345.678", "V12345678"),
            (Normalize::AlnumUpper, "v12345678", "V12345678"),
            (Normalize::AlnumUpper, " á-b c\u{a0}1 ", "BC1"),
            (Normalize::None, "", ""),
            (Normalize::Digits, "", ""),
        ];
        for (mode, input, expected) in table {
            assert_eq!(mode.apply(input).as_str(), expected);
        }
    }

    #[test]
    fn normalise_modes_parse_from_their_names() {
        let table = [
            ("\"none\"", Normalize::None),
            ("\"trim\"", Normalize::Trim),
            ("\"lower\"", Normalize::Lower),
            ("\"digits\"", Normalize::Digits),
            ("\"alnum_upper\"", Normalize::AlnumUpper),
        ];
        for (text, expected) in table {
            assert_eq!(
                serde_json::from_str::<Normalize>(text).expect("mode"),
                expected
            );
        }
        for bad in ["\"upper\"", "\"None\"", "\"\"", "null", "1", "true"] {
            assert!(serde_json::from_str::<Normalize>(bad).is_err());
        }
        assert_eq!(Normalize::default(), Normalize::None);
    }

    #[test]
    fn matching_alnum_upper_inputs_share_a_token() {
        let (_, key, _) = fixture();
        let first = Normalize::AlnumUpper.apply("V-12.345.678");
        let second = Normalize::AlnumUpper.apply("v12345678");
        assert!(
            token(&key, "caller-a", "national_id", &first).expect("token")
                == token(&key, "caller-a", "national_id", &second).expect("token")
        );
    }

    /// Buffers that hold a key or a plain value are wiped on drop (checked at compile
    /// time), and wiping really clears the bytes.
    #[test]
    fn secret_buffers_are_wiped_on_drop() {
        fn wiped_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        wiped_on_drop::<DataKey>();
        wiped_on_drop::<Opened>();
        wiped_on_drop::<crate::request::Secret>();
        wiped_on_drop::<Zeroizing<[u8; KEY_LEN]>>();
        wiped_on_drop::<Zeroizing<Vec<u8>>>();
        wiped_on_drop::<Zeroizing<String>>();

        use zeroize::Zeroize as _;
        let mut key = generate_data_key().expect("key");
        key.0.zeroize();
        assert_eq!(key.0.as_slice(), [0u8; KEY_LEN]);
        let mut normalised = Normalize::AlnumUpper.apply("V-00000000");
        normalised.zeroize();
        assert!(normalised.is_empty());
    }

    /// Secret-bearing types offer no `Clone` or `Debug` (checked at compile time).
    #[test]
    fn secret_types_expose_no_clone_or_debug() {
        trait Probe {
            const CLONE: bool = false;
            const DEBUG: bool = false;
        }
        impl<T: ?Sized> Probe for T {}
        struct IsClone<T: ?Sized>(std::marker::PhantomData<T>);
        impl<T: Clone> IsClone<T> {
            const CLONE: bool = true;
        }
        struct IsDebug<T: ?Sized>(std::marker::PhantomData<T>);
        impl<T: std::fmt::Debug> IsDebug<T> {
            const DEBUG: bool = true;
        }
        const { assert!(!IsClone::<DataKey>::CLONE) };
        const { assert!(!IsDebug::<DataKey>::DEBUG) };
        const { assert!(!IsClone::<MasterKey>::CLONE) };
        const { assert!(!IsDebug::<MasterKey>::DEBUG) };
        const { assert!(!IsClone::<Opened>::CLONE) };
        const { assert!(!IsDebug::<Opened>::DEBUG) };
        // The probe itself works: these two are true.
        const { assert!(IsClone::<String>::CLONE) };
        const { assert!(IsDebug::<String>::DEBUG) };
    }
}
