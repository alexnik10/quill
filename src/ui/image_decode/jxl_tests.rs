//! JPEG XL: a container cut between the pieces of its codestream, and how
//! much work one decode does.

use super::complete::cut_short;
use super::cut_tests::cut_fixture;
use super::rust_codecs::decode_jxl;
use super::{DecodeSize, Sniffed};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tracing::{field, span, subscriber};

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 8).unwrap();
    [&size.to_be_bytes(), kind.as_slice(), body].concat()
}

/// `data` as a Brotli stream of one uncompressed block.
fn brotli_stored(data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len() - 1).unwrap();
    let header = (length << 4) | (1 << 20);
    let mut stream = header.to_le_bytes()[..3].to_vec();
    stream.extend_from_slice(data);
    stream.push(3);
    stream
}

/// `opaque.jxl`'s codestream in a container, in two `jxlp` pieces with `between`
/// after the first one; and where `between` starts.
fn split_container(between: &[u8]) -> (Vec<u8>, usize) {
    let codestream = cut_fixture("opaque.jxl");
    let (first, rest) = codestream.split_at(codestream.len() / 2);
    let piece = |index: u32, part: &[u8]| boxed(b"jxlp", &[&index.to_be_bytes(), part].concat());
    let mut file = boxed(b"JXL ", b"\r\n\x87\n");
    file.extend(boxed(b"ftyp", b"jxl \0\0\0\0jxl "));
    file.extend(piece(0, first));
    let at = file.len();
    file.extend_from_slice(between);
    file.extend(piece(0x8000_0001, rest));
    (file, at)
}

/// A file cut inside an auxiliary box that stands between two pieces of the
/// picture has lost the rest of the picture.
#[test]
fn a_cut_inside_a_box_between_two_pieces_is_a_cut_file() {
    let text = b"<x:xmpmeta>some text about the picture</x:xmpmeta>";
    let brob = boxed(
        b"brob",
        &[b"xml ".as_slice(), &brotli_stored(text)].concat(),
    );
    let jbrd = boxed(b"jbrd", &[0; 64]);
    let whole_picture = decode_jxl(&cut_fixture("opaque.jxl"), DecodeSize::FULL).unwrap();
    for (name, between) in [("brob", brob), ("jbrd", jbrd)] {
        let (file, at) = split_container(&between);
        assert!(!cut_short(&file, Sniffed::JpegXl), "{name}: whole");
        if name == "brob" {
            let decoded = decode_jxl(&file, DecodeSize::FULL).unwrap();
            assert_eq!(decoded, whole_picture, "{name}: whole");
        }
        for into in [13, between.len() / 2, between.len() - 1] {
            assert!(
                cut_short(&file[..at + into], Sniffed::JpegXl),
                "{name}: cut {into} bytes into the box"
            );
        }
    }
}

/// Bytes after the finished picture that are not a box say nothing about it.
#[test]
fn bad_bytes_after_the_picture_do_not_stop_it_opening() {
    let text = boxed(b"xml ", &[b' '; 8192]);
    let (mut file, _) = split_container(&[]);
    file.extend(text);
    file.extend_from_slice(b"\0\0\0\x02junk");
    assert_eq!(
        decode_jxl(&file, DecodeSize::FULL).unwrap(),
        decode_jxl(&cut_fixture("opaque.jxl"), DecodeSize::FULL).unwrap()
    );
}

/// Counts jxl-oxide's reads of the embedded ICC profile: its reader logs the
/// encoded size once, each time it starts.
struct IccReads(Arc<AtomicUsize>);

struct FieldNames(Vec<&'static str>);

impl field::Visit for FieldNames {
    fn record_debug(&mut self, field: &field::Field, _: &dyn std::fmt::Debug) {
        self.0.push(field.name());
    }
}

impl subscriber::Subscriber for IccReads {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = FieldNames(Vec::new());
        event.record(&mut fields);
        if event.metadata().target() == "jxl_color::icc::decode" && fields.0 == ["enc_size"] {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

/// `icc.jxl` carries a 12 KB profile. Reading it again after every few
/// kilobytes of input is quadratic in the profile's size.
#[test]
fn a_decode_reads_the_icc_profile_once() {
    let bytes = cut_fixture("icc.jxl");
    let reads = icc_reads(|| {
        decode_jxl(&bytes, DecodeSize::FULL).unwrap();
    });
    assert_eq!(reads, 1);
}

/// A file of the cut-short fixtures, for the other JPEG XL reader's tests.
pub(crate) fn fixture(name: &str) -> Vec<u8> {
    cut_fixture(name)
}

/// How often `decode` has jxl-oxide read an embedded ICC profile.
pub(crate) fn icc_reads(decode: impl FnOnce()) -> usize {
    let reads = Arc::new(AtomicUsize::new(0));
    subscriber::with_default(IccReads(reads.clone()), || {
        tracing::callsite::rebuild_interest_cache();
        decode();
    });
    reads.load(Ordering::Relaxed)
}

/// A picture with, between its two pieces, a `brob` box that is not Brotli
/// at all: whoever unpacks it fails.
pub(crate) fn split_with_unreadable_brob() -> Vec<u8> {
    let brob = boxed(b"brob", &[b"xml ".as_slice(), &[0xff; 64]].concat());
    split_container(&brob).0
}

/// Metadata jxl-oxide would unpack without a size limit is not handed to
/// it, so this file opens as the picture it is.
#[test]
fn a_brob_box_is_never_unpacked() {
    let file = split_with_unreadable_brob();
    assert_eq!(
        decode_jxl(&file, DecodeSize::FULL).unwrap(),
        decode_jxl(&cut_fixture("opaque.jxl"), DecodeSize::FULL).unwrap()
    );
    assert!(!cut_short(&file, Sniffed::JpegXl));
    let kept = super::jxl_boxes::picture_only(&file);
    assert!(!kept.windows(4).any(|kind| kind == b"brob"));
}

/// Files with nothing to leave out are handed over as they are.
#[test]
fn an_ordinary_file_is_not_copied() {
    for name in ["opaque.jxl", "icc.jxl"] {
        let bytes = cut_fixture(name);
        assert!(matches!(
            super::jxl_boxes::picture_only(&bytes),
            std::borrow::Cow::Borrowed(_)
        ));
    }
    let (plain, _) = split_container(&[]);
    assert!(matches!(
        super::jxl_boxes::picture_only(&plain),
        std::borrow::Cow::Borrowed(_)
    ));
}

/// jxl-oxide 0.12.6 on a thread pool can wait for ever: a worker that is
/// still rendering a reference frame takes, while it waits for its own
/// jobs, the job that waits for that frame. Without the pool there is no
/// other job to take. Every reader is covered, so the default is checked.
#[test]
fn jpeg_xl_is_never_rendered_on_a_thread_pool() {
    let bytes = cut_fixture("progressive.jxl");
    let ours = super::rust_codecs::read_jxl(&bytes, 64 << 20).expect("read");
    assert!(!ours.pool().is_multithreaded());
    let by_default = jxl_oxide::JxlImage::builder()
        .read(bytes.as_slice())
        .expect("read");
    assert!(!by_default.pool().is_multithreaded());
}
