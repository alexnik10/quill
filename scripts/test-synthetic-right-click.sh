#!/usr/bin/env bash
# Unit tests for the macOS Ctrl+LeftClick pairing state machine
# (third_party/gpui-platform-macos/src/synthetic_right_click.rs). Std-only so it
# runs on any host with rustc.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$ROOT/third_party/gpui-platform-macos/src/synthetic_right_click.rs"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
rustc --edition 2024 --test --crate-name synthetic_right_click -o "$OUT/synthetic_right_click" "$SRC"
"$OUT/synthetic_right_click"
