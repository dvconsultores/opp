#!/usr/bin/env bash
#
# create-pr.sh — open (and optionally merge) a pull request on this repository
# with a standard merge commit (the equivalent of the green "Merge pull request"
# button, i.e. --no-ff).
#
#   ./create-pr.sh                            # develop → main (release PR)
#   ./create-pr.sh --no-merge                 # create the PR only
#   ./create-pr.sh --base develop --head NNN-feature \
#                  --title "..." --body "..." # any branch pair
#   ./create-pr.sh --yes                      # non-interactive (merge without asking)
#   ./create-pr.sh --help
#
# Defaults: repo dvconsultores/opp, base main, head develop.
# Uses the local `gh` login; no token is read from .env or written anywhere.
#
# Branch model: GitHub's default branch is `develop`, the integration branch;
# `main` is release-only and receives merges from `develop` only when asked —
# hence the confirmation before merging.

# This script uses bash features ([[ ]], arrays, BASH_SOURCE). When it is run as
# `sh ./create-pr.sh` (dash on Debian/Ubuntu), re-exec under bash so both work.
if [ -z "${BASH_VERSION:-}" ]; then
  command -v bash >/dev/null 2>&1 || { echo "❌ bash is required" >&2; exit 1; }
  exec bash "$0" "$@"
fi

set -euo pipefail

REPO="${OPP_REPO:-dvconsultores/opp}"
BASE="main"
HEAD="develop"
TITLE=""
BODY=""
MERGE=1
ASSUME_YES=0

usage() {
  cat <<'EOF'
Usage: create-pr.sh [options]

Opens a pull request and, unless --no-merge is given, merges it with a standard
merge commit.

  --repo OWNER/NAME   repository (default: dvconsultores/opp, or $OPP_REPO)
  --base BRANCH       target branch (default: main)
  --head BRANCH       source branch (default: develop)
  --title TEXT        PR title (default: "Merge <head> into <base>")
  --body TEXT         PR description
  --no-merge          only create the PR; do not merge
  --yes, -y           do not ask for confirmation before merging
  --help, -h          show this help

Examples:
  ./create-pr.sh                                   # release: develop → main
  ./create-pr.sh --base develop --head my-feature  # feature → develop
  ./create-pr.sh --no-merge --title "Add X"

The source branch must already exist on the remote (only `main` and `develop` are
pushed by default; push a feature branch first if you want a PR from it).
EOF
}

while [[ $# -gt 0 ]]; do
  case $1 in
    --repo)   REPO="${2:?--repo needs a value}"; shift 2 ;;
    --repo=*) REPO="${1#*=}"; shift ;;
    --base)   BASE="${2:?--base needs a value}"; shift 2 ;;
    --base=*) BASE="${1#*=}"; shift ;;
    --head)   HEAD="${2:?--head needs a value}"; shift 2 ;;
    --head=*) HEAD="${1#*=}"; shift ;;
    --title)  TITLE="${2:?--title needs a value}"; shift 2 ;;
    --title=*) TITLE="${1#*=}"; shift ;;
    --body)   BODY="${2:?--body needs a value}"; shift 2 ;;
    --body=*) BODY="${1#*=}"; shift ;;
    --no-merge) MERGE=0; shift ;;
    --yes|-y) ASSUME_YES=1; shift ;;
    --help|-h) usage; exit 0 ;;
    *) usage >&2; echo "❌ unknown option: $1" >&2; exit 1 ;;
  esac
done

[[ "$HEAD" != "$BASE" ]] || { echo "❌ head and base are the same branch ($BASE)" >&2; exit 1; }

# ── gh availability and session ──────────────────────────────────────────────
# The GitHub CLI is often installed in ~/.local/bin, which non-interactive
# shells may not have on PATH.
if ! command -v gh >/dev/null 2>&1 && [[ -x "$HOME/.local/bin/gh" ]]; then
  export PATH="$HOME/.local/bin:$PATH"
