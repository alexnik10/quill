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

## macOS

Quill.app plays with AVPlayer. On a chip without an AV1 decoder (M1, M2)
AVFoundation reads an AV1 file, reports it ready and plays the sound, but
its video track says it is not decodable and no picture comes (measured on an
M1 Pro: `VTIsHardwareDecodeSupported(AV1)` false, `isPlayable` and
`isDecodable` false, `AVAssetReader` "Cannot Decode" after 0 frames; H.264 in
the same test plays). Telegram Desktop doesn't use AVPlayer at all: it
decodes with FFmpeg and falls back to dav1d.

The owner chose to use Quill's FFmpeg only for what macOS can't play.

- **The choice is per clip and by what the system says about the file**, never
  by chip name (`src/ui/video_player/system_first.rs`). Every clip opens on
  AVPlayer. When its item leaves `unknown`: ready with a decodable video
  track (or no video) stays; ready with none decodable
  (`AVAssetTrack.isDecodable`, `system_video.rs`), or failed (AV1 or VP9 in
  WebM, "Cannot Open"), goes to the FFmpeg backend Linux and Windows use.
  M3 and later say "decodable" for AV1 and keep the system's decoder.
- Until then the clip reads as opening and AVPlayer is not told to play, so
  its sound never starts over an empty picture. What was asked meanwhile
  (volume, seek) is replayed on the decoder.
- A download in progress hands over too: AVPlayer's loader leaves the stream
  running (`StreamResourceLoader::leave_stream`) and the decoder reads it.
- If FFmpeg can't play it either, the viewer names the format, as on Linux
  and Windows. A build without the libraries shows what the system said.
- Seek previews and the send box / video editor preview use the same test and
  the same decoder. The video editor's frames and export are done by the
  `ffmpeg` program, unchanged.
- A handed-over clip is software-decoded into BGRA images: inline tiles above
  1080p stay stills (the viewer plays them; the message's size is used when
  AVFoundation read none) and it counts against the inline decoded-picture
  budget, as on Linux and Windows. Clips on AVPlayer cost that budget nothing
  and are never refused. A taken-over clip that doesn't fit sleeps, in the
  history or the GIF panel, until there is room
  (`src/ui/inline_players/budget.rs`). It doesn't get AVPlayer's
  hardware surfaces or HDR path; it is tone-mapped like the other platforms.
- WebM video stickers are now decoded in process too: the library ships.

What checking costs: AVPlayer is told to play one poll after it is ready
instead of at open. On an M1 Pro, an AVFoundation test of an H.264 file put
the first picture 0 to 10 ms later (median of 15), under one 60 Hz frame;
reading `isDecodable` itself took under 1 ms.

### Package

`build-ffmpeg.sh` builds dav1d on macOS as on the other systems (it needs
`meson`, `ninja` and `pkg-config`). `macos-package-smoke.sh` ships
`libquillvideo.dylib` in `Contents/Frameworks` beside the FFmpeg libraries
the call library already brought, signs it with them, adds dav1d's licence
text, and runs the packaged app's `--video-probe` on the AV1 test clip. A
bundled Quill loads the library from its own `Contents/Frameworks` only
(`src/video_decode/library_path.rs`), not from `QUILL_VIDEO_LIB` or a build
tree. `release-lgpl-sources.sh` already archives the dav1d source.

Size on an arm64 Mac, the FFmpeg libraries of a release build without dav1d
against the same FFmpeg with it plus the shim, signatures removed:
`libavcodec` 5.48 → 6.52 MB, `libquillvideo.dylib` 0.05 MB; together with the
licence text about **+1.1 MB installed, +0.47 MB zipped**.
