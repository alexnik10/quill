//! AV1 (issue #1729): decoded in software by libdav1d, through the same
//! shim as every other codec. `clip-av1-aac.mp4` is 8-bit, 96x64, 15
//! pictures at 10 fps with a keyframe every 5 and 1.5 s of AAC;
//! `clip-av1-10bit.mp4` is its 10-bit copy without sound.

use super::*;
use crate::ids::FileId;
use crate::telegram::envelope::{LocalFileState, ParsedFile};
use crate::video_decode::{FailureCause, PlaybackError, Player, failure_cause};
use crate::video_stream::StreamBuffer;
use std::sync::mpsc;

#[test]
fn a_codec_without_a_decoder_is_named() {
    if !decoder() {
        return;
    }
    let err =
        super::super::ffi::FfiDemuxer::open(&fixture("clip-ffv1.mkv"), &OpenOptions::viewer())
            .err()
            .expect("no FFV1 decoder is built");
    assert_eq!(failure_cause(&err), FailureCause::Format("FFV1".into()));
}

#[test]
fn a_file_that_is_no_video_reads_as_damaged() {
    if !decoder() {
        return;
    }
    let junk = std::env::temp_dir().join(format!("quill-junk-{}.mp4", std::process::id()));
    std::fs::write(&junk, [0x5Au8; 4096]).expect("write");
    let err = super::super::ffi::FfiDemuxer::open(&junk, &OpenOptions::viewer()).err();
    let _ = std::fs::remove_file(&junk);
    assert_eq!(
        err.map(|err| failure_cause(&err)),
        Some(FailureCause::Damaged)
    );
}

const CLIP: &str = "clip-av1-aac.mp4";

#[test]
fn ffmpeg_decodes_av1_with_aac() {
    if !decoder() {
        return;
    }
    let (info, frames, samples) = decode_all(&fixture(CLIP), &OpenOptions::viewer());
    assert_eq!(
        (info.video_codec.as_str(), info.audio_codec.as_str()),
        ("av1", "aac")
    );
    assert_eq!((info.width, info.height), (96, 64));
    assert_eq!(frames.len(), 15);
    assert!(frames.windows(2).all(|w| w[0].pts < w[1].pts));
    // About 1.5 s of mono sound.
    assert!((64_000..=80_000).contains(&samples), "{samples} samples");
}

#[test]
fn ffmpeg_decodes_10_bit_av1_to_the_colours_of_the_8_bit_clip() {
    if !decoder() {
        return;
    }
    let (_, eight, _) = decode_all(&fixture(CLIP), &OpenOptions::viewer());
    let (info, ten, _) = decode_all(&fixture("clip-av1-10bit.mp4"), &OpenOptions::viewer());
    assert_eq!(info.video_codec, "av1");
    assert_eq!(ten.len(), eight.len());
    let (eight, ten) = (eight[0].pixels.bgra(), ten[0].pixels.bgra());
    let (eight, ten) = (eight.expect("BGRA"), ten.expect("BGRA"));
    assert_eq!(ten.len(), 96 * 64 * 4);
    // Two lossy encodes: single pixels differ at edges, the picture as a
    // whole does not (a wrong depth or range would move every pixel).
    let off: u64 = eight
        .iter()
        .zip(ten)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    let mean = off as f64 / ten.len() as f64;
    assert!(mean < 3.0, "{mean}");
}

#[test]
fn ffmpeg_seeks_in_av1() {
    if !decoder() {
        return;
    }
    let mut demuxer = super::super::ffi::FfiDemuxer::open(&fixture(CLIP), &OpenOptions::inline(96))
        .expect("open");
    demuxer.seek(1.25).expect("seek");
    let first = loop {
        match demuxer.next().expect("decode") {
            Some(Item::Video(frame)) => break frame,
            Some(Item::Audio(_)) => continue,
            None => panic!("no picture after seek"),
        }
    };
    assert!((first.pts - 1.2).abs() < 1e-6, "{}", first.pts);
}

