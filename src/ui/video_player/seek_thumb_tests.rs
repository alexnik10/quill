//! Unit and fixture tests for `seek_thumb` (channel draining, pre-turn
//! dimension swapping, decoder health classification, upright rotation, and
//! partial-stream recovery with zero download wakes).
#![deny(clippy::indexing_slicing)]

use super::native::{BackendDecoder, DecoderHealth, classify_outcome, pre_turn_max_px};
use super::{SeekThumbSource, ThumbDelivery, ThumbOutcome, ThumbRequest, thumb_channel};
use gpui_kit::RenderImage;
use quill::ids::{FileId, RequestId};
use quill::telegram::envelope::{LocalFileState, ParsedFile};
use quill::video_stream::StreamBuffer;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn poll_ready<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(out) => out,
        Poll::Pending => panic!("expected queued delivery to resolve immediately"),
    }
}

fn test_frame() -> Arc<RenderImage> {
    Arc::new(RenderImage::new(smallvec::SmallVec::from_buf([
        image::Frame::new(image::RgbaImage::new(4, 4)),
    ])))
}

#[test]
fn thumb_channel_drains_queued_items_after_sender_drops() {
    let (tx, mut rx) = thumb_channel();
    assert!(tx.send(ThumbDelivery {
        request: RequestId(1),
        bucket_ms: 250,
        turns: 0,
        outcome: ThumbOutcome::Unbuffered,
    }));
    assert!(tx.send(ThumbDelivery {
        request: RequestId(2),
        bucket_ms: 500,
        turns: 0,
        outcome: ThumbOutcome::Unavailable,
    }));
    // Dropping the sender before the receiver polls must NOT discard queued
    // items (otherwise `Unavailable` from a dying worker is lost).
    drop(tx);

    let first = poll_ready(rx.next()).expect("first queued item must drain");
    assert_eq!(first.bucket_ms, 250);
    assert!(matches!(first.outcome, ThumbOutcome::Unbuffered));

    let second = poll_ready(rx.next()).expect("queued Unavailable must drain");
    assert_eq!(second.bucket_ms, 500);
    assert!(matches!(second.outcome, ThumbOutcome::Unavailable));

    assert!(poll_ready(rx.next()).is_none());
}

#[test]
fn pre_turn_max_px_swaps_dimensions_on_odd_quarter_turns() {
    assert_eq!(pre_turn_max_px((158, 280), 0), (158, 280));
    assert_eq!(pre_turn_max_px((158, 280), 1), (280, 158));
    assert_eq!(pre_turn_max_px((158, 280), 2), (158, 280));
    assert_eq!(pre_turn_max_px((158, 280), 3), (280, 158));
}

#[test]
fn proven_decoder_downgrades_later_failure_to_missed_not_unavailable() {
    let mut health = DecoderHealth::Unproven;
    assert!(matches!(
        classify_outcome(&mut health, ThumbOutcome::Unavailable),
        ThumbOutcome::Unavailable
    ));
    assert!(matches!(
        classify_outcome(&mut health, ThumbOutcome::Frame(test_frame())),
        ThumbOutcome::Frame(_)
    ));
    // Once a clip has produced a frame, a single failed timestamp must NOT
    // disable previews for the entire clip.
    assert!(matches!(
        classify_outcome(&mut health, ThumbOutcome::Unavailable),
        ThumbOutcome::Missed
    ));
    assert!(matches!(
        classify_outcome(&mut health, ThumbOutcome::Unbuffered),
        ThumbOutcome::Unbuffered
    ));
}

