#!/usr/bin/env bash
# Checks what a release run downloaded from an "ahead" run before it uploads it
# again as its own (release.yml; the Windows packages are checked by
# release-reuse-check.ps1).
#
#   release-reuse-check.sh files <dir> <pattern>...
#       <dir> holds one file for each pattern, and no other file.
#   release-reuse-check.sh has <dir> <file>...
#       <dir> holds at least these files.
#   release-reuse-check.sh linux <dir> <arch>
#       The quill-linux-<arch>-bundle artifact, as far as package-linux.yml
#       checks what it built. Needs WANT_VERSION and WANT_CREDENTIALS
#       (embedded | none). The login values themselves are never printed.
set -euo pipefail

die() { echo "::error::reused artifact: $*" >&2; exit 1; }

# exact <dir> <pattern>...
exact() {
  local dir="$1" pattern file
  shift
  local -a found
  for pattern in "$@"; do
    found=()
    while IFS= read -r file; do found+=("$file"); done < <(cd "$dir" && find . -type f -path "./$pattern")
    [ "${#found[@]}" -eq 1 ] || die "$dir: want one file matching $pattern, found ${#found[@]}"
  done
  local total
  total="$(cd "$dir" && find . -type f | wc -l | tr -d ' ')"
  [ "$total" -eq "$#" ] || die "$dir: want $# files, found $total: $(cd "$dir" && find . -type f | tr '\n' ' ')"
}

check_linux() {
  local dir arch="$2" name tarball extract quill got
  dir="$(cd "$1" && pwd)"
  : "${WANT_VERSION:?}" "${WANT_CREDENTIALS:?}"
  name="quill-linux-$arch"
  tarball="linux/$name-bundle.tar.gz"
  exact "$dir" "$tarball" "$tarball.sha256" "update/$name"
  (cd "$dir/linux" && sha256sum -c "$name-bundle.tar.gz.sha256") || die "$tarball does not match its checksum"
  extract="$(mktemp -d)"
  tar -C "$extract" -xzf "$dir/$tarball"
  quill="$extract/$name/quill"
  got="$(env -u LD_LIBRARY_PATH -u QUILL_TDJSON_PATH "$quill" --version)"
  [ "$got" = "Quill $WANT_VERSION" ] || die "$tarball is '$got', want 'Quill $WANT_VERSION'"
  [ "$("$quill" --build-info)" = ui ] || die "$tarball is not a UI build"
  got="$("$quill" --embedded-credentials)"
  echo "embedded credentials: $got"
  [ "$got" = "$WANT_CREDENTIALS" ] || die "$tarball: embedded credentials $got, want $WANT_CREDENTIALS"
  # The updater downloads this one; it is the packaged binary under its asset name.
  cmp -s "$quill" "$dir/update/$name" || die "update/$name is not the packaged quill"
  chmod +x "$dir/update/$name"
  [ "$("$dir/update/$name" --release-asset-name)" = "$name" ] || die "update/$name has the wrong asset name"
  rm -rf "$extract"
}

case "${1:-}" in
  files) shift; exact "$@" ;;
  has)
    dir="$2"
    shift 2
    for file in "$@"; do [ -f "$dir/$file" ] || die "$dir/$file is missing"; done
    ;;
  linux) check_linux "$2" "$3" ;;
  *) echo "usage: release-reuse-check.sh files|has|linux ..." >&2; exit 2 ;;
esac
echo "release-reuse-check: ok ($*)"
