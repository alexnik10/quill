# Changes made by the Quill project

This directory is gpui-pre-d3d11 0.3.16 from crates.io (Apache-2.0,
`LICENSE-APACHE`), GPUI's Direct3D 11 renderer extracted from
`gpui-pre-windows` in 0.3.16, used through `[patch.crates-io]` in Quill's
`Cargo.toml`. The commit `c37cb400e897ea4671da5afab4f75d725e6d4d41`
("Vendor the unmodified gpui-pre 0.3.16 registry copy of gpui-pre-d3d11")
added the unmodified registry copy (without the registry's `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.toml.orig`, and `Cargo.lock`), so
`git diff c37cb400e897ea4671da5afab4f75d725e6d4d41 -- third_party/gpui-pre-d3d11`
shows every change. (Carried over from `third_party/gpui-pre-windows` in
`docs/decisions/gpui-kit-0-13-0.md`.)

Changes ported from `gpui-pre-windows` 0.3.15:

- `Cargo.toml`: makes `image` unconditional for `D3D11Renderer::render_to_image`
  and enables `windows` feature `Win32_Devices_Display` for `hdr_output`.
- `build.rs`: compiles `hdr_surface` and `yuv_surface` from `src/shaders.hlsl`
  along with `lens` and `lens_downsample` from `src/shaders_lens.hlsl` into
  `.cso` objects (or placeholders when cross-checking off Windows).
- `src/gpui_d3d11.rs`: exports `pub mod hdr_output`, `mod surface_support`,
  and adds `D3D11Session` helpers (`is_device_lost`, `is_invalidated`,
  `take_invalidated`, `same_device`, `recreate_devices`) so `gpui-pre-windows`
  keeps its device-loss retry, generation check, and handover logic.
- `src/hdr_output.rs`, `src/hdr_surfaces.rs`, `src/shaders.hlsl` (`hdr_surface`,
  `to_output`): scRGB `R16G16B16A16_FLOAT` swap chain and HDR tone-mapping for
  HDR stills (`docs/decisions/hdr-viewer-windows.md`). In 0.3.16 upstream
  inlined `alpha_correction.hlsl` into `src/shaders.hlsl`; Quill keeps
  `monochrome_sprite_fragment_impl` wrapped with `to_output`.
- `src/yuv_surfaces.rs`, `src/surface_support.rs`, `src/shaders.hlsl`
  (`yuv_surface`): NV12 video textures and `QUILL_TRACE_VIDEO` diagnostics
  (`docs/decisions/video-player-nv12.md`).
- `src/backdrop_glass.rs`, `src/shaders_lens.hlsl`, `src/directx_renderer.rs`:
  backdrop glass lens rendering and downsample passes (`docs/decisions/glass-effects.md`).
- `src/snapshots.rs`: GPU snapshot textures (`pub fn snapshot_max_side`,
  `draw_snapshot`, `take_snapshot_losses`; `docs/decisions/snapshot-transitions.md`).
- `src/directx_renderer.rs`: remembers `disable_direct_composition` across
  device-loss retries; shares compiled shaders per `ID3D11Device` via
  `shared_shaders` using 0.3.16's `shader_bytes`; makes `render_to_image`
  unconditional for `Window::capture_frame`.
- `src/directx_devices.rs`: avoids `.unwrap()` in `try_to_recover_from_device_lost`.
- `src/directx_atlas.rs`: exposes `DirectXAtlas::removals()`, glyph sweep
  forwarding (`next_use_mark`, `{emoji,text}_glyph_count`,
  `remove_{emoji,text}_glyphs_unused_since`), `QUILL_TRACE_VIDEO` upload
  timing, and `is_small_image` (`<= 128 px` packed into `512²` textures,
  `129..=512 px` in `1024²`, `> 512 px` dedicated exact textures via upstream's
  `is_image: bool` and `DEDICATED_TEXTURE_THRESHOLD`).
