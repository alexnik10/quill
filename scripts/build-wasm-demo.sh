#!/usr/bin/env bash
# Build the interactive Quill WASM website demo into site/wasm-demo/.
# Used locally for browser verification and by .github/workflows/pages.yml.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT_DIR="${1:-$ROOT/site/wasm-demo}"
JOBS="${CARGO_BUILD_JOBS:-2}"

mkdir -p "$OUT_DIR"

echo "==> Building quill-wasm-demo (wasm32-unknown-unknown, release)..."
RUSTFLAGS="${RUSTFLAGS:-} --cfg getrandom_backend=\"wasm_js\"" \
  cargo build -p quill-wasm-demo --release --target wasm32-unknown-unknown -j "$JOBS"

TARGET_DIR=$(cargo metadata --format-version=1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
WASM_IN="$TARGET_DIR/wasm32-unknown-unknown/release/quill_wasm_demo.wasm"

echo "==> Running wasm-bindgen..."
wasm-bindgen --target web --no-typescript --out-dir "$OUT_DIR" "$WASM_IN"

WASM_OUT="$OUT_DIR/quill_wasm_demo_bg.wasm"
if command -v wasm-opt >/dev/null 2>&1; then
  echo "==> Optimizing with wasm-opt -Oz..."
  wasm-opt -Oz \
    --enable-bulk-memory \
    --enable-mutable-globals \
    --enable-nontrapping-float-to-int \
    --enable-sign-ext \
    --enable-reference-types \
    --enable-multivalue \
    -o "$WASM_OUT.opt" "$WASM_OUT"
  mv "$WASM_OUT.opt" "$WASM_OUT"
fi

# Fetch crisp OFL-1.1 Inter TTF fonts for GPUI's WebTextSystem (cached in OUT_DIR).
fetch_font() {
  local name="$1"
  local url="$2"
  local dest="$OUT_DIR/$name"
  if [ ! -s "$dest" ]; then
    echo "==> Fetching $name..."
    curl -fsSL --retry 3 -o "$dest" "$url"
  fi
}

fetch_font "Inter-Regular.ttf" \
  "https://raw.githubusercontent.com/google/fonts/main/ofl/inter/Inter%5Bopsz%2Cwght%5D.ttf"
fetch_font "NotoSans.ttf" \
  "https://raw.githubusercontent.com/google/fonts/main/ofl/notosans/NotoSans%5Bwdth%2Cwght%5D.ttf"

RAW_BYTES=$(wc -c < "$WASM_OUT" | tr -d ' ')
GZ_BYTES=$(gzip -9 -c "$WASM_OUT" | wc -c | tr -d ' ')
echo "==> Bundle ready in $OUT_DIR"
printf "    quill_wasm_demo_bg.wasm: %.2f MB raw, %.2f MB gzipped\n" \
  "$(python3 -c "print($RAW_BYTES / 1048576)")" \
  "$(python3 -c "print($GZ_BYTES / 1048576)")"
