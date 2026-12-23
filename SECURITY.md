# Security

OPP is an open source project, not a product: there is **no support commitment or SLA**.

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub private vulnerability reporting:

https://github.com/dvconsultores/opp/security/advisories/new

Do not open a public issue for a vulnerability. There is no email address for reports.

Only the latest `main` is supported.

## What to include in a report

- the commit or image digest you tested;
- steps to reproduce;
- a minimal request;
- expected versus actual result.

**reproduce with invented data only. Never include real personal data, real API keys or
captured production traffic in a report; a report must not become a leak itself.**

## What counts as a vulnerability

- A masking bypass: a declared value reaches the upstream request (message content,
  tool-call arguments, data-block fields the caller marked `mask`, or headers) or appears
  anywhere it should not.
- A declared value appears in OPP's logs or in an error body.
- A restore error that exposes a declared value, or restores a value into the wrong place.
- A network-posture problem: OPP exposes itself beyond the internal network, the
  documentation suggests a public bind, or the container image weakens the posture
  (writable filesystem, root user, capabilities, published public port).

### In the field vault (`opp-vault`)

- A separation bypass: a ciphertext, wrapped key or search token made for one caller
  namespace, tenant or field opens or matches under another.
- An authentication bypass: any vault endpoint other than `GET /healthz` answers without a
  valid caller credential, or a request body can choose its namespace.
- A value, ciphertext, search token, wrapped key, master key, data key, caller token hash,
  bearer token or `Authorization` header appears in the vault's logs, in an error body or
  in panic output.
- A `cannot_open` response that tells causes apart (anything but the `item` number differs
  between a wrong tenant, a wrong field, a tampered value and so on), or a failed batch
  that returns some results.
- A tampered or truncated ciphertext or wrapped key that opens.
- A rotation mistake: `rewrap` changes or reveals the data key, or a wrapped key still
  opens after its master key was removed from the configuration.
- A limit that is not enforced (items, value size, body size), or cryptographic work done
  before authentication and validation.

## What does not count

- Values the caller did not declare.
- Amounts, quantities, percentages and dates that stay visible by design.
- Values the caller sends around OPP, or anything in the caller's own logs.
- Audio sent to an external transcription service (audio relay is a later spec).
- In the vault, behaviour that is documented and accepted:
  - the equality leak of search tokens: two rows with the same token in the same
    namespace, tenant and field hold the same value;
  - loss of every copy of a master key makes the values sealed under it unrecoverable;
  - a caller whose credential is stolen can ask the vault to open that caller's values;
  - someone holding both a master key and a copy of the database can read sealed values;
  - request and response buffers held by the HTTP and JSON layers, and the internal state
    of the HMAC and HKDF implementations, are freed but not wiped.
