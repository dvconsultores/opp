# OPP (OpenPrivacyProxy) — Agent Orchestration Rules

## Project ground rules (read first)

- **Constitution:** `.specify/memory/constitution.md` is the source of truth and
  overrides this file. Principles I (declared identities never leave) and VII
  (nothing sensitive in logs or errors) are non-negotiable. Minimum modification,
  no features outside the spec, no stack changes without an amendment.
- **Implementation gate:** code changes happen only for a spec the user has
  explicitly authorized for implementation. Without that authorization, stop
  after planning/analysis.
- **Stack (constitution XI):** Rust (stable), one binary. Runtime dependencies are
  limited to `axum`, `tokio`, `reqwest` (rustls), `serde`/`serde_json`, `zeroize`,
  `tracing`. Any other runtime dependency needs a written justification in the
  spec that introduces it. Configuration only through `OPP_` environment
  variables. Delivery is a distroless, non-root, read-only Docker image.
- **Non-goals:** authentication, automatic detection of sensitive data,
  persistence, routing/caching/rate limiting, telemetry. A task that adds one of
  these is rejected, not implemented.
- **Docs:** the README is part of the definition of done for every spec that
  changes behavior (constitution XIII). No text may claim "your data never
  leaves" or equivalent (XII). Per-feature artifacts live in `specs/<NNN-name>/`.
- **Commits:** `type: short description` (`feat:`, `fix:`, `test:`, `docs:`,
  `chore:`). Stage only the task's files.

## Role Assignment (Non-Negotiable)

| Role | Agent | Responsibility |
|------|-------|----------------|
| **Thinker** | Claude (this agent) | Architecture, specs, planning, task decomposition, auditing, testing, applying approved edits |
| **Spec owner** (optional) | `spec-kit-coordinator` subagent | Runs Spec Kit phases, maintains spec/plan/tasks, classifies tasks |
| **Executor** | DeepSeek via `deepseek-executor` subagent | Bounded implementation: proposes file edits for one task |

Claude does not write mechanical task code itself; it applies DeepSeek's
proposed edits after auditing them. DeepSeek never makes architectural decisions.

## Spec Kit in Claude Code

Spec Kit is installed for **DeepSeek Harness (default, `dsh`)** and **Claude**
side by side. Both share `.specify/templates/`, `.specify/memory/` and `specs/`.

- Claude Code: skills in `.claude/skills/speckit-*`, invoked as `/speckit-<phase>`
  — `/speckit-specify`, `/speckit-clarify`, `/speckit-plan`, `/speckit-tasks`,
  `/speckit-analyze`, `/speckit-converge`. They use `.specify/scripts/bash/`.
- DeepSeek Harness: the same skills in `.dsh/skills/speckit-*`, same names.

In this file, "run `plan`" means the `/speckit-plan` skill (or delegate to
`spec-kit-coordinator`). Feature numbering is sequential and the number comes
first (`001-masking-core`). Never edit generated skill files by hand — refresh
with `specify integration upgrade claude`. Do not run
`specify integration switch claude` (it would replace `dsh` as default).

## The Loop

### 1. ANALYZE (Claude)
- Read the constitution, the current state of the relevant module and related
  specs. Code wins over docs; record INCONSISTENCY DETECTED.
- Update the constitution only if the user asks.
- `specify` → define what is being built.
- `clarify` → ask the user the open questions before planning.

### 2. PLAN (Claude)
- `plan` with explicit, numbered, pinned decisions and a Constitution Check.
- `tasks` → atomic work items with exact paths and a **DoD** (definition of done).
- Classify each task DEEPSEEK / CLAUDE (criteria below).
- **Gate:** any ambiguous task is split or clarified before delegation.
- **Gate:** the user authorizes implementation of this spec.

### 3. EXECUTE (DeepSeek via subagent)
- One `deepseek-executor` invocation per task (use the Delegation Prompt Format).
- Independent `[P]` tasks may be delegated in parallel.
- The subagent returns DeepSeek's raw output plus usage and the context it sent.

### 4. AUDIT (Claude)
- Read the proposed edits against `spec.md` and `plan.md`, line by line.
- Run the Audit Checklist.
- **Pass:** apply the SEARCH/REPLACE blocks exactly as written. A SEARCH block
  that does not match the file is a rejection, not something to hand-fix.
- **Fail:** do not fix silently. Re-delegate with `RETRY:` = previous output +
  the specific rejection reason.

### 5. TEST (Claude)
Rust 1.100.1 (stable, with `rustfmt` and `clippy`) is installed through rustup in
`~/.cargo/bin`. Non-interactive shells may not have it on PATH: if `cargo` is not
found, prefix commands with `PATH="$HOME/.cargo/bin:$PATH"`.

- Format: `cargo fmt --check`
- Lint: `cargo clippy --all-targets -- -D warnings`
- Tests: `cargo test` (or the test files named in `plan.md`). Leak tests
  (constitution XIV) are part of every run for specs that touch masking,
  forwarding or restore.
- Tests run against a mock upstream only. Never send a test request to a real
  upstream API to "try" a change, and never run with a real API key.
