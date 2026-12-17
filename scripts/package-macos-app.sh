#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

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

  # Prefer Developer ID Application, then Apple Development, then any local self-signed
  # codesigning certificate (preferring Votype-named certs first), falling back to ad-hoc (-).
  for pattern in '"Developer ID Application:' '"Apple Development:'; do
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

if [[ "${1:-}" == "--print-signing-identity" ]]; then
  resolve_codesign_identity
  exit 0
fi

cd "$ROOT_DIR"

echo "[package] 1/4 Building macOS Swift helpers..."
bash macos-helpers/build-helpers.sh

echo "[package] 2/4 Building isolated Rust sidecars (votype-llm & votype-asr)..."
cargo build --release -p llm-worker -p asr-worker

echo "[package] 3/4 Building Tauri 2 macOS .app bundle..."
rm -rf "target/release/bundle/macos/Votype.app"
(cd apps/desktop && bun run tauri build --bundles app)

APP_BUNDLE="target/release/bundle/macos/Votype.app"
HELPERS_DIR="$APP_BUNDLE/Contents/Helpers"
ENTITLEMENTS="apps/desktop/src-tauri/Entitlements.plist"
mkdir -p "$HELPERS_DIR"

echo "[package] 4/4 Staging sidecars and Swift helpers into $HELPERS_DIR..."
cp -f target/release/votype-llm "$HELPERS_DIR/votype-llm"
cp -f target/release/votype-asr "$HELPERS_DIR/votype-asr"
cp -f macos-helpers/bin/VotypeAppleSpeech "$HELPERS_DIR/VotypeAppleSpeech"
cp -f macos-helpers/bin/VotypeVisionOcr "$HELPERS_DIR/VotypeVisionOcr"
cp -f macos-helpers/bin/VotypeContacts "$HELPERS_DIR/VotypeContacts"
chmod +x "$HELPERS_DIR"/*

# Prefer a stable local signing identity (VOTYPE_CODESIGN_IDENTITY override, Developer ID
# Application, Apple Development, or self-signed cert) so macOS TCC preserves Microphone,
# Accessibility, and Screen Recording permissions across rebuilds.
SIGN_IDENTITY="$(resolve_codesign_identity)"

if [[ "$SIGN_IDENTITY" != "-" ]]; then
  echo "[package] Signing helpers & app bundle with stable certificate..."
  for bin in "$HELPERS_DIR"/*; do
    codesign --force --sign "$SIGN_IDENTITY" "$bin"
  done
  codesign --force --entitlements "$ENTITLEMENTS" --sign "$SIGN_IDENTITY" "$APP_BUNDLE"
else
  echo "[package] Using ad-hoc signature (-); macOS TCC may re-prompt after rebuilds."
  codesign --force --deep --entitlements "$ENTITLEMENTS" --sign - "$APP_BUNDLE" >/dev/null 2>&1 || true
fi

echo "[package] Packaged successfully:"
ls -lh "$APP_BUNDLE/Contents/MacOS/votype-desktop" "$HELPERS_DIR"/*
du -sh "$APP_BUNDLE"
