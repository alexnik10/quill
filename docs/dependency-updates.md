# Dependency updates

Project rule: Quill stays current on TDLib, GPUI Kit and every other dependency.
Updates are found by a weekly watch, filed as issues, and integrated in small PRs.

## Cadence

- `.github/workflows/deps-watch.yml` runs every Monday 08:00 UTC (and on demand:
  Actions, deps-watch, Run workflow, mode `dry-run` prints without filing).
- It runs `scripts/deps-watch.py`, which files **one issue per dependency**, label
  `deps-watch` (TDLib also keeps `tdlib-update`). A later run edits the same issue
  (a newer version changes its title) and closes it once the update has landed. A
  source that fails to fetch is skipped for that week and its issue is left alone.
- **Check the watch issues at the start of every work session**
  (`gh issue list --label deps-watch`). Pick them up before new feature work, or say
  why one is deferred in the issue.
- Run it locally, read-only: `python3 scripts/deps-watch.py --dry-run [--only KEY]`.
  Offline tests: `python3 -m unittest discover -s scripts -p 'test_deps_watch.py'`.

| Issue (marker key) | Watches | Compared with |
| --- | --- | --- |
| `tdlib` | tdlib/td master (`scripts/tdlib-watch.py`) | `src/pins.rs` |
| `gpui-kit` | gpui-kit on crates.io, and the vendored `gpui-base` / `gpui-component` / `gpui` / `gpui_platform_*` / `gpui_renderer_*` | `=` pin in `Cargo.toml`, `third_party/*/Cargo.toml` |
| `crates` | `cargo update --dry-run`, newer majors via the crates.io API | `Cargo.lock`, the resolved direct deps of every workspace member |
| `native:ffmpeg` | FFmpeg release tags | `TAG` in `scripts/build-ffmpeg.sh` |
| `native:thorvg` | thorvg/thorvg releases | `tag` in `third_party/thorvg/VERSION` |
| `native:rust` | rust-lang/rust releases | `rust-toolchain.toml` |
| `actions` | latest release of every action in `.github/workflows` | `uses:` refs |

Why a custom check and no Dependabot: one inbox and one format for everything, no PR
noise, and no bot that could bump the pinned or vendored GPUI family on its own.
Do not enable auto-merge, Dependabot or Renovate PRs for `gpui-*`, `gpui_*`, `third_party/` or
the `=` pinned crates. Updates there are deliberate and visually verified.

## TDLib

1. In a work tree, check out the new commit under `native/td` (read-only toward
   tdlib/td, never push there).
2. `src/pins.rs`: `TDLIB_GIT_COMMIT`, `TDLIB_CMAKE_VERSION`, `TD_API_TL_SHA256`,
   `TD_API_TL_BYTES`, `TD_API_TL_UPSTREAM_URL`.
3. `bash scripts/vendor-td-schema.sh` re-vendors `schema/td_api.tl`; copy the printed
   size and hash into `src/pins.rs`. The `vendored_schema_equals_official_commit` test
   checks them.
4. Regenerate `native/patches/tdlib-quill-takeout-contacts.patch` against the new
   commit and rebuild with `bash scripts/build-tdlib.sh` (and
   `scripts/build-tdlib-windows.ps1`); both read the pin from `src/pins.rs`.
5. Fix every removed or changed constructor the issue lists that Quill uses.
6. `docs/build.md` (version line), `README.md` (toolchain line), `schema/README.md`,
   and `THIRD_PARTY.md`.
7. Gate, then a decision doc (`docs/decisions/codex-tdlib-X.Y.Z.md`, see 1.8.68).

## GPUI Kit

1. Read the release notes linked in the issue
   (https://github.com/longbridge/gpui-component/releases).
2. Bump the `=` pin of `gpui-kit` in `Cargo.toml`.
3. Re-vendor every GPUI crate in `third_party/` (`gpui-base`, `gpui-component`,
   `gpui`, `gpui_platform_{apple,macos,linux,windows,web}`,
   `gpui_renderer_{wgpu,d3d11}`) at the new registry version, each as two
   commits: a **pristine** commit with the unmodified registry copy, then a **patch**
   commit re-applying Quill's changes (`QUILL-CHANGES.md` lists them; the diff
   against the pristine commit is the patch). Update the version comments next to
   the `[patch.crates-io]` entries in `Cargo.toml`.
4. Refresh `.claude/skills/gpui-kit` from the new tag (and the version note in its
   `SKILL.md`), and `GPUI_KIT_VERSION` if `src/pins.rs` still carries it.
5. `bash /Users/idan/Developer/Projects/quill-tools/gate.sh`, fix API changes,
   then a visual check (demo-capture screenshots of the main screens, light and dark).
6. Decision doc with what changed in the patched crates.

