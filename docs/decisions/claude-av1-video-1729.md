# AV1 video (issue #1729)

An AV1 video in a chat showed "This video can't be played" on Linux and
Windows: the bundled FFmpeg had no AV1 decoder. FFmpeg's own `av1` decoder
only drives graphics hardware.

## Linux and Windows

- `libavcodec` now links **dav1d 1.5.5** (BSD-2-Clause) statically, as
  Telegram Desktop's does (`Telegram/build/prepare/prepare.py`). Playback,
  thumbnails, the video editor and probing get it from the same library; no
  new file for a user to install.
- The pin and the build step are `scripts/dav1d.sh`, sourced by both
  `build-ffmpeg.sh` and `build-tgcalls.sh`.
- Software decoding only; "Hardware accelerated video decoding" does not
  change AV1. Using FFmpeg's `av1` decoder for D3D11VA is possible later.
- When a video still can't play, the viewer names the format ("the FFV1
  format isn't supported") or says the file is damaged or incomplete
  (`src/video_decode/failure.rs`).
- Quality picker unchanged: at the same height H.264 still beats AV1.

Measured on a 4-core 2.1 GHz Xeon VM, 1080p24 at about 3 Mbps: 8-bit decodes
at about 190 fps (120 fps on one thread), 10-bit at about 130 fps (75 on one
thread). `libavcodec` grows from 8.7 to 10.8 MB on x86_64 Linux (stripped),
about 0.9 MB compressed.

## macOS (not built)

Quill.app plays with AVPlayer, which by all the evidence found decodes AV1
only on chips with an AV1 decoder (M3 and later). Nothing here was run on a
Mac.

- Apple: [`VTIsHardwareDecodeSupported`](https://developer.apple.com/documentation/videotoolbox/vtishardwaredecodesupported(_:))
  answers only for hardware. No Apple page found promises a software AV1
  decoder for AVFoundation;
  [a developer report](https://developer.apple.com/forums/thread/722933) has
  `VTDecompressionSession` failing for AV1 although macOS carries one.
  [`AVAssetTrack.isDecodable`](https://developer.apple.com/documentation/avfoundation/avassettrack/isdecodable)
  is the per-file test.
- What an M1/M2 user probably sees (not verified): sound over the still
  picture with no message, or the "can't be played" plate. Previews in the
  send box and video editor need an `ffmpeg` of the user's own.
- Telegram Desktop does not use AVPlayer for this: it decodes with FFmpeg,
  tries the hardware decoder and falls back to dav1d
  (`ffmpeg/ffmpeg_utility.cpp`, `media/streaming/media_streaming_utility.cpp`).

| Option | App size | Effect |
| --- | --- | --- |
| **FFmpeg only for a track AVFoundation can't decode (recommended)** | about +0.9 MB installed, +0.4 MB download (estimate: the FFmpeg libraries already ship for calls; add dav1d and `libquillvideo.dylib`) | M1/M2 play AV1; H.264 and M3+ stay on AVPlayer. Medium work: the backend choice is per process today and must become per player. |
| FFmpeg for every video on macOS | same | Less routing, but loses hardware decoding and AVPlayer's surfaces for H.264/HEVC, and AV1 is software on M3 too. |
| Play an H.264 rendition from `alternative_videos` | 0 | Only when the message has one, which is often not the case; the original is preferred today. |
| Only say the Mac can't play AV1 | 0 | Clear message, still no video. Worth having as the fallback of any option. |

With the recommended option, drop the `OS != macos` conditions in
`build-ffmpeg.sh`, ship the shim in `macos-package-smoke.sh`, and run the
`video_decode::tests::av1` tests on macOS.
