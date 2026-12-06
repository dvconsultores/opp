# Tasks: Docker image and public documentation

**Input**: Design documents from `specs/004-docker-image/`
**Prerequisites**: plan.md, spec.md, quickstart.md

## Phase 1: Image

- [ ] T001 Write the root `Dockerfile` (D1, D2): builder pinned by tag + digest, install
      `build-essential` only (no cmake; record the result), `cargo build --release
      --locked -p opp-server`, distroless runtime pinned by digest, binary at
      `/usr/local/bin/opp`, `OPP_BIND=0.0.0.0:8080`, `OPP_LOG_LEVEL=info`, `EXPOSE
      8080`, `USER 65532`, no `HEALTHCHECK`.
- [ ] T002 Write `.dockerignore` (D4).
- [ ] T003 Build the image and record the build time and size; if `aws-lc-sys` needs
      cmake, add it and note the finding.

## Phase 2: Documentation

- [ ] T004 README: add the Docker quickstart and Deployment sections, link SECURITY.md and
      CONTRIBUTING.md (D5).
- [ ] T005 Write `SECURITY.md` (D6).
- [ ] T006 Write `CONTRIBUTING.md` (D7).
- [ ] T007 Write `quickstart.md` with the acceptance checklist and expected outputs (D8).

## Phase 3: Acceptance

- [ ] T008 Run acceptance checks 1–7: build, inspect, file list, hardened run, SIGTERM
      exit 0, bad config exit 2, workspace fmt/clippy/test. Fix within the spec if
      something fails; stop if a fix needs an unpinned change.
- [ ] T009 Commit per phase and merge into `develop` (not `main`); delete the local
      branch; remove the local test image.

## Dependencies

T001/T002 before T003; T004–T007 independent of the build; T008 last.
