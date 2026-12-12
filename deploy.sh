#!/usr/bin/env bash
#
# deploy.sh — build & publish the OPP image to Docker Hub from THIS machine.
#
#   ./deploy.sh                  # build + push :latest and the Cargo.toml version tag
#   ./deploy.sh --tag 0.2.0      # publish other tags instead (repeatable)
#   ./deploy.sh --help
#
# Everything runs against the local Docker engine. Docker Hub login uses
# DOCKER_USERNAME / DOCKER_PASSWORD from .env (password via --password-stdin —
# it never appears on a command line or in the output).
#
# Variables read from .env (see .env.example):
#   DOCKER_USERNAME   Docker Hub account
#   DOCKER_PASSWORD   Docker Hub password/access token (omit to reuse a `docker login`)
#   OPP_IMAGE         image name to build/push   (default: <DOCKER_USERNAME>/opp)
#   SOURCE_URL        optional org.opencontainers.image.source label

# This script uses bash features ([[ ]], arrays, BASH_SOURCE). When it is run as
# `sh ./deploy.sh` (dash on Debian/Ubuntu), re-exec under bash so both work.
if [ -z "${BASH_VERSION:-}" ]; then
  command -v bash >/dev/null 2>&1 || { echo "❌ bash is required" >&2; exit 1; }
  exec bash "$0" "$@"
fi

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ENV_FILE="$SCRIPT_DIR/.env"
CARGO_FILE="$SCRIPT_DIR/Cargo.toml"

usage() {
  cat <<'EOF'
Usage: deploy.sh [options]

Builds the OPP image from this repository and pushes it to Docker Hub.

  --tag TAG        publish this tag instead of the default set ("latest" + the
                   version from Cargo.toml); repeat for several tags, e.g.
                   --tag latest --tag 0.1.0
  --help, -h       show this help

Image: ${OPP_IMAGE:-<DOCKER_USERNAME>/opp}, built from ./Dockerfile
(distroless, nonroot, read-only friendly, no HEALTHCHECK).

Variables come from .env:
  DOCKER_USERNAME   Docker Hub account
  DOCKER_PASSWORD   password or access token (omit to reuse an existing session)
  OPP_IMAGE         override the image name
  SOURCE_URL        optional OCI source label

Exit codes: 0 ok, 1 missing prerequisite, 2 Docker Hub login failed, 3 build failed.
EOF
}

env_val() {  # value of KEY in .env, without comments or quotes; never prints secrets
  local line
  line="$(grep -E "^$1=" "$ENV_FILE" 2>/dev/null | head -1 || true)"
  [[ -z "$line" ]] && { echo ""; return; }
  echo "$line" | cut -d= -f2- | sed -e 's/[[:space:]]*#.*$//' -e 's/^[[:space:]]*//' \
      -e 's/[[:space:]]*$//' -e 's/^"//' -e 's/"$//'
}

TAGS=()
while [[ $# -gt 0 ]]; do
  case $1 in
    --tag)
      [[ -n ${2-} ]] || { echo "❌ --tag needs a value" >&2; exit 1; }
      TAGS+=("$2"); shift 2 ;;
    --tag=*) TAGS+=("${1#*=}"); shift ;;
    --help|-h) usage; exit 0 ;;
    *) usage >&2; echo "❌ unknown option: $1" >&2; exit 1 ;;
  esac
done

