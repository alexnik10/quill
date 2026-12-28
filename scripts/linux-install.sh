#!/usr/bin/env bash
# Install this Quill package for the current user (no root needed).
#   ./install.sh [prefix]     default prefix: ~/.local
# Copies the package to <prefix>/opt/quill, links <prefix>/bin/quill, and
# installs the desktop entry and icon. Remove with: ./install.sh --uninstall [prefix]
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODE=install
if [[ "${1:-}" == --uninstall ]]; then MODE=uninstall; shift; fi
PREFIX="${1:-$HOME/.local}"
DEST="$PREFIX/opt/quill"
APPS="$PREFIX/share/applications"
ICONS="$PREFIX/share/icons/hicolor"

if [[ "$MODE" == uninstall ]]; then
  rm -rf "$DEST"
  rm -f "$PREFIX/bin/quill" "$APPS/quill.desktop" "$APPS/org.shinycake.quill.desktop" "$ICONS"/*/apps/quill.png
  echo "Removed Quill from $PREFIX (account data under ~/.local/share is untouched)."
  exit 0
fi

mkdir -p "$PREFIX/opt" "$PREFIX/bin" "$APPS" "$ICONS"
rm -rf "$DEST.new"
cp -a "$HERE" "$DEST.new"
rm -rf "$DEST"
mv "$DEST.new" "$DEST"
ln -sf "$DEST/quill" "$PREFIX/bin/quill"
# The entry's own Exec takes links; its actions pass an option.
sed -e "s|^Exec=quill \(--[a-z-]*\)$|Exec=$DEST/quill \1|" -e "s|^Exec=quill %u$|Exec=$DEST/quill %u|" \
  "$HERE/share/applications/org.shinycake.quill.desktop" > "$APPS/org.shinycake.quill.desktop"
# Older installs (and a tg:// default chosen with them) used quill.desktop. The
# window app_id is org.shinycake.quill, so the new name is the real entry; keep
# the old name as a hidden alias only where it already existed.
if [ -f "$APPS/quill.desktop" ]; then
  { cat "$APPS/org.shinycake.quill.desktop"; echo "NoDisplay=true"; } > "$APPS/quill.desktop.new"
  mv "$APPS/quill.desktop.new" "$APPS/quill.desktop"
fi
for icon in "$HERE"/share/icons/hicolor/*/apps/quill.png; do
  size="$(basename "$(dirname "$(dirname "$icon")")")"
  mkdir -p "$ICONS/$size/apps"
  cp "$icon" "$ICONS/$size/apps/quill.png"
done
command -v update-desktop-database >/dev/null && update-desktop-database "$APPS" || true
# The tg:// scheme handler is NOT claimed here: Quill never becomes the default
# on its own. Users opt in from Settings (or pick it in their desktop settings);
# the .desktop file still advertises x-scheme-handler/tg so it stays selectable.
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" || true
echo "Installed Quill to $DEST (command: $PREFIX/bin/quill)."
