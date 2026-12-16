//! `quill --video-probe <file>` CLI entry point.
#![deny(clippy::indexing_slicing)]

use super::{BgraPool, Demuxer, Item, OpenOptions, PixelOutput, Pixels, ffi};
use std::path::Path;

/// `quill --video-probe <file>`: decode a whole file with the installed
/// decoder and print what came out, with the mean and worst time spent
/// turning a decoded picture into its pixels. The package smoke tests run
/// it against the bundled libraries. `QUILL_VIDEO_PROBE_OUTPUT=nv12` asks
/// for NV12 pictures, as the Linux and Windows player does. Returns the
/// process exit code.
pub fn probe_cli(path: Option<&str>) -> i32 {
    let Some(path) = path else {
        eprintln!("usage: quill --video-probe <file>");
        return 2;
    };
    let options = OpenOptions {
        hardware: true,
        ..OpenOptions::viewer()
    };
    let pool = BgraPool::default();
    let mut demuxer = match ffi::FfiDemuxer::open(Path::new(path), &options) {
        Ok(demuxer) => demuxer.with_bgra_pool(pool.clone()),
        Err(err) => {
            eprintln!("video-probe: {err}");
            return 1;
        }
    };
    if std::env::var("QUILL_VIDEO_PROBE_OUTPUT").is_ok_and(|output| output == "nv12") {
        demuxer.set_output(PixelOutput::Nv12);
    }
    let info = demuxer.info();
    let (mut frames, mut samples) = (0usize, 0usize);
    let mut size = (0, 0);
    let (mut convert_total, mut convert_max, mut format) = (0u64, 0u32, "none");
    loop {
        match demuxer.next() {
            Ok(Some(Item::Video(frame))) => {
                frames += 1;
                size = (frame.width, frame.height);
                convert_total += u64::from(frame.convert_us);
                convert_max = convert_max.max(frame.convert_us);
                format = frame.pixels.trace_name();
                if let Pixels::Bgra(bytes) = frame.pixels {
                    pool.give(bytes);
                }
            }
            Ok(Some(Item::Audio(chunk))) => samples += chunk.samples.len(),
            Ok(None) => break,
            Err(err) => {
                eprintln!("video-probe: {err}");
                return 1;
            }
        }
    }
    println!(
        "video={} {}x{} frames={frames} audio={} samples={samples} hardware={} \
         pixels={format} convert_us_mean={} convert_us_max={convert_max}",
        info.video_codec,
        size.0,
        size.1,
        info.audio_codec,
        demuxer.info().hardware,
        convert_total.checked_div(frames as u64).unwrap_or(0),
    );
    i32::from(info.has_video && frames == 0)
}
