# Contributing

The [constitution](.specify/memory/constitution.md) comes first: it is the project's
governance and every spec, plan and change is checked against it.

## Workflow

This repository uses Spec Kit:

1. `speckit-specify` — a feature specification in `specs/NNN-name/spec.md`.
2. `speckit-clarify` — at most three [NEEDS CLARIFICATION] items, answered before
   planning.
3. `speckit-plan` — plan, research, data model, contracts, quickstart.
4. `speckit-tasks` — a test-first, dependency-ordered task list.
5. `speckit-implement` — implementation with the checks below.

## Tests are required

Every change is tested; tests are written first where practical and the failing evidence
is kept in the task log. Anything touching masking, forwarding or restore also needs leak
tests: a mock upstream asserts that no declared value appears in the outbound bytes, and
the log capture asserts that no declared value or Authorization token appears in OPP's
logs.

## Dependencies

No new runtime dependency without a written justification in the spec that introduces it
(constitution XI). The pinned dependency set lives in the plan's D24 for spec 002 and its
successors.

## Commits

Commit messages use `type: description` (`feat:`, `fix:`, `docs:`, `test:`, `chore:`,
`refactor:`, `perf:`), optionally with a scope such as `feat(003): …`. Keep the subject in
the imperative; explain the why in the body when needed.

## Branch model

GitHub's default branch is `develop`, the integration branch. Feature branches
(`NNN-feature-name`) are local, merged into `develop` with `--no-ff`. `main` receives
releases from `develop`; only `main` and `develop` are pushed to GitHub. Do not push
feature branches.

Release pull requests are opened (and optionally merged) with `./create-pr.sh`
(`develop` → `main`, standard merge commit). Use `--no-merge` to only open the PR.
