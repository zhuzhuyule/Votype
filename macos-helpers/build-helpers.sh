#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HELPERS_DIR="$ROOT_DIR/macos-helpers"
OUT_DIR="$HELPERS_DIR/bin"
mkdir -p "$OUT_DIR"

ARCH="$(uname -m)"
TARGET="${ARCH}-apple-macosx14.0"

echo "[build-helpers] Compiling VotypeAppleSpeech ($TARGET)..."
xcrun swiftc -O -parse-as-library \
  -target "$TARGET" \
  -framework Foundation -framework AVFoundation -framework Speech \
  -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist -Xlinker "$HELPERS_DIR/VotypeAppleSpeech-Info.plist" \
  "$HELPERS_DIR/VotypeAppleSpeech.swift" \
  -o "$OUT_DIR/VotypeAppleSpeech"

echo "[build-helpers] Compiling VotypeVisionOcr ($TARGET)..."
xcrun swiftc -O -parse-as-library \
  -target "$TARGET" \
  -framework Foundation -framework CoreGraphics -framework CoreText -framework ImageIO -framework Vision \
  "$HELPERS_DIR/VotypeVisionOcr.swift" \
  -o "$OUT_DIR/VotypeVisionOcr"

echo "[build-helpers] Compiling VotypeContacts ($TARGET)..."
xcrun swiftc -O -parse-as-library \
  -target "$TARGET" \
  -framework Foundation -framework Contacts \
  -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist -Xlinker "$HELPERS_DIR/VotypeContacts-Info.plist" \
  "$HELPERS_DIR/VotypeContacts.swift" \
  -o "$OUT_DIR/VotypeContacts"

codesign --force --sign - "$OUT_DIR/VotypeAppleSpeech" >/dev/null 2>&1 || true
codesign --force --sign - "$OUT_DIR/VotypeVisionOcr" >/dev/null 2>&1 || true
codesign --force --sign - "$OUT_DIR/VotypeContacts" >/dev/null 2>&1 || true

echo "[build-helpers] Built successfully:"
ls -lh "$OUT_DIR/VotypeAppleSpeech" "$OUT_DIR/VotypeVisionOcr" "$OUT_DIR/VotypeContacts"