fi
command -v gh >/dev/null 2>&1 || {
  echo "❌ gh (GitHub CLI) is not installed." >&2
  echo "   Install once: https://cli.github.com/" >&2
  exit 1
}
if ! gh auth status >/dev/null 2>&1; then
  echo "❌ not logged in to GitHub. Run: gh auth login" >&2
  exit 1
fi

# ── the source branch must exist on the remote ──────────────────────────────
if ! gh api "repos/$REPO/branches/$HEAD" >/dev/null 2>&1; then
  echo "❌ branch '$HEAD' does not exist on $REPO." >&2
  echo "   Only main and develop are pushed by default; push the branch first if you" >&2
  echo "   want a pull request from it." >&2
  exit 1
fi

echo "╔════════════════════════════════════════════════════════════╗"
printf '║  %-57s ║\n' "📌 repo:    $REPO"
printf '║  %-57s ║\n' "📌 base:    $BASE"
printf '║  %-57s ║\n' "📌 compare: $HEAD"
printf '║  %-57s ║\n' "🔀 merge:   standard merge commit"
echo "╚════════════════════════════════════════════════════════════╝"
echo

# ── reuse an open PR if one already exists ──────────────────────────────────
PR_NUMBER="$(gh pr list --repo "$REPO" --base "$BASE" --head "$HEAD" --state open \
  --json number --jq '.[0].number // empty' 2>/dev/null || true)"

if [[ -n "$PR_NUMBER" ]]; then
  PR_URL="$(gh pr view "$PR_NUMBER" --repo "$REPO" --json url --jq '.url')"
  echo "ℹ️  reusing existing open PR #$PR_NUMBER: $PR_URL"
else
  if [[ -z "$TITLE" ]]; then
    if [[ -t 0 ]]; then read -r -p "📝 PR title [$HEAD → $BASE]: " TITLE; fi
    TITLE="${TITLE:-Merge $HEAD into $BASE}"
  fi
  if [[ -z "$BODY" ]]; then
    if [[ -t 0 ]]; then read -r -p "📝 PR body: " BODY; fi
    BODY="${BODY:-Merging $HEAD into $BASE}"
  fi

  echo "🚀 creating pull request…"
  PR_URL="$(gh pr create --repo "$REPO" --base "$BASE" --head "$HEAD" \
    --title "$TITLE" --body "$BODY")" || {
    echo "❌ PR creation failed (is there anything to merge between $HEAD and $BASE?)" >&2
    exit 1
  }
  PR_NUMBER="$(printf '%s' "$PR_URL" | grep -oE '[0-9]+$')"
  echo "✅ PR #$PR_NUMBER created: $PR_URL"
fi
echo

if [[ "$MERGE" -eq 0 ]]; then
  echo "ℹ️  --no-merge: leaving the PR open."
  echo "   Merge later with: gh pr merge $PR_NUMBER --repo $REPO --merge"
  exit 0
fi

# ── confirm, then merge with a standard merge commit ────────────────────────
if [[ "$ASSUME_YES" -eq 0 ]]; then
  if [[ -t 0 ]]; then
    read -r -p "🔀 Merge PR #$PR_NUMBER into $BASE now? [y/N] " answer || answer=""
  else
    answer=""
  fi
  case "$answer" in
    y|Y|yes|YES) ;;
    *)
      echo "ℹ️  not merged; PR #$PR_NUMBER is open."
      echo "   Merge it with: gh pr merge $PR_NUMBER --repo $REPO --merge"
      echo "   (or re-run with --yes to merge non-interactively)"
      exit 0
      ;;
  esac
fi

gh pr merge "$PR_NUMBER" --repo "$REPO" --merge \
  || { echo "❌ merge failed" >&2; exit 1; }

echo
echo "✅ PR #$PR_NUMBER merged (standard merge commit) into $BASE."
echo "   Pull locally with: git checkout $BASE && git pull --ff-only origin $BASE"
