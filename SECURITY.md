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

## What does not count

- Values the caller did not declare.
- Amounts, quantities, percentages and dates that stay visible by design.
- Values the caller sends around OPP, or anything in the caller's own logs.
- Audio sent to an external transcription service (audio relay is a later spec).
