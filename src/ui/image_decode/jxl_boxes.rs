//! The part of a JPEG XL file a decode needs.
//!
//! In the container format, `brob` boxes hold Brotli-compressed metadata
//! and `jbrd` the data to rebuild an original JPEG. jxl-oxide decompresses
//! both as the bytes are fed, into buffers with no size limit, so a few
//! kilobytes can ask for gigabytes. Quill reads neither (orientation and
//! colour are in the codestream), so they are left out: no limit is needed
//! for what is never unpacked, and no ordinary picture loses anything.

use std::borrow::Cow;

/// A container starts with this box; a bare codestream does not.
const SIGNATURE: &[u8] = b"\0\0\0\x0cJXL \r\n\x87\n";

/// Boxes jxl-oxide unpacks and Quill does not read.
const UNPACKED: [&[u8]; 2] = [b"brob", b"jbrd"];

/// The box `bytes` starts with: its type and whole length. `None` when
/// there is no full header, or the length it states is shorter than it.
fn header(bytes: &[u8]) -> Option<(&[u8], usize)> {
    let short = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
    let kind = bytes.get(4..8)?;
    let (length, header) = match short {
        // Runs to the end of the file.
        0 => (bytes.len() as u64, 8),
        1 => (u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?), 16),
        length => (u64::from(length), 8),
    };
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    (length >= header).then_some((kind, length))
}

/// `bytes` without the boxes above. A file cut inside one of them ends
/// before it, so it still reads as cut where it was.
pub(crate) fn picture_only(bytes: &[u8]) -> Cow<'_, [u8]> {
    if !bytes.starts_with(SIGNATURE) {
        return Cow::Borrowed(bytes);
    }
    let mut kept: Option<Vec<u8>> = None;
    let mut at = 0;
    while let Some(rest) = bytes.get(at..).filter(|rest| !rest.is_empty()) {
        // What is not a box is jxl-oxide's to refuse or ignore.
        let Some((kind, length)) = header(rest) else {
            if let Some(kept) = kept.as_mut() {
                kept.extend_from_slice(rest);
            }
            break;
        };
        let whole = rest.get(..length).unwrap_or(rest);
        if UNPACKED.contains(&kind) {
            kept.get_or_insert_with(|| bytes.get(..at).unwrap_or_default().to_vec());
        } else if let Some(kept) = kept.as_mut() {
            kept.extend_from_slice(whole);
        }
        at += whole.len();
    }
    kept.map_or(Cow::Borrowed(bytes), Cow::Owned)
}
