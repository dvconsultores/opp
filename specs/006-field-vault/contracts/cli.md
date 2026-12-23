# Contract: `opp-vault` command line (spec 006)

Normative CLI contract for the `opp-vault` binary. HTTP behaviour is in
[http.md](http.md); cryptographic rules are in [crypto.md](crypto.md). No real key,
token or personal value appears in these examples.

## Invocation

| Command | Result |
|---|---|
| `opp-vault` | Start the vault server using `OPP_VAULT_*` configuration. |
| `opp-vault keygen` | Generate a new master key pair, matching active kid hint, caller name/token hash and bearer token; print four lines to stdout; exit 0. |
| `opp-vault keygen <anything>` | Exit 2 and print `opp-vault: usage: opp-vault [keygen]` to stderr; print nothing to stdout. |
| any other first argument | Exit 2 and print `opp-vault: usage: opp-vault [keygen]` to stderr; print nothing to stdout. |

`keygen` does not read, require or validate `OPP_VAULT_*` configuration and never opens
a listener. `opp-vault` with no arguments performs startup validation in
[http.md](http.md) and exits 2 on a configuration error, printing the fixed error to
stderr and nothing to stdout. Runtime listen failure exits 1 with a fixed message that
contains no secret: `opp-vault: cannot listen on OPP_VAULT_BIND`.

## `keygen` output

Exactly these four lines on stdout, in this order, with no blank lines, banners,
comments or trailing text:

```text
OPP_VAULT_MASTER_KEYS=<kid>:<standard-base64-32-byte-key>
OPP_VAULT_ACTIVE_KID=<kid>
OPP_VAULT_CALLERS=<caller-name>:<sha256hex>
bearer_token=<base64url-32-byte-token>
```

- `<kid>` is 16 lowercase hex characters generated from 8 random bytes.
- `<standard-base64-32-byte-key>` is standard padded base64 of 32 random bytes.
- `<caller-name>` is `caller-` followed by 8 lowercase hex characters generated from 4
  random bytes; it matches `[a-z0-9-]{1,32}`.
- `<base64url-32-byte-token>` is the unpadded base64url encoding of 32 random bytes (43
  characters).
- `<sha256hex>` is the lowercase hex SHA-256 of the exact token string's UTF-8 bytes
  (64 characters). It is the only form the server configuration stores; the plaintext
  token is shown once on stdout.

The generated values satisfy the configuration rules in
[http.md](http.md): the kid is valid, the key decodes to exactly 32 bytes, the caller
name is valid and the hash is 64 lowercase hex characters. Every invocation generates
fresh independent values. On success nothing is written to stderr. On an RNG failure
`keygen` exits 1 and prints `opp-vault: keygen failed` to stderr, with no partial output
line.

The output can be used directly in a shell (values contain no whitespace):

```bash
eval "$(opp-vault keygen)"
export OPP_VAULT_MASTER_KEYS OPP_VAULT_ACTIVE_KID OPP_VAULT_CALLERS
# "$bearer_token" is now the Authorization: Bearer value for curl examples.
```

Do not save the output to a file or log it; the token is a bearer credential and the
master key protects every wrapped data key. The README quickstart uses fresh output in
shell variables only.

## stdout and stderr

Server mode logs startup/warning/request JSON lines to stdout (levels per
[http.md](http.md)); fatal configuration/listen errors are fixed messages on stderr with
no secret. `keygen` writes only its four stdout lines on success and a fixed error on
stderr on failure. No command logs a generated key, token, hash or configuration value.
