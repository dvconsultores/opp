# Feature Specification: Docker image and public documentation

**Feature Branch**: `004-docker-image`

**Created**: 2026-12-06

**Status**: Draft

**Input**: User description: "004-docker-image: deliver OPP as a container image and complete the repository's public documentation. The user deferred the docker-compose example and any GitHub Actions; the spec must say so explicitly and must not include them."

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Five-minute Docker quickstart (Priority: P1)

A developer clones the repository, builds the image, and runs OPP in a hardened container:
read-only root filesystem, all capabilities dropped, no-new-privileges, published only on
loopback. Inside the container OPP listens on the container interface, prints the
expected non-loopback warning, answers `/healthz`, and proxies a chat request exactly as
the standalone binary does.

**Why this priority**: this is the delivery channel promised by the constitution; without
a working image, deployment stays a source-build exercise.

**Independent Test**: from a clean checkout, `docker build` succeeds, `docker run` with the
three hardening flags answers `/healthz` on `127.0.0.1:8080`, and `docker image inspect`
shows the nonroot user; the file list from `docker create` + `docker export | tar -t`
contains only the base files plus the binary.

**Acceptance Scenarios**:

1. **Given** the repository at the release tag, **When** `docker build` runs, **Then** it
   produces an image built from the official Rust builder image matching
   `rust-toolchain.toml` and the distroless runtime image pinned by digest.
2. **Given** the built image, **When** it runs with `--read-only --cap-drop=ALL
   --security-opt=no-new-privileges -p 127.0.0.1:8080:8080`, **Then** `GET /healthz`
   returns exactly `{"status":"ok"}`.
3. **Given** the running container, **When** the image is inspected, **Then** the user is
   65532 (nonroot) and the entrypoint is the `opp` binary.
4. **Given** the image contents, **When** they are listed, **Then** no source file,
   `specs/`, `.git/` or build tooling is present.

---

### User Story 2 - Public documentation (Priority: P2)

A newcomer finds a README that says what exists (specs 001–003 done, 004–005 planned),
lists every error code OPP can return, explains the streaming limitations, gives a
five-minute Docker quickstart and a deployment section for a private network behind a
reverse proxy, and links to SECURITY.md and CONTRIBUTING.md; those two files state how to
report vulnerabilities and how to contribute.

**Why this priority**: the constitution makes documentation part of done, and the
repository is now public.

**Independent Test**: the README sections and the two files exist, the quickstart commands
match `contracts/image.md`, SECURITY.md has no email address and no SLA, and no compose
file or GitHub Actions workflow was added.

**Acceptance Scenarios**:

1. **Given** the README, **When** the Docker quickstart is followed, **Then** it builds
   and runs OPP with the hardening flags and a loopback-only port, and the curl example
   succeeds.
2. **Given** a reader of SECURITY.md, **When** they find a vulnerability, **Then** they are
   told to use GitHub private vulnerability reporting, what counts as a vulnerability, and
   that only the latest `main` is supported, with no SLA.
3. **Given** a reader of CONTRIBUTING.md, **When** they prepare a change, **Then** they
   find the constitution, the Spec Kit workflow, the test requirement (leak tests for
   masking/forwarding/restore), the dependency rule, the commit style and the branch model.

---

### User Story 3 - Hardened runtime (Priority: P3)

An operator runs the image on a read-only filesystem with no capabilities and no privilege
escalation; OPP writes nothing and stays on the internal network. All examples publish on
loopback only, and the image carries no HEALTHCHECK because distroless has no shell or
curl; the docs tell orchestrators to probe `/healthz` instead.

**Why this priority**: the security posture is the product; the delivery format must not
weaken it.

**Independent Test**: run the image with the three flags, confirm it starts and serves,
confirm `docker inspect` shows no healthcheck, and confirm the documented commands never
publish a public interface.

**Acceptance Scenarios**:

1. **Given** the hardened run command, **When** OPP starts, **Then** it prints the
   non-loopback warning (expected on `0.0.0.0`) and writes nothing to disk.
2. **Given** the image metadata, **When** inspected, **Then** there is no `HEALTHCHECK`.
3. **Given** every example in the docs, **When** followed, **Then** the published port is
   `127.0.0.1:8080:8080`, never a public interface.

---

### Edge Cases

- The builder needs a C compiler; cmake is used only if the build actually requires it
  (the platform build was verified without cmake on x86_64 Linux glibc; the image build
  verifies its own target).
- The distroless runtime must include the system CA certificates that the platform TLS
  verifier uses, or every https upstream call fails.
- A digest pin that no longer resolves stops the build; the pinned digest is part of the
  contract.
- Running with a read-only root filesystem and no `/tmp` writable: OPP writes nothing, so
  it must start and serve.
- The container listens on `0.0.0.0:8080`, so the warning prints by design.
- Image size is reported, not targeted; a large image is a documentation fact, not a
  failure.
- The default log level inside the image is [NEEDS CLARIFICATION: `info` (the binary
  default), `warn`, or `error`? The image could stay quiet by default].
- The binary path inside the image is [NEEDS CLARIFICATION: `/opp`, `/usr/local/bin/opp`
  or `/bin/opp`? It affects the ENTRYPOINT and the file-list check].
