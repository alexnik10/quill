//! The filled icons (`quill::filled_icons`) against the icons Quill has: none is
//! forgotten, and each is as large as the one it stands for.

use crate::quill_assets::QuillAssets;
use gpui_kit::gpui::AssetSource;
use quill::filled_icons::{NOT_DRAWN, STAYS, path_for, paths};
use std::collections::BTreeSet;
use std::path::Path;

/// The icons Quill can draw at all: a new one is in this list before anything
/// shows it.
fn icons() -> BTreeSet<String> {
    let listed = QuillAssets.list("icons/").expect("a list");
    let names = listed.iter().filter_map(|path| {
        let icon = path.strip_prefix("icons/")?.strip_suffix(".svg")?;
        Some(icon.to_string())
    });
    names.collect()
}

#[test]
fn every_icon_is_mapped_or_stays_for_a_reason() {
    let icons = icons();
    for icon in &icons {
        let mapped = path_for(&format!("icons/{icon}.svg")).is_some();
        let stays = STAYS.iter().any(|(name, _)| name == icon);
        let idle = NOT_DRAWN.contains(&icon.as_str());
        assert!(
            mapped || stays || idle,
            "{icon}: add its Material Symbol to src/filled_icons/table.rs, \
             or the reason why it stays to src/filled_icons/stays.rs"
        );
    }
    // And nothing is there for an icon that is gone.
    let filled = paths().filter_map(|path| path.strip_prefix("icons/filled/"));
    let mapped = filled.filter_map(|file| file.strip_suffix(".svg"));
    let others = STAYS.iter().map(|(icon, _)| *icon);
    for icon in mapped.chain(others).chain(NOT_DRAWN.iter().copied()) {
        assert!(icons.contains(icon), "Quill has no icon {icon}");
    }
}

/// What the files under `src/ui` say about icons.
#[derive(Default)]
struct InCode {
    /// The icons they name.
    named: BTreeSet<String>,
    /// Those that draw a bare name as a child, which goes around the hook.
    bare: Vec<String>,
}

/// The name of an icon in code, `ArrowDownAZ`, as its file has it.
fn file_name(name: &str) -> String {
    let mut file = String::new();
    for letter in name.chars() {
        let new_word = letter.is_uppercase() || letter.is_ascii_digit();
        if new_word && !file.is_empty() {
            file.push('-');
        }
        file.extend(letter.to_lowercase());
    }
    file
}

/// What the enum is called in `code`, which may give it a short name.
fn enum_names(code: &str) -> Vec<String> {
    let renamed = code.split("IconName as ").skip(1);
    let short = renamed.map(|rest| rest.chars().take_while(char::is_ascii_alphanumeric));
    let short = short.map(|name| name.collect::<String>() + "::");
    std::iter::once("IconName::".to_string())
        .chain(short)
        .collect()
}

fn read_code(folder: &Path, found: &mut InCode) {
    for entry in std::fs::read_dir(folder).expect("a folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            read_code(&path, found);
            continue;
        }
        if path.extension().is_none_or(|kind| kind != "rs") {
            continue;
        }
        let code = std::fs::read_to_string(&path).expect("a file");
        let dense: String = code.split_whitespace().collect();
        for called in enum_names(&code) {
            for from in ["", "gpui_kit::assets::"] {
                let bare = ["child(", "prefix("].map(|part| format!("{part}{from}{called}"));
                if bare.iter().any(|bare| dense.contains(bare.as_str())) {
                    found.bare.push(path.display().to_string());
                }
            }
            for (before, rest) in code
                .split(called.as_str())
                .zip(code.split(called.as_str()).skip(1))
            {
                let letters = rest.chars().take_while(char::is_ascii_alphanumeric);
                let name: String = letters.collect();
                let whole = !before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
                // `IconName::ALL` is a list and `IconName::path` a function.
                let icon = name.starts_with(|c: char| c.is_ascii_uppercase())
                    && (name.len() == 1 || name.contains(|c: char| c.is_ascii_lowercase()));
                if whole && icon {
                    found.named.insert(file_name(&name));
                }
            }
        }
    }
}

/// Each icon named in Quill's interface has a drawing, none is listed as drawn
/// nowhere, and none is drawn around the hook that switches the set.
#[test]
fn an_icon_named_in_the_interface_can_be_drawn() {
    let mut code = InCode::default();
    read_code(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui"),
        &mut code,
    );
    // Also those a file calls by a short name for the enum.
    for icon in ["arrow-down-a-z", "bell", "list-clock", "pen-line"] {
        assert!(code.named.contains(icon), "{icon} was not found");
    }
    let icons = icons();
    let blank: Vec<_> = code.named.difference(&icons).collect();
    assert!(
        blank.is_empty(),
        "{blank:?} draw nothing: add them to src/quill_assets.rs"
    );
    for icon in NOT_DRAWN {
        assert!(
            !code.named.contains(*icon),
            "{icon} is drawn: give it a symbol"
        );
    }
    assert!(
        code.bare.is_empty(),
        "write Icon::new(IconName::…) in {:?}, or a style cannot switch the icon",
        code.bare
    );
}

/// How much of each side of its box a drawing leaves free, and that it has one.
fn ink(path: &str) -> [f32; 4] {
    const SIDE: usize = 96;
    let bytes = QuillAssets.load(path).expect("loads").expect(path);
    let options = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_data(&bytes, &options, &resolvers).expect(path);
    assert_eq!((tree.size().width(), tree.size().height()), (24., 24.));
    let whole = tree.root().abs_stroke_bounding_box().expect(path);
    let cut = [
        -whole.left(),
        -whole.top(),
        whole.right() - 24.,
        whole.bottom() - 24.,
    ];
    assert!(cut.iter().all(|cut| *cut < 0.01), "{path} is cut: {cut:?}");
    let mut picture = tiny_skia::Pixmap::new(SIDE as u32, SIDE as u32).expect("a picture");
    let scale = tiny_skia::Transform::from_scale(SIDE as f32 / 24., SIDE as f32 / 24.);
    resvg::render(&tree, scale, &mut picture.as_mut());
    let mut ink = [SIDE, SIDE, 0, 0];
    for (at, pixel) in picture.pixels().iter().enumerate() {
        if pixel.alpha() > 127 {
            let (x, y) = (at % SIDE, at / SIDE);
            ink = [
                ink[0].min(x),
                ink[1].min(y),
                ink[2].max(x + 1),
                ink[3].max(y + 1),
            ];
        }
    }
    assert!(ink[2] > ink[0], "{path} draws nothing");
    ink.map(|edge| edge as f32 * 24. / SIDE as f32)
}

/// Every filled icon can be drawn, fits its box, and is as large as the icon
/// it stands for, around the same middle.
#[test]
fn a_filled_icon_is_as_large_as_todays() {
    for path in paths() {
        let icon = path.replace("icons/filled/", "icons/");
        let (old, new) = (ink(&icon), ink(path));
        let size = |ink: [f32; 4]| (ink[2] - ink[0]).max(ink[3] - ink[1]);
        let ratio = size(new) / size(old);
        assert!((0.8..1.2).contains(&ratio), "{icon}: {ratio} as large");
        for axis in [0, 1] {
            let middle = |ink: [f32; 4]| (ink[axis] + ink[axis + 2]) / 2.;
            let off = middle(new) - middle(old);
            assert!(off.abs() <= 1.6, "{icon}: moved by {off} of 24");
        }
    }
}
