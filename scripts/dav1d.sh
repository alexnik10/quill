# shellcheck shell=bash
# The repository's one pin of dav1d (BSD-2-Clause, VideoLAN's AV1 decoder) and
# the one way it is built: a static library with no tools, tests or docs.
# Sourced by scripts/build-ffmpeg.sh (AV1 playback: libavcodec's libdav1d
# decoder) and scripts/build-tgcalls.sh (AV1 in calls), both at the commit
# Telegram Desktop pins (Telegram/build/prepare/prepare.py).
DAV1D_TAG=1.5.5
DAV1D_COMMIT=6c7bee685677fd997a431302be4fea8ea4017606

# dav1d_build <source dir> <prefix> [msvc]: fetch the pinned commit into
# <source dir>, build it there and install it under <prefix> (lib/, include/,
# lib/pkgconfig/). With "msvc" it is built by cl with the static C runtime and
# also installed as lib/dav1d.lib (the call library); without, by the host's
# default compiler (gcc, clang, or MinGW-w64 gcc for the FFmpeg DLLs).
dav1d_build() {
  local src="$1" prefix="$2" flavor="${3:-}" tool
  for tool in git meson ninja; do
    command -v "$tool" >/dev/null || {
      echo "error: $tool is required to build dav1d (apt install meson ninja-build / pacman -S meson ninja)" >&2
      return 2
    }
  done
  if [[ ! -d "$src/.git" ]]; then
    git init -q "$src"
    git -C "$src" remote add origin https://code.videolan.org/videolan/dav1d.git
  fi
  if [[ "$(git -C "$src" rev-parse -q --verify HEAD 2>/dev/null)" != "$DAV1D_COMMIT" ]]; then
    git -C "$src" fetch -q --depth 1 origin "$DAV1D_COMMIT"
    git -C "$src" -c advice.detachedHead=false checkout -q -f FETCH_HEAD
  fi
  local have
  have="$(git -C "$src" rev-parse HEAD)"
  if [[ "$have" != "$DAV1D_COMMIT" ]]; then
    echo "error: $src is at $have, expected dav1d $DAV1D_TAG ($DAV1D_COMMIT)" >&2
    return 1
  fi
  rm -rf "$src/out"
  local options=(--buildtype=release --default-library=static --prefix="$prefix" --libdir=lib
    -Denable_tools=false -Denable_tests=false -Denable_examples=false -Denable_docs=false)
  if [[ "$flavor" == msvc ]]; then
    # cl ahead of MSYS2's gcc when Meson probes the compiler.
    CC=cl meson setup "$src/out" "$src" "${options[@]}" -Db_vscrt=mt
  else
    meson setup "$src/out" "$src" "${options[@]}" -Db_staticpic=true
  fi
  meson compile -C "$src/out" -j "${JOBS:-4}"
  meson install -C "$src/out"
  if [[ "$flavor" == msvc && ! -f "$prefix/lib/dav1d.lib" && -f "$prefix/lib/libdav1d.a" ]]; then
    cp "$prefix/lib/libdav1d.a" "$prefix/lib/dav1d.lib"
  fi
}