/// A download's state: the first `prefix` bytes of `path` are on disk.
fn downloaded(path: &Path, total: u64, prefix: u64) -> ParsedFile {
    let done = prefix == total;
    ParsedFile {
        id: FileId(1),
        size: total as i64,
        expected_size: total as i64,
        remote_unique_id: "r".into(),
        local: LocalFileState::from_parts(
            path.to_str().expect("utf8 path"),
            true,
            !done,
            done,
            prefix as i64,
        )
        .with_prefix(0, prefix as i64),
    }
}

#[test]
fn ffmpeg_decodes_av1_while_it_is_still_downloading() {
    if !decoder() {
        return;
    }
    let path = fixture(CLIP);
    let total = std::fs::metadata(&path).expect("fixture").len();
    let stream = StreamBuffer::new(FileId(1), total, "video/mp4");
    let (wake, woken) = mpsc::channel();
    stream.set_need_data_wake(Box::new(move |_| {
        let _ = wake.send(());
    }));
    stream.on_file_update(&downloaded(&path, total, total / 2));
    let reader = stream.clone();
    let decode = std::thread::spawn(move || {
        let mut demuxer =
            super::super::ffi::FfiDemuxer::open_stream(reader, &OpenOptions::viewer())
                .expect("open the partial clip");
        let mut pictures = 0;
        while let Some(item) = demuxer.next().expect("decode") {
            pictures += usize::from(matches!(item, Item::Video(_)));
        }
        pictures
    });
    // The decoder reads past what is there and asks for the rest.
    woken.recv().expect("asks for more");
    stream.on_file_update(&downloaded(&path, total, total));
    assert_eq!(decode.join().expect("decode thread"), 15);
}

/// A download that fails 1,000 bytes in, before the first picture: the
/// player gives the download's reason, not a verdict on the file.
fn fails_before_the_first_picture(name: &str) {
    let path = fixture(name);
    let total = std::fs::metadata(&path).expect("fixture").len();
    let stream = StreamBuffer::new(FileId(1), total, "video/mp4");
    let (wake, woken) = mpsc::channel();
    stream.set_need_data_wake(Box::new(move |_| {
        let _ = wake.send(());
    }));
    stream.on_file_update(&downloaded(&path, total, 1000));
    let player = Player::open_stream(stream.clone(), OpenOptions::viewer()).expect("open");
    woken.recv().expect("asks for more");
    stream.fail("Download stopped without progress");
    player.wait_frame_settled();
    assert_eq!(
        player.failure(),
        Some(PlaybackError::Download(
            "Download stopped without progress".into()
        ))
    );
}

#[test]
fn a_failed_av1_download_is_not_called_a_damaged_file() {
    if !decoder() {
        return;
    }
    fails_before_the_first_picture(CLIP);
}

#[test]
fn a_failed_h264_download_is_not_called_a_damaged_file() {
    if !decoder() {
        return;
    }
    fails_before_the_first_picture("clip-h264-aac.mp4");
}

#[test]
fn av1_plays_on_past_one_damaged_packet() {
    if !decoder() {
        return;
    }
    let mut bytes = std::fs::read(fixture(CLIP)).expect("fixture");
    // One bit of the picture at 0.6 s (ffprobe's packet `pos` 4117).
    bytes[4117] ^= 0x08;
    let copy = std::env::temp_dir().join(format!("quill-av1-damaged-{}.mp4", std::process::id()));
    std::fs::write(&copy, bytes).expect("write the copy");
    let mut demuxer =
        super::super::ffi::FfiDemuxer::open(&copy, &OpenOptions::viewer()).expect("the file opens");
    let mut last = 0.0;
    let outcome = loop {
        match demuxer.next() {
            Ok(Some(Item::Video(frame))) => last = frame.pts,
            Ok(Some(Item::Audio(_))) => {}
            Ok(None) => break Ok(()),
            Err(err) => break Err(err),
        }
    };
    drop(demuxer);
    let _ = std::fs::remove_file(&copy);
    assert_eq!(outcome, Ok(()));
    assert!((last - 1.4).abs() < 1e-6, "{last}");
}
