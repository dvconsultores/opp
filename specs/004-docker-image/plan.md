# Implementation Plan: Docker image and public documentation

**Branch**: `004-docker-image` | **Date**: 2026-12-06 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/004-docker-image/spec.md`

## Summary

Ship OPP as a multi-stage Docker image (Rust builder → distroless nonroot runtime) and
finish the public documentation: README quickstart and deployment, SECURITY.md,
CONTRIBUTING.md, and an acceptance checklist in `quickstart.md`. The compose example and
GitHub Actions stay out, deferred by the user.

## Technical Context

**Toolchain**: host `rustc 1.100.1`; builder image `rust:1.100.1-bookworm`.
**Runtime**: `gcr.io/distroless/cc-debian12:nonroot` (includes the CA bundle the platform
TLS verifier uses).
**Dependencies**: none added (XI); the image ships the existing `opp` binary.
**Verification**: local Docker only (`docker build`, `run`, `inspect`, `create/export`);
no registry push and no real upstream API call.
**Pinned digests** (obtained with `docker pull` then
`docker image inspect --format '{{index .RepoDigests 0}}'`):

- builder: `rust@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85` (tag `rust:1.100.1-bookworm`)
- runtime: `gcr.io/distroless/cc-debian12@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f`

**cmake finding**: the host build of `opp-server` (including `reqwest`/aws-lc-sys) was
verified earlier without cmake, with only `cc`/`gcc` present; the builder therefore
installs `build-essential` only. The image build re-verifies this: if `aws-lc-sys`
requires cmake for the builder target, the build fails and cmake is added with a note.

## Constitution Check

| Principle | Status | How |
|---|---|---|
| I. Stateless | PASS | No state; OPP writes nothing. |
| II. Memory-only mapping | PASS | Unchanged. |
| III. No disk | PASS | Read-only root filesystem works. |
| IV. OPP's own errors | PASS | Unchanged error bodies. |
| V. Untrackable placeholders | PASS | Unchanged. |
| VI. Stateless and memory-only | PASS | No cache/disk. |
| VII. Nothing sensitive in logs | PASS | Log behavior unchanged; docs keep the claim honest. |
| VIII. Faithful restore | PASS | Unchanged. |
| IX. Drop-in | PASS | Same binary/endpoint. |
| X. Internal network only | PASS | Every example publishes on `127.0.0.1:8080:8080`; the deployment section puts OPP behind a reverse proxy; the non-loopback warning is documented as expected in a container. |
| XI. Small and boring | **PARTIAL (deferred by the user)** | The image is distroless, non-root and read-only-compatible; the constitution's compose example is deferred until the user requests it; no new runtime dependency. |
| XII. Honest claims | PASS | README says pseudonymization, not anonymization; SECURITY.md is plain about support. |
| XIII. Documentation | PASS | Quickstart, deployment, SECURITY.md, CONTRIBUTING.md, license link. |
| XIV. Leak tests | PASS | Unchanged; `quickstart.md` runs the existing suite. |
| XV. Audio | N/A | No audio in 004. |

No CRITICAL/HIGH issues. The XI deferral is recorded above and in the spec (FR-015,
SC-006).

## Project Structure

```text
Dockerfile             # multi-stage, root
.dockerignore
README.md              # quickstart, deployment, links
SECURITY.md
CONTRIBUTING.md
specs/004-docker-image/
├── spec.md
├── plan.md
├── tasks.md
├── quickstart.md      # acceptance checklist with expected outputs
└── checklists/requirements.md
```

## Pinned Decisions

**D1. Dockerfile.** Root `Dockerfile`, two stages. Builder:
`FROM rust:1.100.1-bookworm@sha256:e8e9…` (tag + digest); `apt-get install -y
--no-install-recommends build-essential pkg-config`; copy `Cargo.toml`, `Cargo.lock`,
`rust-toolchain.toml`, `src/`, `server/`; `cargo build --release --locked -p opp-server`.

**D2. Runtime.** `FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac…`; `COPY
--from=builder /app/target/release/opp /usr/local/bin/opp`; `ENV OPP_BIND=0.0.0.0:8080
OPP_LOG_LEVEL=info`; `EXPOSE 8080`; `USER 65532`; `ENTRYPOINT ["/usr/local/bin/opp"]`.

**D3. No HEALTHCHECK.** Distroless has no shell or curl; the docs tell orchestrators to
probe `GET /healthz`.

**D4. Build context.** `.dockerignore`: `target/`, `.git/`, `specs/`, `.specify/`,
`.claude/`, `.dsh/`, `.venv/`, `000-*`, `README`-only files not needed for the build,
`*.md` except those copied? (only the files D1 copies are needed).

**D5. README.** Add a five-minute Quickstart with Docker (build, run with
`--read-only --cap-drop=ALL --security-opt=no-new-privileges -p 127.0.0.1:8080:8080`,
curl) and a Deployment section (private network, one minimal nginx TLS/access-control
snippet, links to SECURITY.md and CONTRIBUTING.md; no compose).

**D6. SECURITY.md.** Private reporting via GitHub
(`https://github.com/dvconsultores/opp/security/advisories/new`); what counts (masking
bypass, values in logs or errors, restore errors that expose values, network posture);
only the latest `main`; no support commitment or SLA; no email.

**D7. CONTRIBUTING.md.** Constitution first; Spec Kit workflow (specify → clarify → plan →
tasks → implement); tests required, leak tests for masking/forwarding/restore; no new
runtime dependency without a written justification; commit style `type: description`;
branch model (feature branches → `develop` → releases to `main`).

**D8. Acceptance.** `quickstart.md` lists the checks and expected outputs: build, inspect
(user 65532, entrypoint, env, exposed port), file list (only base + binary + CA bundle),
hardened run with `/healthz` and expected logs, SIGTERM exit 0, bad config exit 2, and the
workspace checks. No real upstream API is called.

**D9. Scope.** No compose file, no GitHub Actions, no registry push; deferred by the
user.

**D10. Image size.** Reported, not targeted.
