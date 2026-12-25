//! What macOS says about a file's video: whether AVFoundation can decode it
//! here (`AVAssetTrack.isDecodable`). It answers for this Mac and this file,
//! so AV1 is refused on an M1 and played on an M3 with no list of chips.
#![deny(clippy::indexing_slicing)]

use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{AVAsset, AVAssetTrack, AVMediaTypeVideo};
use objc2_core_media::CMFormatDescription;

/// A video no track of which the system can decode.
pub(super) struct UndecodableVideo {
    /// FFmpeg's name for the codec, or the file's own tag.
    pub(super) codec: String,
    /// The coded size.
    pub(super) size: Option<(u32, u32)>,
}

/// `Some` when the asset has video and the system can decode none of it. An
/// asset without video (or one not read yet) is `None`. Reads the tracks
/// synchronously: ask once AVFoundation has loaded them, or off the UI
/// thread.
pub(super) fn undecodable_video(asset: &AVAsset) -> Option<UndecodableVideo> {
    // SAFETY: an AVFoundation global.
    let video = unsafe { AVMediaTypeVideo }?;
    // SAFETY: reading the tracks of a live asset; the deprecation is of the
    // blocking form, see above.
    #[allow(deprecated)]
    let tracks = unsafe { asset.tracksWithMediaType(video) };
    // SAFETY: a property read on a live track.
    if tracks.iter().any(|track| unsafe { track.isDecodable() }) {
        return None;
    }
    let track = tracks.firstObject()?;
    // SAFETY: as above.
    let natural = unsafe { track.naturalSize() };
    let side = |value: f64| (value.is_finite() && value >= 1.0).then(|| value.abs() as u32);
    Some(UndecodableVideo {
        codec: codec_name(&track),
        size: side(natural.width).zip(side(natural.height)),
    })
}

fn codec_name(track: &AVAssetTrack) -> String {
    // SAFETY: a property read on a live track.
    let descriptions = unsafe { track.formatDescriptions() };
    let Some(first) = descriptions.firstObject() else {
        return "unknown_codec".into();
    };
    let first: Retained<AnyObject> = first.retain();
    // SAFETY: `formatDescriptions` holds CMFormatDescriptions, which are
    // toll-free objects; `first` keeps it alive across the call.
    let tag = unsafe {
        let description = &*(Retained::as_ptr(&first).cast::<CMFormatDescription>());
        description.media_sub_type()
    };
    tag_name(tag)
}

fn tag_name(tag: u32) -> String {
    match &tag.to_be_bytes() {
        b"av01" => "av1".into(),
        b"vp08" => "vp8".into(),
        b"vp09" => "vp9".into(),
        b"avc1" | b"avc3" => "h264".into(),
        b"hvc1" | b"hev1" => "hevc".into(),
        b"mp4v" => "mpeg4".into(),
        other => String::from_utf8_lossy(other).trim().to_string(),
    }
}

#[cfg(test)]
pub(super) fn asset_of(path: &std::path::Path) -> Retained<objc2_av_foundation::AVURLAsset> {
    use objc2_foundation::{NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    // SAFETY: AVURLAsset is safe to create on any thread.
    unsafe { objc2_av_foundation::AVURLAsset::URLAssetWithURL_options(&url, None) }
}
