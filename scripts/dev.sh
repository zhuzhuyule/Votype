#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ENTITLEMENTS="$ROOT_DIR/apps/desktop/src-tauri/Entitlements.plist"
BUNDLE_IDENTIFIER="com.votype.app"

resolve_codesign_identity() {
  if [[ -n "${VOTYPE_CODESIGN_IDENTITY:-}" ]]; then
    printf '%s\n' "$VOTYPE_CODESIGN_IDENTITY"
    return 0
  fi

  if [[ "$(uname -s)" != "Darwin" ]] || ! command -v security >/dev/null 2>&1; then
    printf '%s\n' "-"
    return 0
  fi

  local identities candidate
  identities="$(security find-identity -v -p codesigning 2>/dev/null \
    | grep -E '^[[:space:]]*[0-9]+\) [0-9A-F]{40} "[^"]+"' \
    | grep -v "CSSMERR_" || true)"

  # Prefer Apple Development for fast offline local dev rebuilds, then Developer ID Application,
  # then any local self-signed codesigning cert (preferring Votype-named certs first).
  for pattern in '"Apple Development:' '"Developer ID Application:'; do
    candidate="$(printf '%s\n' "$identities" \
      | grep -E "$pattern" \
      | head -n 1 \
      | sed -E 's/.*"([^"]+)".*/\1/' || true)"
    if [[ -n "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done

  candidate="$(printf '%s\n' "$identities" \
    | grep -i "Votype" \
    | head -n 1 \
    | sed -E 's/.*"([^"]+)".*/\1/' || true)"
  if [[ -n "$candidate" ]]; then
    printf '%s\n' "$candidate"
    return 0
  fi

  candidate="$(printf '%s\n' "$identities" \
    | head -n 1 \
    | sed -E 's/.*"([^"]+)".*/\1/' || true)"
  if [[ -n "$candidate" ]]; then
    printf '%s\n' "$candidate"
    return 0
  fi

  printf '%s\n' "-"
}

sign_binary() {
  local bin="$1"
  local identity="$2"
  local with_entitlements="${3:-0}"

  if [[ ! -f "$bin" ]]; then
    return 0
  fi

  local args=(--force)
  if [[ "$with_entitlements" == "1" ]]; then
    args+=(--identifier "$BUNDLE_IDENTIFIER")
    if [[ -f "$ENTITLEMENTS" ]]; then
      args+=(--entitlements "$ENTITLEMENTS")
    fi
  fi

  if [[ "$identity" != "-" ]]; then
    codesign "${args[@]}" --sign "$identity" "$bin"
  else
    codesign "${args[@]}" --sign - "$bin" >/dev/null 2>&1 || true
  fi
}

# Cargo target runner mode: signs freshly compiled dev binaries before exec so macOS TCC
# preserves Accessibility, Microphone, and Screen Recording permissions across rebuilds.
if [[ "${1:-}" == "--codesign-exec" ]]; then
  shift
  BIN="$1"
  shift
  SIGN_ID="$(resolve_codesign_identity)"
  sign_binary "$BIN" "$SIGN_ID" 1
  exec "$BIN" "$@"
fi

if [[ "${1:-}" == "--print-signing-identity" ]]; then
  resolve_codesign_identity
  exit 0
fi

cd "$ROOT_DIR"

SIGN_IDENTITY="$(resolve_codesign_identity)"
export VOTYPE_CODESIGN_IDENTITY="$SIGN_IDENTITY"
if [[ "$SIGN_IDENTITY" != "-" ]]; then
  export APPLE_SIGNING_IDENTITY="$SIGN_IDENTITY"
  echo "[dev] Using stable local codesigning certificate (preserves macOS TCC permissions across rebuilds)."
else
  echo "[dev] No local codesigning certificate found; falling back to ad-hoc signature (-)."
fi

# Build Swift helpers & release sidecars once if missing so dev mode has full Metal speed.
if [[ ! -x macos-helpers/bin/VotypeAppleSpeech || ! -x macos-helpers/bin/VotypeVisionOcr || ! -x macos-helpers/bin/VotypeContacts ]]; then
  echo "[dev] Building macOS Swift helpers..."
  bash macos-helpers/build-helpers.sh
fi
if [[ ! -x target/release/votype-asr || ! -x target/release/votype-llm ]]; then
  echo "[dev] Building release sidecars (votype-asr & votype-llm)..."
  cargo build --release -p llm-worker -p asr-worker
fi

if [[ "$(uname -s)" == "Darwin" ]]; then
  for helper in \
    macos-helpers/bin/VotypeAppleSpeech \
    macos-helpers/bin/VotypeVisionOcr \
    macos-helpers/bin/VotypeContacts \
    target/release/votype-asr \
    target/release/votype-llm; do
    sign_binary "$helper" "$SIGN_IDENTITY" 0
  done

  export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="$ROOT_DIR/scripts/dev.sh --codesign-exec"
  export CARGO_TARGET_X86_64_APPLE_DARWIN_RUNNER="$ROOT_DIR/scripts/dev.sh --codesign-exec"
fi

echo "[dev] Starting Votype in Tauri dev mode (HMR on http://localhost:1420)..."
cd apps/desktop
exec bun run tauri dev "$@"
