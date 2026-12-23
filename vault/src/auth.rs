//! Caller authentication (D9, contracts/http.md "Authentication").
//!
//! The presented bearer token is hashed with SHA-256 and the digest is compared with
//! every configured caller digest in constant time. Nothing here touches a master key,
//! a data key or any cipher, and nothing here can print a token or a hash.

use sha2::{Digest, Sha256};
use subtle::{Choice, ConditionallySelectable, ConstantTimeEq};
use zeroize::Zeroizing;

use crate::keys::Caller;

const SCHEME: &[u8] = b"Bearer ";

/// The token of an `Authorization` header value: exactly `Bearer`, one ASCII space, and
/// a non-empty token of visible ASCII bytes. `None` for anything else.
fn bearer_token(header: &[u8]) -> Option<&[u8]> {
    let token = header.strip_prefix(SCHEME)?;
    if token.is_empty() || !token.iter().all(|byte| (0x21..=0x7e).contains(byte)) {
        return None;
    }
    Some(token)
}

/// Compares `digest` with every caller's digest. Returns the matching index, if any,
/// and how many callers were compared (always all of them).
fn select(callers: &[Caller], digest: &[u8; 32]) -> (Option<usize>, usize) {
    let mut found = Choice::from(0u8);
    let mut index = 0u32;
    let mut visited = 0usize;
    for (position, caller) in callers.iter().enumerate() {
        let matches = digest.ct_eq(caller.token_hash());
        let position = u32::try_from(position).unwrap_or(u32::MAX);
        index.conditional_assign(&position, matches);
        found |= matches;
        visited += 1;
    }
    if bool::from(found) {
        (usize::try_from(index).ok(), visited)
    } else {
        (None, visited)
    }
}

/// Authenticates a request from its `Authorization` header values. Exactly one header
/// must be present. Returns the caller, whose name is the namespace.
pub fn authenticate<'a>(callers: &'a [Caller], headers: &[&[u8]]) -> Option<&'a Caller> {
    let [header] = headers else {
        return None;
    };
    let token = bearer_token(header)?;
    let digest = Zeroizing::new(<[u8; 32]>::from(Sha256::digest(token)));
    let (index, _) = select(callers, &digest);
    callers.get(index?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh random token (43 visible ASCII characters) and its caller.
    fn caller(name: &str) -> (Caller, String) {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("random");
        let token = crate::logging::hex(&bytes);
        let hash = <[u8; 32]>::from(Sha256::digest(token.as_bytes()));
        (Caller::new(name, hash), token)
    }

    fn callers() -> (Vec<Caller>, Vec<String>) {
        let mut all = Vec::new();
        let mut tokens = Vec::new();
        for name in ["caller-a", "caller-b", "caller-c"] {
            let (caller, token) = caller(name);
            all.push(caller);
            tokens.push(token);
        }
        (all, tokens)
    }

    #[test]
    fn a_valid_token_selects_its_own_caller() {
        let (callers, tokens) = callers();
        for (index, token) in tokens.iter().enumerate() {
            let header = format!("Bearer {token}");
            let found = authenticate(&callers, &[header.as_bytes()]).expect("caller");
            assert_eq!(found.name(), callers[index].name());
        }
    }

    #[test]
    fn missing_malformed_and_unknown_credentials_are_refused() {
        let (callers, tokens) = callers();
        let token = &tokens[0];
        let (_, unknown) = caller("caller-x");
        let cases: Vec<String> = vec![
            String::new(),
            "Bearer".to_string(),
            "Bearer ".to_string(),
            token.clone(),
            format!("bearer {token}"),
            format!("BEARER {token}"),
            format!("Basic {token}"),
            format!("Bearer  {token}"),
            format!("Bearer\t{token}"),
            format!(" Bearer {token}"),
            format!("Bearer {token} "),
            format!("Bearer {token}\n"),
            format!("Bearer {} {}", &token[..8], &token[8..]),
            format!("Bearer {token}\u{e9}"),
            format!("Bearer {unknown}"),
            format!("Bearer {}", &token[..token.len() - 1]),
            format!("Bearer {token}0"),
        ];
        for case in cases {
            assert!(authenticate(&callers, &[case.as_bytes()]).is_none());
        }
        assert!(authenticate(&callers, &[]).is_none());
        assert!(authenticate(&callers, &[b"Bearer \xff\xfe".as_slice()]).is_none());
    }

    #[test]
    fn more_than_one_authorization_header_is_refused() {
        let (callers, tokens) = callers();
        let header = format!("Bearer {}", tokens[0]);
        assert!(authenticate(&callers, &[header.as_bytes(), header.as_bytes()]).is_none());
    }

    #[test]
    fn every_caller_is_compared_wherever_the_match_is() {
        let (callers, tokens) = callers();
        for token in &tokens {
            let digest = <[u8; 32]>::from(Sha256::digest(token.as_bytes()));
            let (index, visited) = select(&callers, &digest);
            assert!(index.is_some());
            assert_eq!(visited, callers.len());
        }
        let (index, visited) = select(&callers, &[0u8; 32]);
        assert_eq!(index, None);
        assert_eq!(visited, callers.len());
        assert_eq!(select(&[], &[0u8; 32]), (None, 0));
    }

    #[test]
    fn the_token_is_hashed_as_its_exact_bytes() {
        let token = "placeholder-token";
        let hash = <[u8; 32]>::from(Sha256::digest(token.as_bytes()));
        let callers = [Caller::new("caller-a", hash)];
        assert!(authenticate(&callers, &[b"Bearer placeholder-token".as_slice()]).is_some());
        assert!(authenticate(&callers, &[b"Bearer Placeholder-token".as_slice()]).is_none());
    }
}
