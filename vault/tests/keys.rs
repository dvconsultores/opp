//! A7: master-key rotation, rewrap and keygen (spec 006, D2, D3, D17).

mod common;

use std::process::Command;

use common::{
    cannot_open_body, opened_values, start_vault_spec, TestCaller, TestMasterKey, TestVault,
    VaultSpec, CANNOT_OPEN_NO_ITEM,
};
use serde_json::{json, Value};

const VALUE: &str = "user@example.com";

/// The three configurations of a rotation: old key only, both with the new one active,
/// new key only. The callers are the same throughout.
struct Rotation {
    old: TestMasterKey,
    new: TestMasterKey,
    callers: Vec<TestCaller>,
}

impl Rotation {
    fn generate() -> Self {
        let spec = VaultSpec::generate();
        Self {
            old: spec.master_keys[0].clone(),
            new: TestMasterKey::generate(),
            callers: spec.callers,
        }
    }

    async fn start(&self, keys: &[&TestMasterKey], active: &TestMasterKey) -> TestVault {
        start_vault_spec(VaultSpec {
            master_keys: keys.iter().map(|key| (*key).clone()).collect(),
            active_kid: active.kid.clone(),
            callers: self.callers.clone(),
            options: Default::default(),
        })
        .await
    }
}

async fn rewrap(vault: &TestVault, caller: &TestCaller, wrapped: &str) -> (u16, String) {
    vault
        .post(
            "/v1/vault/keys/rewrap",
            Some(&caller.token),
            &json!({"tenant": "acme", "wrapped_key": wrapped}),
        )
        .await
}

fn kid_of(wrapped: &str) -> &str {
    wrapped.split('.').nth(1).expect("kid")
}

#[tokio::test]
async fn keys_returns_a_fresh_wrapped_key_under_the_active_kid() {
    let rotation = Rotation::generate();
    let vault = rotation.start(&[&rotation.old], &rotation.old).await;
    let caller = &rotation.callers[0];
    let (status, body) = vault
        .post(
            "/v1/vault/keys",
            Some(&caller.token),
            &json!({"tenant": "acme"}),
        )
        .await;
    assert_eq!(status, 200);
    let value: Value = serde_json::from_str(&body).expect("json");
    assert_eq!(value.as_object().expect("object").len(), 1);
    let first = value["wrapped_key"].as_str().expect("wrapped_key");
    let parts: Vec<&str> = first.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0], "oppk1");
    assert_eq!(parts[1], rotation.old.kid);
    assert_eq!(parts[2].len(), 96, "72 bytes of unpadded base64url");
    // Two calls give two different data keys: a value sealed under one does not open
    // under the other.
    let second = vault.new_key(caller, "acme").await;
    assert!(first != second);
    let ciphertext = vault
        .seal_values(caller, "acme", first, &[("email", VALUE)])
        .await
        .remove(0);
    let (status, _) = vault
        .open_raw(caller, "acme", &second, &[("email", ciphertext.as_str())])
        .await;
    assert_eq!(status, 422);
}

#[tokio::test]
async fn old_kid_still_opens_while_loaded() {
    let rotation = Rotation::generate();
    let caller = &rotation.callers[0];
    let before = rotation.start(&[&rotation.old], &rotation.old).await;
    let wrapped = before.new_key(caller, "acme").await;
    let ciphertext = before
        .seal_values(caller, "acme", &wrapped, &[("email", VALUE)])
        .await
        .remove(0);
    drop(before);

    let both = rotation
        .start(&[&rotation.old, &rotation.new], &rotation.new)
        .await;
    let (status, body) = both
        .open_raw(caller, "acme", &wrapped, &[("email", ciphertext.as_str())])
        .await;
    assert_eq!(status, 200, "an old-kid wrapped key still opens");
    assert!(opened_values(&body) == [VALUE]);
    // New data keys are wrapped under the active kid.
    assert_eq!(
        kid_of(&both.new_key(caller, "acme").await),
        rotation.new.kid
    );
    // The old wrapped key still seals, too.
    let again = both
        .seal_values(caller, "acme", &wrapped, &[("email", VALUE)])
        .await;
    assert_eq!(again.len(), 1);
}

#[tokio::test]
async fn rewrap_preserves_data_key() {
    let rotation = Rotation::generate();
    let caller = &rotation.callers[0];
    let before = rotation.start(&[&rotation.old], &rotation.old).await;
    let wrapped = before.new_key(caller, "acme").await;
    let ciphertext = before
        .seal_values(caller, "acme", &wrapped, &[("email", VALUE)])
        .await
        .remove(0);
    let (_, token_before) = before
        .token_raw(caller, "acme", &wrapped, "email", VALUE)
        .await;
    drop(before);

    let both = rotation
        .start(&[&rotation.old, &rotation.new], &rotation.new)
        .await;
    let (status, body) = rewrap(&both, caller, &wrapped).await;
    assert_eq!(status, 200);
    let value: Value = serde_json::from_str(&body).expect("json");
    let object = value.as_object().expect("object");
    assert_eq!(object.len(), 2, "only wrapped_key and kid");
    assert_eq!(value["kid"], rotation.new.kid.as_str());
    let rewrapped = value["wrapped_key"]
        .as_str()
        .expect("wrapped_key")
        .to_string();
    assert_eq!(kid_of(&rewrapped), rotation.new.kid);
    assert!(rewrapped != wrapped);

    // Same data key: the old ciphertext opens and the token is unchanged.
    let (status, body) = both
        .open_raw(
            caller,
            "acme",
            &rewrapped,
            &[("email", ciphertext.as_str())],
        )
        .await;
    assert_eq!(status, 200);
    assert!(opened_values(&body) == [VALUE]);
    let (_, token_after) = both
        .token_raw(caller, "acme", &rewrapped, "email", VALUE)
        .await;
    assert!(token_before == token_after, "the token survives the rewrap");

    // Each rewrap uses a fresh nonce, and rewrapping an active-kid key works as well.
    let (_, body) = rewrap(&both, caller, &rewrapped).await;
    let twice: Value = serde_json::from_str(&body).expect("json");
    assert!(twice["wrapped_key"].as_str().expect("wrapped_key") != rewrapped);
    assert_eq!(twice["kid"], rotation.new.kid.as_str());
}