## Other crates

- Compatible updates: `cargo update`, gate, commit `Cargo.lock`. Batch them; split
  out a crate that breaks something.
- Newer majors: bump one crate per PR, read its changelog, fix call sites, gate.
- Crates with an `=` pin stay pinned until a reason to move is written down.
- A major held until upstream is ready goes in `HELD_MAJORS` in
  `scripts/deps-watch.py` with the reason. The crates issue then lists it under
  "Held on purpose"; a later major than the held one is reported as normal work.
  Remove the entry when the crate is adopted.

## Native dependencies

- **FFmpeg**: change `TAG` and `COMMIT` in `scripts/build-ffmpeg.sh` (the commit is
  the tag's commit), check `licenses/ffmpeg/` and the `windows-ffmpeg` job cache key
  (it hashes the script), rebuild `quillvideo`, run the `video_decode` tests.
  `scripts/release-lgpl-sources.sh` reads the pin for the LGPL source archive.
- **dav1d** (AV1 decoding for video and calls; not watched: it follows Telegram
  Desktop): change `DAV1D_TAG` and `DAV1D_COMMIT` in `scripts/dav1d.sh`, the one
  pin `build-ffmpeg.sh` and `build-tgcalls.sh` share, update `THIRD_PARTY.md`,
  rebuild both and run the `video_decode` tests.
- **ThorVG** (animated stickers, compiled in by `build.rs`): run
  `scripts/vendor-thorvg.sh <tag>`, which replaces `third_party/thorvg` with that
  tag's CPU engine, Lottie loader, raw loader and C API, applies
  `native/patches/thorvg-sticker-limits.patch` and records the commit in `VERSION`.
  If the patch stops applying, the script stops: port each change
  (`third_party/thorvg/QUILL-CHANGES.md` says what each file's changes touch). To regenerate
  the patch, run the script with `THORVG_NO_PATCH=1`, stage the result, make the
  changes, then run `git diff --relative=third_party/thorvg -- third_party/thorvg/src`
  into the patch file. Build (a new source file is picked up automatically; a new
  `#include` of an unvendored file fails here, so extend the script's list), then
  regenerate the golden frames and look at every changed one:
  `QUILL_GOLDEN_DIFF=<dir> cargo test --no-default-features --test sticker_golden -- --ignored`
  writes old, new and diff PNGs to `<dir>`. Commit the new references with the
  bump and say in the PR what changed and why it is right. Run the
  `sticker_playback` tests and a `/verify` capture of animated stickers. Read
  the release notes for C API changes (`src/sticker_playback/thorvg.rs` declares
  the functions it calls) and for new threading or allocator behavior
  (docs/decisions/thorvg-sticker-renderer.md lists what Quill relies on).
- **tgcalls** (not watched: it follows Telegram Desktop): change the pins in
  `scripts/build-tgcalls.sh` to the ones tdesktop's `dev` uses, check that
  Quill's patches in `native/quill-calls/patches` still apply, and run the
  quill-calls workflow (docs/decisions/tgcalls-engine.md).
- **zbus 5** (`third_party/zbus`, RUSTSEC-2026-0724): no 5.x release has the fix, so
  zbus 5.19.0 is vendored with it (`third_party/zbus/QUILL-CHANGES.md`). Drop the copy and
  its `[patch.crates-io]` entry when ksni, accesskit_unix, atspi, ashpd 0.13 and Quill are on
  zbus 6, or when a fixed 5.x is out; the `gpui-kit` watch lists a newer 5.x under "Vendored
  crates". `cargo deny` does not match vendored copies with advisories, so read new `zbus`
  advisories by hand while it is here. `cargo test --lib dbus_header` tests the copy in use.
- **Rust toolchain**: `rust-toolchain.toml`, the `toolchain:` lines in `.github/workflows/*.yml`,
  `docs/build.md` and the README. The MSRV (`rust-version` in every Cargo.toml) follows the
  pin. Read the release notes for std APIs, lints and Cargo features worth adopting, fix new
  clippy lints, gate.
- **GitHub Actions**: bump the `uses:` ref; for SHA-pinned actions update the SHA and
  its `# vN` comment together. Run `actionlint`.

**Cooldown.** `.cargo/config.toml` sets `registry.global-min-publish-age = "3 days"`: the
resolver skips crate versions younger than that unless they are already in `Cargo.lock`. A
watch issue can name a version that `cargo update` will not take yet; wait, or take it on
purpose with `CARGO_RESOLVER_INCOMPATIBLE_PUBLISH_AGE=allow cargo update -p <crate>`.

Every dependency PR: gate (`GATE OK`), one decision doc line on how it was verified,
and close the watch issue with the PR (`Closes #N`) if the watch has not already.
