---
name: votype-release
description: >-
  Project-specific release checklist for Votype (version sync points, upstream
  Handy version rule, updater key path, and local install target). Pair with
  the global `tauri-macos-signing-release` skill for signing, notarization, and
  CI procedures.
---

# Votype Release Checklist

Pair this checklist with the global `tauri-macos-signing-release` skill for full Apple Developer ID verification, notarization, and multi-platform CI details.

## Votype-Specific Invariants

1. **4-way version sync** (must stay strictly greater than upstream Handy release):
   - `package.json`
   - `src-tauri/tauri.conf.json`
   - `src-tauri/Cargo.toml`
   - `src-tauri/Cargo.lock` (`name = "votype"` entry)
2. **Pre-commit & build checks**:
   - Confirm `src-tauri/crates/*/target/` stays ignored and exclude untracked local tool archives before staging.
   - Run `bun run build && (cd src-tauri && cargo check)` before committing and merging into `main`.
3. **Updater key & local install target**:
   - Local passwordless updater key: `~/.tauri/votype-v2.key` (always pass `TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""`).
   - Local install target: `/Applications/Votype.app` (binary: `votype`).
4. **Cloud release trigger**:
   - Workflow: `.github/workflows/release.yml` (`gh workflow run release.yml --ref main`), with `sign-binaries: true` on macOS targets only and `TAURI_SIGNING_PRIVATE_KEY` passed on all release targets.