#[test]
fn a_real_decode_failure_after_a_frame_keeps_previews_alive() {
    #[cfg(not(target_os = "macos"))]
    if !quill::video_decode::available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("quill-thumb-missed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("clip.mp4");
    std::fs::copy(fixture("clip-h264-aac.mp4"), &path).expect("copy fixture");
    let request = |max_px| ThumbRequest {
        request: RequestId(1),
        bucket_ms: 200,
        duration_secs: 1.0,
        max_px,
        turns: 0,
    };
    let mut proven = BackendDecoder::new(SeekThumbSource::LocalFile(path.clone()));
    assert!(matches!(
        proven.decode(request((160, 90))),
        ThumbOutcome::Frame(_)
    ));
    // On FFmpeg a new pixel box reopens the file; on macOS the generator stays
    // open for the same path and fails reading the corrupted bytes underneath.
    std::fs::write(&path, b"not a video").expect("corrupt the copy");
    assert!(matches!(
        proven.decode(request((96, 54))),
        ThumbOutcome::Missed
    ));
    // The same file on a clip that never produced a frame ends previews.
    let mut fresh = BackendDecoder::new(SeekThumbSource::LocalFile(path));
    assert!(matches!(
        fresh.decode(request((96, 54))),
        ThumbOutcome::Unavailable
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rotated_fixture_decodes_upright_and_keeps_sharpness_on_odd_turns() {
    let path = fixture("clip-rotated.mp4");
    #[cfg(not(target_os = "macos"))]
    if !quill::video_decode::available() {
        return;
    }
    let mut decoder = BackendDecoder::new(SeekThumbSource::LocalFile(path));
    // `clip-rotated.mp4` is 64x96 once rotated upright by its display matrix.
    let ThumbOutcome::Frame(image) = decoder.decode(ThumbRequest {
        request: RequestId(1),
        bucket_ms: 200,
        duration_secs: 1.0,
        max_px: (64, 96),
        turns: 0,
    }) else {
        panic!("expected upright thumbnail frame from clip-rotated.mp4");
    };
    let sz = image.size(0);
    assert!(
        sz.height.0 > sz.width.0,
        "expected upright portrait thumbnail, got {}x{}",
        sz.width.0,
        sz.height.0
    );
    // Rotating 90° clockwise swaps display box to 96x64; pre-turn decode must
    // swap max_px back to 64x96 so the rotated image stays sharp (width ~96,
    // not downscaled to 64 before rotating).
    let ThumbOutcome::Frame(turned) = decoder.decode(ThumbRequest {
        request: RequestId(2),
        bucket_ms: 200,
        duration_secs: 1.0,
        max_px: (96, 64),
        turns: 1,
    }) else {
        panic!("expected rotated thumbnail frame");
    };
    let tsz = turned.size(0);
    assert!(
        tsz.width.0 > tsz.height.0 && tsz.width.0 >= 90,
        "expected full-sharpness rotated landscape thumbnail (~96x64), got {}x{}",
        tsz.width.0,
        tsz.height.0
    );
}

#[test]
fn partial_stream_recovers_after_early_hover_and_never_wakes_downloader() {
    let path = fixture("clip-h264-aac.mp4");
    #[cfg(not(target_os = "macos"))]
    if !quill::video_decode::available() {
        return;
    }
    let total = std::fs::metadata(&path).expect("fixture metadata").len();
    let stream = StreamBuffer::new(FileId(77), total, "video/mp4");
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_clone = wakes.clone();
    stream.set_need_data_wake(Box::new(move |_| {
        wakes_clone.fetch_add(1, Ordering::SeqCst);
    }));
    let feed_prefix = |prefix: u64| {
        stream.on_file_update(&ParsedFile {
            id: FileId(77),
            size: total as i64,
            expected_size: total as i64,
            remote_unique_id: "r".into(),
            local: LocalFileState::from_parts(
                path.to_str().expect("utf8 fixture path"),
                true,
                true,
                false,
                prefix as i64,
            )
            .with_prefix(0, prefix as i64),
        });
    };

    // 1) Early hover while `moov` header (32..1818) is still incomplete:
    //    1,000 bytes lets t=0.05s pass linear `is_time_buffered`, so the
    //    decoder opens, hits `Unbuffered`, and drops the unproven generator.
    feed_prefix(1_000);
    let mut decoder = BackendDecoder::new(SeekThumbSource::Stream(stream.clone()));
    let early = decoder.decode(ThumbRequest {
        request: RequestId(1),
        bucket_ms: 50,
        duration_secs: 1.0,
        max_px: (160, 90),
        turns: 0,
    });
    assert!(
        matches!(early, ThumbOutcome::Unbuffered),
        "expected Unbuffered before moov header is local"
    );

    // 2) Once 70% arrives (still incomplete, not completed!), the same
    //    `BackendDecoder` must recover and decode a buffered frame cleanly.
    feed_prefix((total * 70) / 100);
    let buffered = decoder.decode(ThumbRequest {
        request: RequestId(2),
        bucket_ms: 200,
        duration_secs: 1.0,
        max_px: (160, 90),
        turns: 0,
    });
    assert!(
        matches!(buffered, ThumbOutcome::Frame(_)),
        "expected decoder to recover once moov + prefix bytes arrive"
    );

    // 3) Unbuffered tail still returns Unbuffered with 0 download wakes.
    let unbuffered = decoder.decode(ThumbRequest {
        request: RequestId(3),
        bucket_ms: 900,
        duration_secs: 1.0,
        max_px: (160, 90),
        turns: 0,
    });
    assert!(
        matches!(unbuffered, ThumbOutcome::Unbuffered),
        "expected Unbuffered outside buffered prefix"
    );
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
}

/// AVFoundation has no decoder for AV1 before the M3, and while a clip
/// downloads it could only answer "not there yet".
#[cfg(target_os = "macos")]
#[test]
fn a_downloading_av1_clip_gets_a_preview() {
    if !quill::video_decode::available() {
        return;
    }
    let path = fixture("clip-av1-aac.mp4");
    let total = std::fs::metadata(&path).expect("fixture").len();
    let stream = quill::video_stream::StreamBuffer::new(quill::ids::FileId(1), total, "video/mp4");
    let prefix = total - 200;
    stream.on_file_update(&quill::telegram::envelope::ParsedFile {
        id: quill::ids::FileId(1),
        size: total as i64,
        expected_size: total as i64,
        remote_unique_id: "r".into(),
        local: quill::telegram::envelope::LocalFileState::from_parts(
            path.to_str().expect("utf8 path"),
            true,
            true,
            false,
            prefix as i64,
        )
        .with_prefix(0, prefix as i64),
    });
    let mut decoder = BackendDecoder::new(SeekThumbSource::Stream(stream));
    let outcome = decoder.decode(ThumbRequest {
        request: RequestId(1),
        bucket_ms: 0,
        duration_secs: 1.5,
        max_px: (160, 90),
        turns: 0,
    });
    assert!(matches!(outcome, ThumbOutcome::Frame(_)));
}
