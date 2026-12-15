#!/usr/bin/env bash
# Replace schema/td_api.tl with the official file at the pinned TDLib commit.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PIN_COMMIT="$(sed -n 's/.*TDLIB_GIT_COMMIT: \&str = "\([0-9a-f]*\)".*/\1/p' "$ROOT/src/pins.rs")"
URL="https://raw.githubusercontent.com/tdlib/td/${PIN_COMMIT}/td/generate/scheme/td_api.tl"
DEST="$ROOT/schema/td_api.tl"
TMP="$(mktemp)"

echo "Fetching $URL"
curl -fsSL --retry 4 --retry-delay 2 -o "$TMP" "$URL"
BYTES="$(wc -c < "$TMP" | tr -d ' ')"
HASH="$(sha256sum "$TMP" | awk '{print $1}')"
echo "official size=$BYTES sha256=$HASH"
if ! grep -q 'vector<' "$TMP"; then
  echo "error: fetched schema is missing typed vector<T> parameters" >&2
  exit 1
fi
# The names of the schema being replaced, so the compatibility card can say
# what the new TDLib added (scripts/tdlib_compat.py).
# The committed pins name the schema on disk even after src/pins.rs is edited
# for the bump (docs/dependency-updates.md does that first).
OLD_PINS="$(git -C "$ROOT" show HEAD:src/pins.rs 2>/dev/null || cat "$ROOT/src/pins.rs")"
OLD_VERSION="$(printf '%s\n' "$OLD_PINS" | sed -n 's/.*TDLIB_CMAKE_VERSION: \&str = "\([^"]*\)".*/\1/p')"
OLD_PIN="$(printf '%s\n' "$OLD_PINS" | sed -n 's/.*TDLIB_GIT_COMMIT: \&str = "\([0-9a-f]*\)".*/\1/p')"
if [ -f "$DEST" ] && ! cmp -s "$TMP" "$DEST"; then
  python3 "$ROOT/scripts/tdlib_compat.py" snapshot-names --schema "$DEST" \
    --version "$OLD_VERSION" --commit "$OLD_PIN" > "$ROOT/schema/td_api.previous-names.txt"
  echo "Wrote schema/td_api.previous-names.txt ($OLD_VERSION)"
fi
mv "$TMP" "$DEST"
echo "Wrote $DEST"
LAYER="$(curl -fsSL --retry 4 --retry-delay 2 "https://raw.githubusercontent.com/tdlib/td/${PIN_COMMIT}/td/telegram/Version.h" | sed -n 's/.*MTPROTO_LAYER = \([0-9]*\);.*/\1/p')"
echo "upstream MTPROTO_LAYER=${LAYER:-unknown}"
echo "Update src/pins.rs TD_API_TL_SHA256 / TD_API_TL_BYTES / TDLIB_MTPROTO_LAYER if they do not match."
