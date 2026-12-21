//! Damaged, truncated and oversized pictures at the places a picked or
//! downloaded file is read: each must answer "cannot read", never end the
//! process, and whole files must still open.

use super::{DecodeError, DecodeSize, contained, decode_file, dimensions};
use crate::ui::editor_art::sticker_pixels;
use crate::ui::send_box_media_check::{MediaCheck, check_photo};
use crate::ui::story_editor::load_photo;
use crate::ui::wallpaper::Wallpaper;
use crate::ui::wallpaper_source::Sources;
use quill::telegram::envelope::StickerFormat;
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn scratch(name: &str, data: &[u8]) -> PathBuf {
    let dir = quill::scratch::process_dir("quill-damaged-pictures");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

/// 32x16: red on the left half, blue on the right.
fn halves(format: image::ImageFormat) -> Vec<u8> {
    let picture = image::RgbImage::from_fn(32, 16, |x, _| {
        image::Rgb(if x < 16 { [255, 0, 0] } else { [0, 0, 255] })
    });
    let mut bytes = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut bytes), format)
        .unwrap();
    bytes
}

fn zip_exr() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/images/halves-zip.exr");
    std::fs::read(path).unwrap()
}

/// Where `marker` starts in `bytes`.
fn find(bytes: &[u8], marker: &[u8]) -> usize {
    bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap()
}

/// Truncated and corrupted copies of the three formats, each one that a
/// decoder must refuse.
fn damaged() -> Vec<(&'static str, Vec<u8>)> {
    let jpeg = halves(image::ImageFormat::Jpeg);
    let png = halves(image::ImageFormat::Png);
    let exr = zip_exr();

    // The frame header (SOF0) claims a component count it does not have.
    let mut bad_jpeg = jpeg.clone();
    let count = find(&jpeg, &[0xFF, 0xC0]) + 9;
    bad_jpeg[count] = 0xFF;
    // The compressed pixels are not a zlib stream any more.
    let mut bad_png = png.clone();
    let data = find(&png, b"IDAT") + 4;
    bad_png[data..data + 8].fill(0xFF);
    // The same for the one ZIP chunk at the end of the EXR.
    let mut bad_exr = exr.clone();
    let chunk = exr.windows(2).rposition(|w| w == [0x78, 0xDA]).unwrap();
    bad_exr[chunk..].fill(0xFF);

    vec![
        ("cut.jpg", jpeg[..find(&jpeg, &[0xFF, 0xDA])].to_vec()),
        ("bad.jpg", bad_jpeg),
        ("cut.png", png[..png.len() / 2].to_vec()),
        ("bad.png", bad_png),
        ("cut.exr", exr[..exr.len() - 20].to_vec()),
        ("bad.exr", bad_exr),
    ]
}

/// A PNG header asking for `side` x `side` pixels of 16-bit RGBA, with no
/// pixels behind it.
fn huge_png(side: u32) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc.sum().to_be_bytes());
    }
    let mut header = [side.to_be_bytes(), side.to_be_bytes()].concat();
    header.extend_from_slice(&[16, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &[0x78, 0x01]);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn wallpaper(path: &Path) -> bool {
    let photo = Wallpaper::Image {
        path: path.to_path_buf(),
        blurred: false,
        tiled: false,
    };
    Sources::default().render(&photo, 20, 20).is_some()
}

#[test]
fn whole_pictures_still_open_everywhere() {
    for (name, bytes) in [
        ("whole.jpg", halves(image::ImageFormat::Jpeg)),
        ("whole.png", halves(image::ImageFormat::Png)),
        ("whole.exr", zip_exr()),
    ] {
        let path = scratch(name, &bytes);
        let photo = load_photo(&path).unwrap_or_else(|| panic!("{name}: story editor"));
        assert_eq!(photo.dimensions(), (32, 16), "{name}");
        let left = photo.get_pixel(4, 8).0;
        assert!(left[0] > 200 && left[2] < 60, "{name}: {left:?}");
        let right = photo.get_pixel(27, 8).0;
        assert!(right[2] > 200 && right[0] < 60, "{name}: {right:?}");
        assert!(wallpaper(&path), "{name}: wallpaper");
        assert_eq!(dimensions(&path), Some((32, 16)), "{name}: header");
        assert!(
            sticker_pixels(&path, StickerFormat::Webp).is_some(),
            "{name}: sticker"
        );
        let icon = quill::app_icon::custom::square_png(&bytes);
        assert!(icon.is_ok(), "{name}: app icon");
    }
}

#[test]
fn damaged_pictures_are_refused_everywhere() {
    for (name, bytes) in damaged() {
        let path = scratch(name, &bytes);
        assert!(
            matches!(
                decode_file(&path, DecodeSize::FULL),
                Err(DecodeError::Failed(_))
            ),
            "{name}: {:?}",
            decode_file(&path, DecodeSize::FULL).map(|image| image.dimensions())
        );
        assert!(load_photo(&path).is_none(), "{name}: story editor");
        assert!(!wallpaper(&path), "{name}: wallpaper");
        assert!(
            sticker_pixels(&path, StickerFormat::Webp).is_none(),
            "{name}: sticker"
        );
        assert!(
            quill::app_icon::custom::square_png(&bytes).is_err(),
            "{name}: app icon"
        );
        // The send box only reads the header of a PNG or JPEG name, so a
        // whole header over damaged pixels may still go as a photo.
        let _ = check_photo(&path);
    }
}

#[test]
fn a_header_asking_for_gigabytes_is_refused_before_allocating() {
    // 60000 x 60000 x 8 bytes is 28.8 GB: the story editor used to ask the
    // allocator for it, which aborts the process when refused.
    let bytes = huge_png(60_000);
    let path = scratch("huge.png", &bytes);
    assert_eq!(
        decode_file(&path, DecodeSize::FULL).err(),
        Some(DecodeError::TooLarge)
    );
    assert!(load_photo(&path).is_none());
    assert!(!wallpaper(&path));
    assert!(matches!(check_photo(&path), MediaCheck::FileOnly));
    assert_eq!(
        quill::app_icon::custom::square_png(&bytes).err(),
        Some(quill::app_icon::custom::ImportError::TooLarge)
    );
}

#[test]
fn a_decoder_panic_is_an_error_filed_as_caught() {
    let mut caught = false;
    let result: Result<(), _> = contained(|| {
        caught = quill::thread_guard::panic_will_be_caught();
        panic!("decoder bug")
    });
    assert_eq!(result, Err(DecodeError::Failed("decoder panicked".into())));
    assert!(caught, "the crash log must not count it as a crash");
}