#[tokio::test]
async fn removing_old_kid_breaks_only_unrewrapped() {
    let rotation = Rotation::generate();
    let caller = &rotation.callers[0];
    let before = rotation.start(&[&rotation.old], &rotation.old).await;
    let rewrapped_later = before.new_key(caller, "acme").await;
    let never_rewrapped = before.new_key(caller, "acme").await;
    let kept = before
        .seal_values(caller, "acme", &rewrapped_later, &[("email", VALUE)])
        .await
        .remove(0);
    let lost = before
        .seal_values(caller, "acme", &never_rewrapped, &[("email", VALUE)])
        .await
        .remove(0);
    drop(before);

    let both = rotation
        .start(&[&rotation.old, &rotation.new], &rotation.new)
        .await;
    let (_, body) = rewrap(&both, caller, &rewrapped_later).await;
    let value: Value = serde_json::from_str(&body).expect("json");
    let rewrapped = value["wrapped_key"]
        .as_str()
        .expect("wrapped_key")
        .to_string();
    drop(both);

    let after = rotation.start(&[&rotation.new], &rotation.new).await;
    // The rewrapped key and its sealed values still work.
    let (status, body) = after
        .open_raw(caller, "acme", &rewrapped, &[("email", kept.as_str())])
        .await;
    assert_eq!(status, 200);
    assert!(opened_values(&body) == [VALUE]);
    // Wrapped keys that still name the removed kid fail, on every endpoint.
    for old_wrapped in [&rewrapped_later, &never_rewrapped] {
        let (status, body) = after
            .open_raw(caller, "acme", old_wrapped, &[("email", lost.as_str())])
            .await;
        assert_eq!(status, 422);
        assert!(body == cannot_open_body(1));
        let (status, body) = after
            .token_raw(caller, "acme", old_wrapped, "email", VALUE)
            .await;
        assert_eq!(status, 422);
        assert!(body == cannot_open_body(1));
        let (status, body) = rewrap(&after, caller, old_wrapped).await;
        assert_eq!(status, 422);
        assert!(body == CANNOT_OPEN_NO_ITEM, "rewrap errors carry no item");
    }
}

fn keygen(arguments: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_opp-vault"))
        .args(arguments)
        .env_clear()
        .output()
        .expect("spawn opp-vault")
}

#[test]
fn keygen_stdout_format() {
    let output = keygen(&["keygen"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty(), "nothing on stderr on success");
    let stdout = String::from_utf8(output.stdout).expect("utf-8");
    assert!(stdout.ends_with('\n'));
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "exactly four lines");

    let pair = lines[0]
        .strip_prefix("OPP_VAULT_MASTER_KEYS=")
        .expect("line 1");
    let (kid, key) = pair.split_once(':').expect("kid:key");
    assert_eq!(kid.len(), 16);
    assert!(kid.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(key.len(), 44, "32 bytes of padded standard base64");
    assert_eq!(lines[1], format!("OPP_VAULT_ACTIVE_KID={kid}"));
    let pair = lines[2].strip_prefix("OPP_VAULT_CALLERS=").expect("line 3");
    let (name, hash) = pair.split_once(':').expect("name:hash");
    let suffix = name.strip_prefix("caller-").expect("caller- prefix");
    assert_eq!(suffix.len(), 8);
    assert!(suffix
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(hash.len(), 64);
    assert!(hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    let token = lines[3].strip_prefix("bearer_token=").expect("line 4");
    assert_eq!(token.len(), 43);
    assert!(token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));

    // Fresh values on every run.
    let again = String::from_utf8(keygen(&["keygen"]).stdout).expect("utf-8");
    for (first, second) in stdout.lines().zip(again.lines()) {
        assert!(first != second, "a keygen line repeated across runs");
    }
}

#[test]
fn keygen_rejects_other_arguments_with_the_fixed_usage() {
    for arguments in [
        &["keygen", "extra"][..],
        &["serve"],
        &["--help"],
        &["keygen", "a", "b"],
    ] {
        let output = keygen(arguments);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty(), "nothing on stdout");
        assert_eq!(
            String::from_utf8(output.stderr).expect("utf-8"),
            "opp-vault: usage: opp-vault [keygen]\n"
        );
    }
}