# The version lives in Cargo.toml (single source of truth; no VERSION file).
VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$CARGO_FILE" | head -1)"
[[ -n "$VERSION" ]] || { echo "❌ cannot read the version from Cargo.toml" >&2; exit 1; }
if [[ ${#TAGS[@]} -eq 0 ]]; then TAGS=("latest" "$VERSION"); fi

HUB_USER=""
HUB_PASS=""
SOURCE_URL=""
IMAGE_NAME=""
if [[ -f "$ENV_FILE" ]]; then
  HUB_USER="$(env_val DOCKER_USERNAME)"
  HUB_PASS="$(env_val DOCKER_PASSWORD)"
  SOURCE_URL="$(env_val SOURCE_URL)"
  IMAGE_NAME="$(env_val OPP_IMAGE)"
else
  echo "⚠️  no .env found — using an existing Docker Hub session and the default image name." >&2
fi

# ── Docker availability ──────────────────────────────────────────────────────
if ! command -v docker >/dev/null 2>&1; then
  echo "❌ docker is not installed." >&2
  echo "   Install once: https://docs.docker.com/engine/install/" >&2
  exit 1
fi
if ! docker info >/dev/null 2>&1; then
  echo "❌ cannot reach the local Docker daemon." >&2
  echo "   Fix access with:" >&2
  echo "     sudo systemctl start docker      # start the daemon" >&2
  echo "     sudo usermod -aG docker \$USER    # grant your user access" >&2
  echo "     newgrp docker                     # apply the group in this shell" >&2
  echo "   Then re-run $0." >&2
  exit 1
fi

# ── Image name (default <DOCKER_USERNAME>/opp) ──────────────────────────────
if [[ -z "$IMAGE_NAME" ]]; then
  if [[ -z "$HUB_USER" ]]; then
    echo "❌ set DOCKER_USERNAME in .env (or OPP_IMAGE to the full image name)" >&2
    exit 1
  fi
  IMAGE_NAME="$HUB_USER/opp"
fi

# ── Commit (the local build uses the working tree) ──────────────────────────
COMMIT="$(git -C "$SCRIPT_DIR" rev-parse --short HEAD 2>/dev/null || echo "unknown")"
if [[ -n "$(git -C "$SCRIPT_DIR" status --porcelain 2>/dev/null || true)" ]]; then
  echo "⚠️  uncommitted changes exist and WILL be included (the local build uses the working tree)." >&2
fi

# ── Docker Hub login ─────────────────────────────────────────────────────────
if [[ -n "$HUB_PASS" ]]; then
  printf '%s' "$HUB_PASS" | docker login -u "$HUB_USER" --password-stdin >/dev/null 2>&1 \
    || { echo "❌ docker hub login failed for $HUB_USER (check DOCKER_USERNAME/DOCKER_PASSWORD in .env)" >&2; exit 2; }
  echo "🔐 docker hub login ok ($HUB_USER)"
else
  DOCKER_CFG="${DOCKER_CONFIG:-$HOME/.docker}/config.json"
  if ! grep -q '"auths"' "$DOCKER_CFG" 2>/dev/null; then
    echo "❌ not logged in to Docker Hub. Add DOCKER_USERNAME/DOCKER_PASSWORD to .env, or run  docker login ." >&2
    exit 2
  fi
  echo "🔐 using the existing docker hub session ($HUB_USER)"
fi

# ── Build & push ────────────────────────────────────────────────────────────
build_args=(
  --label "org.opencontainers.image.revision=$COMMIT"
  --label "org.opencontainers.image.version=$VERSION"
)
[[ -n "$SOURCE_URL" ]] && build_args+=(--label "org.opencontainers.image.source=$SOURCE_URL")

echo "🐳 building $IMAGE_NAME (version $VERSION, commit $COMMIT)"
docker build "${build_args[@]}" -t "$IMAGE_NAME:$VERSION" \
  -f "$SCRIPT_DIR/Dockerfile" "$SCRIPT_DIR" \
  || { echo "❌ build failed — nothing pushed" >&2; exit 3; }

echo "📤 pushing"
pushed=()
for tag in "${TAGS[@]}"; do
  docker tag "$IMAGE_NAME:$VERSION" "$IMAGE_NAME:$tag"
  docker push "$IMAGE_NAME:$tag" >/dev/null
  pushed+=("$tag")
done

echo
echo "✅ pushed (version $VERSION, commit $COMMIT)"
for tag in "${pushed[@]}"; do
  echo "   $IMAGE_NAME:$tag"
done
echo
echo "Run it on a private network only (loopback-published; no auth of its own):"
echo "   docker run -d --name opp --read-only --cap-drop=ALL --security-opt=no-new-privileges \\"
echo "     -p 127.0.0.1:8080:8080 \\"
echo "     -e OPP_UPSTREAM_BASE_URL=https://api.deepseek.com \\"
echo "     -e OPP_UPSTREAM_TIMEOUT_SECS=120 \\"
echo "     $IMAGE_NAME:${pushed[0]}"
echo
echo "No HEALTHCHECK is baked in (distroless has no shell or curl): probe GET /healthz from"
echo "your orchestrator. The container writes nothing, so --read-only works."