- The builder image is [NEEDS CLARIFICATION: pinned by digest as well as tag, pinned by
  tag only (matching `rust-toolchain.toml`), or allowed to float to the latest patch?].

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: The repository MUST contain a multi-stage `Dockerfile` at its root that
  builds `opp-server` in release mode.
- **FR-002**: The builder stage MUST use an official Rust image matching
  `rust-toolchain.toml` and run `cargo build --release --locked -p opp-server`.
- **FR-003**: The builder MUST install only what the build needs: a C compiler, and cmake
  only if the target build actually requires it (verified in the build).
- **FR-004**: The runtime stage MUST use `gcr.io/distroless/cc-debian12:nonroot`, pinned
  by digest, and MUST include the system CA certificates the platform TLS verifier needs.
- **FR-005**: The image MUST contain only the `opp` binary on top of the base: no source,
  no `specs/`, no `.git/`, no build tooling.
- **FR-006**: The image MUST run as the distroless nonroot user (uid 65532).
- **FR-007**: The image MUST set `OPP_BIND=0.0.0.0:8080` and `EXPOSE 8080` (documentation
  only), and MUST document that the non-loopback warning is expected.
- **FR-008**: The image MUST work with `--read-only --cap-drop=ALL
  --security-opt=no-new-privileges`; every example MUST publish on
  `127.0.0.1:8080:8080` only.
- **FR-009**: The image MUST NOT contain a `HEALTHCHECK`; the documentation MUST tell
  orchestrators to probe `GET /healthz`.
- **FR-010**: A `.dockerignore` MUST exclude `target/`, `.git/`, `specs/`, `.specify/`,
  `.claude/`, `.dsh/` and anything else not needed to build.
- **FR-011**: The README MUST gain a five-minute Docker quickstart (`docker build`, then
  `docker run` with the flags from FR-008, then the curl example) and a "Deployment"
  section for a private network behind a reverse proxy (prose plus one minimal
  reverse-proxy snippet; no compose file), linking SECURITY.md and CONTRIBUTING.md.
- **FR-012**: The README's status and specs sections MUST state that 001–003 are done and
  004–005 are planned, and the error table MUST list every proxy code from
  `specs/002-chat-completions-proxy/contracts/http.md`.
- **FR-013**: SECURITY.md MUST direct reporters to GitHub private vulnerability reporting
  (`https://github.com/dvconsultores/opp/security/advisories/new`), state what counts
  (masking bypass, values in logs or errors, restore errors that expose values, network
  posture), state that only the latest `main` is supported, and state that there is no
  support commitment or SLA and no email address.
- **FR-014**: CONTRIBUTING.md MUST put the constitution first, describe the Spec Kit
  workflow (specify → clarify → plan → tasks → implement), require tests (leak tests for
  masking, forwarding or restore), require a written justification for any new runtime
  dependency, specify commit style `type: description`, and describe the branch model
  (feature branches into `develop`, `main` receives releases from `develop`).
- **FR-015**: The spec MUST state explicitly that the docker-compose example and GitHub
  Actions are deferred by the user and added when requested; the repository MUST NOT
  contain a compose file or an Actions workflow for this feature.
- **FR-016**: `quickstart.md` MUST carry an acceptance checklist that builds the image, runs
  it read-only, checks `/healthz` from the host, inspects the nonroot user, lists the
  image's files via `docker create` + `docker export | tar -t`, and reports the image
  size, without calling any real upstream API.
- **FR-017**: The image MUST NOT add a new runtime dependency; the binary and its
  dependency set stay as in 002/003.
- **FR-018**: The documented commands and the image MUST keep OPP on the internal network:
  no example binds a public interface.

### Key Entities *(include if data involved)*

- **Dockerfile**: multi-stage, builder and distroless runtime.
- **`.dockerignore`**: the build context filter.
- **Image metadata**: user, entrypoint, env, exposed port, digest pins, no healthcheck.
- **Documentation set**: README quickstart/deployment, SECURITY.md, CONTRIBUTING.md,
  `quickstart.md` acceptance checklist.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A newcomer can build and run OPP in a container in under five minutes
  following the README, and `/healthz` answers `{"status":"ok"}` on loopback.
- **SC-002**: The container runs with a read-only root filesystem, all capabilities
  dropped and no-new-privileges, and starts and serves.
- **SC-003**: `docker image inspect` shows uid 65532 and no healthcheck; the file list
  from `docker create` + `docker export | tar -t` contains only the base files plus the
  binary (and its path is the one pinned in the contract).
- **SC-004**: No example binds a public interface; every published port is
  `127.0.0.1:8080:8080`.
- **SC-005**: SECURITY.md and CONTRIBUTING.md exist with the content FR-013/FR-014
  require; no email address appears in SECURITY.md.
- **SC-006**: The repository contains no `docker-compose` file and no GitHub Actions
  workflow for this feature (deferred by the user).

## Assumptions

- Docker is available on the developer machine (verified in the report); the image build
  may need network access for the base images and crates.
- The builder image tag follows `rust-toolchain.toml`; the exact digest pins are part of
  the contract.
- The image is built and run locally for verification; pushing it to a registry is out of
  scope.
- The docker-compose example and GitHub Actions are deferred by the user and added when
  requested; their absence is deliberate, not an omission.
- The image does not change OPP's behavior: configuration, masking, proxy and streaming
  are those of 002/003.
- Out of scope: audio transcription (005), registry publishing, compose, CI.
