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
  cargo build -p quill-wasm-demo --release --locked --target wasm32-unknown-unknown -j "$JOBS"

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

# Fetch pinned OFL-1.1 Inter & Noto Sans TTF fonts for GPUI's WebTextSystem (cached in OUT_DIR).
verify_sha256() {
  local file="$1"
  local expected="$2"
  local actual
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$file" | awk '{print $1}')
  else
    actual=$(shasum -a 256 "$file" | awk '{print $1}')
  fi
  [ "$actual" = "$expected" ]
}

fetch_font() {
  local name="$1"
  local url="$2"
  local sha256="$3"
  local dest="$OUT_DIR/$name"
  if [ -s "$dest" ] && verify_sha256 "$dest" "$sha256"; then
    return 0
  fi
  echo "==> Fetching $name..."
  curl -fsSL --retry 3 -o "$dest.tmp" "$url"
  if ! verify_sha256 "$dest.tmp" "$sha256"; then
    rm -f "$dest.tmp"
    echo "error: SHA-256 mismatch for $name ($url)" >&2
    exit 1
  fi
  mv "$dest.tmp" "$dest"
}

GOOGLE_FONTS_COMMIT="99c71a05dd6b9e1224bd42d3ecef52ad91f72f65"
fetch_font "Inter-Regular.ttf" \
  "https://raw.githubusercontent.com/google/fonts/${GOOGLE_FONTS_COMMIT}/ofl/inter/Inter%5Bopsz%2Cwght%5D.ttf" \
  "29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031"
fetch_font "NotoSans.ttf" \
  "https://raw.githubusercontent.com/google/fonts/${GOOGLE_FONTS_COMMIT}/ofl/notosans/NotoSans%5Bwdth%2Cwght%5D.ttf" \
  "bfb7bb691513f12e734dc346c03a03f784912432d7e3fa8e56efcf906fe86b3d"

RAW_BYTES=$(wc -c < "$WASM_OUT" | tr -d ' ')
GZ_BYTES=$(gzip -9 -c "$WASM_OUT" | wc -c | tr -d ' ')
echo "==> Bundle ready in $OUT_DIR"
printf "    quill_wasm_demo_bg.wasm: %.2f MB raw, %.2f MB gzipped\n" \
  "$(python3 -c "print($RAW_BYTES / 1048576)")" \
  "$(python3 -c "print($GZ_BYTES / 1048576)")"
