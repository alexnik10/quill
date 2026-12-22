use super::macos::{capped_long_edge, peak_channel};
use super::{HDR_MAX_PIXELS, decode, probe, probe_file};
use crate::ui::image_decode::DecodeError;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/hdr")
        .join(name)
}

/// ImageIO reads ISO 21496-1 gain maps from macOS 15 on.
fn reads_iso_gain_maps() -> bool {
    objc2_foundation::NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(
        objc2_foundation::NSOperatingSystemVersion {
            majorVersion: 15,
            minorVersion: 0,
            patchVersion: 0,
        },
    )
}

#[test]
fn probes_hdr_data_without_decoding() {
    assert!(probe(&fixture("pq.heic")));
    assert!(!probe(&fixture("sdr.heic")));
    assert_eq!(probe_file(&fixture("missing.heic")), None);
    assert_eq!(probe_file(&fixture("sdr.heic")), Some(false));
    if reads_iso_gain_maps() {
        assert!(probe(&fixture("gainmap.heic")));
    }
}

#[test]
fn pq_decodes_above_sdr_white() {
    let Ok(Some(pixels)) = decode(&fixture("pq.heic"), 4096) else {
        panic!("pq.heic should decode to HDR");
    };
    assert_eq!(pixels.size, (64, 64));
    assert!(
        pixels.peak > 3.5 && pixels.peak < 4.5,
        "peak {}",
        pixels.peak
    );
}

#[test]
fn gain_map_decodes_above_sdr_white() {
    if !reads_iso_gain_maps() {
        return;
    }
    let Ok(Some(pixels)) = decode(&fixture("gainmap.heic"), 4096) else {
        panic!("gainmap.heic should decode to HDR");
    };
    assert!(pixels.peak > 2.0, "peak {}", pixels.peak);
}

#[test]
fn sdr_picture_has_no_hdr_rendition() {
    assert!(matches!(decode(&fixture("sdr.heic"), 4096), Ok(None)));
}

#[test]
fn decode_honours_the_long_edge() {
    let Ok(Some(pixels)) = decode(&fixture("pq.heic"), 32) else {
        panic!("pq.heic should decode to HDR");
    };
    assert_eq!(pixels.size, (32, 32));
}

#[test]
fn long_edge_stays_within_the_picture_and_the_pixel_cap() {
    assert_eq!(capped_long_edge((4032, 3024), 2048), 2048);
    assert_eq!(capped_long_edge((4032, 3024), 8192), 4032);
    let edge = capped_long_edge((8000, 6000), 8192);
    let other = u64::from(edge) * 6000 / 8000;
    assert!(u64::from(edge) * other <= HDR_MAX_PIXELS, "edge {edge}");
    assert!(edge > 5500, "edge {edge}");
}

#[test]
fn peak_skips_alpha_and_row_padding() {
    // Two pixels per row plus two halves of padding; alpha is 8.0.
    let row = [
        0x3c00, 0x3c00, 0x3c00, 0x4800, 0x4000, 0, 0, 0x4800, 0x7bff, 0x7bff,
    ];
    assert_eq!(peak_channel(&row, 10, 2), 2.0);
}

#[test]
fn peak_ignores_negative_and_non_finite_values() {
    // -8.0, +inf, NaN, then 1.5.
    let row = [0xc800, 0x7c00, 0x7e00, 0x3c00, 0x3e00, 0, 0, 0x3c00];
    assert_eq!(peak_channel(&row, 8, 2), 1.5);
}

/// A cut copy of an HDR fixture, at the lengths `image_decode`'s cut tests
/// use.
fn cut_copies(name: &str) -> Vec<(usize, PathBuf)> {
    let bytes = std::fs::read(fixture(name)).unwrap();
    let len = bytes.len();
    let dir = quill::scratch::process_dir("quill-cut-hdr");
    std::fs::create_dir_all(&dir).unwrap();
    [len / 4, len / 2, len * 3 / 4, len * 95 / 100]
        .into_iter()
        .chain([64, 16, 4, 1].map(|short| len - short))
        .map(|cut| {
            let path = dir.join(format!("{cut}-{name}"));
            std::fs::write(&path, &bytes[..cut]).unwrap();
            (cut, path)
        })
        .collect()
}

/// ImageIO calls a cut file complete and draws it transparent, so the HDR
/// path refuses it itself: no tag, and no frame over the damaged picture.
#[test]
fn a_cut_hdr_picture_is_neither_tagged_nor_decoded() {
    let mut names = vec!["pq.heic", "pq.jxl"];
    if reads_iso_gain_maps() {
        names.push("gainmap.heic");
    }
    let mut wrong = Vec::new();
    for name in names {
        assert!(probe(&fixture(name)), "{name}: whole file");
        assert!(
            matches!(decode(&fixture(name), 4096), Ok(Some(_))),
            "{name}: whole file"
        );
        for (cut, path) in cut_copies(name) {
            if probe(&path) {
                wrong.push(format!("{name} cut to {cut}: tagged HDR"));
            }
            match decode(&path, 4096) {
                Err(DecodeError::Failed(_)) => {}
                Err(err) => wrong.push(format!("{name} cut to {cut}: {err}")),
                Ok(frame) => wrong.push(format!(
                    "{name} cut to {cut}: decoded, frame {}",
                    frame.is_some()
                )),
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