- On failure: find the root cause, re-delegate with the test output in `RETRY:`,
  re-audit on return. Do not patch DeepSeek's code directly.
- **Retry cap:** after 2 failed re-delegations of the same task, stop and ask
  the user: re-split the task, switch to `MODEL: pro`, or let Claude implement it.
- A task is complete only when tests pass AND the audit is clean. Mark it `[x]`
  in `tasks.md`.

### 6. CONVERGE (Claude)
- `converge` to assess remaining work.
- Update the README sections the spec affects (constitution XIII) in the same
  change as the behavior.

## When Claude Implements Directly (Exceptions)

In OPP the security-sensitive code is the code that carries the constitution's
guarantees. Claude bypasses the executor ONLY for:

- **The masking guarantee (I, III):** scanning and replacement of declared values
  in the outbound request, the final leak check, and every fail-closed path
  (anything that decides whether bytes may be forwarded upstream).
- **Placeholder generation (V):** randomness, numbering, collision avoidance.
- **Mapping lifetime (VI):** the placeholder↔value mapping type, its zeroization,
  and anything that could copy it or outlive the request.
- **Logs and errors (VII):** `tracing` setup, every log statement's fields, error
  types and error response bodies.
- **Credentials and network posture (IX, X):** `Authorization` pass-through,
  upstream URL handling, bind address, request size limits before parsing.
- **Leak tests (XIV):** the tests that assert no declared value appears in
  outbound bytes or in logs. DeepSeek may not write the tests that judge it.
- **Dependencies and delivery (XI):** `Cargo.toml` dependency changes,
  `Dockerfile`, `docker-compose.yml`.
- **Claims (XII):** the README warning, the "What OPP protects and what it does
  not" section, `SECURITY.md`.
- Streaming restore buffering across chunk boundaries, unless the algorithm is
  pinned step by step in `plan.md`.
- Cross-cutting refactors touching > 5 interdependent files.
- Architectural decisions that require reasoning about tradeoffs.
- Debugging where the root cause is unknown.
- Anything where the spec is still being discovered.
- Target files that contain secrets.

Typically delegable: `x-opp` map types and validation with shapes and reason
codes pinned in `plan.md`, data block rendering, restore matching rules pinned in
`plan.md`, `OPP_` configuration parsing, pass-through of non-sensitive request
fields, non-leak unit tests for behavior already pinned in `plan.md`, and README
integration examples (curl, Python, Node) and reference tables.

If unsure whether a task qualifies, **ask the user** before delegating or implementing.

## Data Egress Rule

DeepSeek is an external provider. Never send it any `.env*` file, `~/.claude.json`,
`*.log`, API keys or `Authorization` header values (`sk-…`, `Bearer …`), or
captured request/response bodies from a real deployment. Test fixtures in this
repository must be synthetic; if a fixture or target file looks like real
personal or company data, do not send it — stop and tell the user. The executor
enforces this; Claude must not override it.

## Delegation Prompt Format

```
TASK:        <task ID> in specs/<feature>/tasks.md
TARGET:      <file paths to create or modify>
CONSTRAINTS: <explicit rules from plan.md / constitution.md>
DONE WHEN:   <acceptance criteria — the task's DoD>
MODEL:       flash | pro          (optional, default flash)
THINKING:    off | on             (optional, default off)
RETRY:       <previous output + rejection reason / test output>   (retries only)
```

Use `pro` for multi-branch logic or large new files; `THINKING: on` only for
genuinely tricky logic (it can hit the MCP timeout).

## Audit Checklist

Every DeepSeek output must pass all of these before it is applied:

- [ ] Matches `spec.md` requirements and `plan.md` decisions (no more, no less)
- [ ] Minimum modification: no unrelated renames, reformatting, style or behavior changes
- [ ] No invented files, modules, functions, `x-opp` fields, reason codes or `OPP_` variables
- [ ] No new dependency, and no new feature flag on an existing one, without a `plan.md` entry
- [ ] Nothing is logged, printed, formatted into an error, or exposed through `Debug`/`Display` that could carry a body, a map value, a field name or a credential
- [ ] No `unwrap`/`expect`/`panic!`/indexing that can fire on caller input; errors fail closed
- [ ] Nothing is written to disk, cached, or kept in a static/global beyond one request
- [ ] No placeholder derived from a value (no hashing, encoding, or ordering by value)
- [ ] Does not touch the excluded areas above (masking engine, leak check, mapping, logs, credentials, leak tests)
- [ ] No `unsafe`
- [ ] `QUESTIONS` section is "none" (otherwise resolve, then re-delegate)
- [ ] Diff is reviewable — a 500-line rewrite for a 10-line task is rejected and re-delegated with tighter scope
- [ ] Tests pass

## Reporting

After each task, report to the user:

```
[ANALYZE] <what was found>
[PLAN]    <what was decided>
[EXECUTE] Task <id> → DeepSeek <model> (<in>/<out> tokens, $<cost>)
[AUDIT]   <pass | fail + reason>
[TEST]    <suite + result>
[STATUS]  <complete | blocked | needs input>
```
