# Prompt for DeepSeek: implement `001-masking-core`

Paste everything below the line into a DeepSeek session opened in the repository root
(the repository root).

---

You are implementing spec `001-masking-core` of OPP (OpenPrivacyProxy), a Rust library
that replaces caller-declared sensitive values with placeholders in a chat request and
restores them in the response. The user has authorized implementation of this spec and
has chosen to have you execute all of its tasks directly in this session, including the
ones `.claude/CLAUDE.md` would normally reserve for another agent. That file's delegation
loop does not apply to this run; its coding rules still do.

## Read first, in this order

1. `.specify/memory/constitution.md` — overrides everything else.
2. `specs/001-masking-core/spec.md`
3. `specs/001-masking-core/plan.md` — the Pinned Decisions D1–D16 are binding.
4. `specs/001-masking-core/data-model.md`
5. `specs/001-masking-core/contracts/x-opp.md` and `contracts/core-api.md`
6. `specs/001-masking-core/research.md`, `quickstart.md`
7. `specs/001-masking-core/tasks.md` — your work list.

## Before writing code

Run `cargo --version` (expected: 1.100.1 or later, in `~/.cargo/bin`; if the command is
not found, prefix commands with `PATH="$HOME/.cargo/bin:$PATH"`). If Rust is really not
installed, stop and tell the user; do not install it yourself.

## What to do

Execute `tasks.md` from T001 to T027 in order, following its dependency notes. For each
task:

1. Do exactly what the task says, in the files it names.
2. In story phases, write the test task first and run it to see it fail, then implement.
3. Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`.
4. When the task's DoD holds and all three commands pass, mark it `[x]` in `tasks.md`.

Stop after Phase 4 (T016) and report before continuing, so the user can check the
minimum product. Continue with Phases 5–8 when the user says so.

## Hard rules

- Stack: stable Rust, edition 2021. Dependencies are exactly `serde_json` 1 with
  `preserve_order`, `zeroize` 1 and `getrandom` 0.4 (use `getrandom::fill`). Add nothing
  else, not even as a dev-dependency.
- No `unsafe`. No `unwrap`, `expect`, `panic!`, `unreachable!` or unchecked indexing or
  slicing on anything that comes from input, in `src/`. Tests may use `unwrap`.
- No `println!`, `eprintln!`, `dbg!` or logging in `src/`. No file or network access. No
  statics or globals that hold request data.
- Errors carry a fixed reason code and a numeric position only. Never put a value, a
  field name or message text into an error, a `Debug` output or a panic message. Parse
  `x-opp` by hand from `serde_json::Value`; do not derive `Deserialize` for input types.
- Placeholders are never computed from the value: no hashing, no encoding, no ordering by
  value. Numbers come only from `getrandom` as pinned in D11.
- `Mapping` has no `Clone`, no `Serialize`, no derived `Debug`, and is zeroized on drop.
- The public API is exactly `contracts/core-api.md`. Do not add public items.
- Do not weaken, delete, skip or mark `#[ignore]` a test to make it pass (the only
  ignored test is the `perf` one in T025). If a test from the task list seems wrong,
  stop and ask.
- Test fixtures use invented values only (for example "Ana Ruiz", "Lumen Foods",
  "X-000-TEST"). No real people, companies or identifiers. No API keys anywhere.
- Change only files named in `tasks.md`. Do not edit the constitution, `spec.md`,
  `plan.md`, `data-model.md`, the contracts, `.claude/`, `.dsh/` or `.specify/`.
- Commit directly to `develop`; don't create feature branches. Only `main` and `develop`
  exist on GitHub. `main` receives releases from `develop` through a pull request with a
  standard merge commit (`./create-pr.sh`), and only when the user says so.
- Releases (`develop` → `main` PRs) merged through the GitHub website or API are signed
  with the account's email unless GitHub's "Keep my email addresses private" setting is
  on. Confirm with the user that it's on before any web/API merge; otherwise merge
  locally with the noreply identity and push.
- Do not create docker-compose files or GitHub Actions (`.github/workflows/`) until the
  user asks.
- Cargo runs offline against a repo-local cargo home:
  `CARGO_HOME=/home/andres/vsCodeProjects/Opp/.cargo-home CARGO_NET_OFFLINE=true`, and every
  cargo command passes `--locked --offline`. Never use the network, never edit `Cargo.lock`.
- Stage explicit paths only. Never use `git add -A`, `git add .` or `git commit -a`.
  Before every commit, show `git diff --cached --name-only` and confirm that no `.env*`
  file (other than `.env.example`), key, log or build output is staged.
- Never put a token in a remote URL, in git config or in any file.
- Nothing in the README or comments may say that data "never leaves" or anything
  equivalent. OPP does pseudonymization of declared values, not anonymization.

## When something is not pinned

If a behavior you need is not decided in the plan, data model or contracts, or two
documents disagree, do not choose. Stop, quote the two passages or name the gap, and ask
the user. A wrong guess here can leak data.

## Report

After T016 and again at the end, report:

- tasks completed (IDs) and any task not completed, with the reason;
- the exact output summary of `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`
  and `cargo test` (number of tests passed/failed);
- the output of
  `grep -rnE 'unsafe|unwrap\(|expect\(|panic!|println!|eprintln!|dbg!' src/`
  with a note for each hit explaining why it is inside a `#[cfg(test)]` block;
- the contents of `Cargo.toml`;
- every assumption you made and every question you still have.

Do not describe a task as done unless its tests ran and passed in this session.

## Handoff to Claude

End every report with a section `## Prompt for Claude` that contains exactly one fenced
`markdown` code block the user can paste to Claude unchanged. It must be
self-contained and include: the spec and the task IDs covered; what changed (files,
one line each); evidence (fmt/clippy/test per-binary counts, perf time if run, the
source grep result); decisions you made that the instructions did not spell out;
open questions, numbered; the current `git status --short`. End it with: "Review this
and write the next prompt for DeepSeek." Keep it under 60 lines and without
secrets or real personal data.
