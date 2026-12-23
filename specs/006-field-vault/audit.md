# T031 audit: statelessness and zeroization

**Feature**: `006-field-vault` | **Date**: 2026-12-23 | Scope: `vault/src/` (D11, Principle VI)

## Statelessness

- No `static`, `OnceLock`, `thread_local`, cache or map of tenants, keys, ciphertexts or
  tokens exists in `vault/src/`. The source grep in T032 finds no `static` item.
- No file is opened or written: there is no `std::fs` or `File` use.
- `AppState` holds only the master-key source, the configured callers and the limits.
- A data key exists only inside one call of `app::process`, as a local `DataKey`.

## Buffers the vault owns (wiped on drop)

| Buffer | Type | Where |
|---|---|---|
| Master key bytes | `Zeroizing<[u8; 32]>` | `keys::MasterKey` |
| Raw configuration text, decoded key | `Zeroizing<String>`, `Zeroizing<[u8; _]>` | `config::from_lookup`, `parse_master_keys` |
| Request body | `Zeroizing<Vec<u8>>`, replaced (and wiped) when it grows | `app::read_body`, `app::append` |
| Request values | `request::Secret` over `Zeroizing<String>` | `request.rs` |
| Unwrapped data key | `crypto::DataKey` over `Zeroizing<[u8; 32]>` | `crypto::unwrap_key`, `generate_data_key` |
| Wrap and unwrap payloads | `Zeroizing<[u8; 72]>`, `Zeroizing<Vec<u8>>` | `crypto::wrap`, `unwrap_key` |
| Seal input copy | `Zeroizing<Vec<u8>>`, encrypted in place | `crypto::seal` |
| Opened value | `crypto::Opened` over `Zeroizing<Vec<u8>>`, decrypted in place | `crypto::open` |
| Normalised token input | `Zeroizing<String>` | `crypto::Normalize::apply` |
| Derived token key | `Zeroizing<[u8; 32]>` | `crypto::token` |
| Bearer-token digest | `Zeroizing<[u8; 32]>` | `auth::authenticate` |
| Keygen key, token and output | `Zeroizing<_>` | `keygen::generate` |

The XChaCha20-Poly1305 cipher object wipes its own key copy on drop
(`chacha20poly1305` 0.10).

`MasterKey`, `DataKey`, `Opened` and `Secret` have no `Clone`, `Debug`, `Display` or
`Serialize`. `Caller` and `Config` have a manual `Debug` that prints no hash or key.
Tests: `crypto::tests::secret_types_expose_no_clone_or_debug`,
`crypto::tests::secret_buffers_are_wiped_on_drop`,
`keys::tests::caller_debug_shows_the_name_and_never_the_hash`,
`config::tests::config_debug_prints_no_secret`.

## Not wiped (freed only) — stated in the README

- HTTP and JSON framework buffers: hyper's read and write buffers, `serde_json`'s scratch
  buffer for strings with escapes, the response body handed to the HTTP layer (it holds
  opened values on `open`).
- The internal state of `hmac` 0.12, `hkdf` 0.12 and `sha2` 0.10. These versions offer no
  zeroization, so D7's "HMAC state … zeroized" holds only for the derived key buffer.
  Accepted by the owner on 2026-12-23.
- The process environment block from which `OPP_VAULT_MASTER_KEYS` was read.
- `str::to_lowercase` may reallocate while building the `lower` form before the result is
  moved into its zeroizing buffer.
- Wrapped keys, ciphertexts and tokens are not treated as secret buffers: they are the
  artefacts the caller stores.
