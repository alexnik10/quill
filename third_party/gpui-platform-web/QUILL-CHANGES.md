# Changes made by the Quill project

This directory is gpui_platform_web 0.3.0 from crates.io (Apache-2.0,
`LICENSE-APACHE`), GPUI's browser (wasm) platform, used through
`[patch.crates-io]` in Quill's `Cargo.toml`. The commit
`f53227195cc2a77609c49acbac883c00cf037227`
("Vendor the unmodified gpui_platform_web 0.3.0 registry copy of
gpui_platform_web") added the unmodified registry copy (without the
registry's `.cargo-ok`, `.cargo_vcs_info.json`, `Cargo.toml.orig` and
`Cargo.lock`), so
`git diff f53227195cc2a77609c49acbac883c00cf037227 -- third_party/gpui-platform-web`
shows every change. (Vendored in `docs/decisions/gpui-kit-1-0-0.md`.)

Quill never builds for wasm, but `gpui-kit` and `gpui_platform` name this
crate, so Cargo resolves its dependencies for every target into one lockfile.

- `Cargo.toml`: `unicode-properties` was pinned `=0.1.3`. Cargo keeps one
  version of a crate per semver range, so the pin held Quill's own
  `unicode-properties` (emoji and general-category checks in
  `src/display_text.rs` and `src/ui/search_ui/mod.rs`) and
  `gpui_renderer_wgpu`'s on 0.1.3's Unicode 16 tables instead of 0.1.5's
  Unicode 18. The requirement is `0.1.3` (any 0.1.x from 0.1.3), which
  resolves to 0.1.5 like before the GPUI 0.3.0 bump.
- `src/events.rs`: every `TouchEvent` it builds sets the new
  `timestamp` field (Quill's gpui, see `third_party/gpui/QUILL-CHANGES.md`,
  "Touch events carry the platform's time") to `None`, so the gesture
  recognizer times browser touches when it handles them, as before.
- `src/platform.rs`: when `initialize_graphics` fails in
  `WebPlatform::run`, dispatch a `gpui-graphics-unavailable` DOM `Event`
  on the browser `Window` after rendering the fallback message so an
  embedding host page (`site/demo.html`) can fall back immediately
  instead of waiting for a timeout.
