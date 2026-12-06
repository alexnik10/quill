use super::*;
use crate::ids::AccountKey;
use crate::settings::{
    AccountPaths, AppearancePrefs, load_appearance_prefs, save_appearance_prefs,
};

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quill-app-icon-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn temp_paths(name: &str) -> (std::path::PathBuf, AccountPaths) {
    let dir = temp_dir(name);
    let paths = AccountPaths::for_root(&dir, &AccountKey::primary());
    (dir, paths)
}

const A_NAME: &str = "custom-0123456789abcdef.png";

/// Every icon, Custom with its file included, survives a save and a load
/// through the real prefs file, so the choice holds across a restart.
#[test]
fn each_icon_survives_a_restart() {
    let (dir, paths) = temp_paths("roundtrip");
    for icon in AppIcon::BUILT_IN.into_iter().chain([AppIcon::Custom]) {
        let prefs = AppearancePrefs {
            app_icon: icon,
            app_icon_custom: A_NAME.into(),
            ..AppearancePrefs::default()
        };
        save_appearance_prefs(&paths, &prefs);
        let loaded = load_appearance_prefs(&paths);
        assert_eq!(loaded.app_icon, icon, "{icon:?}");
        assert_eq!(loaded.app_icon_custom, A_NAME);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file written before the choice existed loads as Classic.
#[test]
fn a_file_without_the_choice_loads_classic() {
    let old: AppearancePrefs = serde_json::from_str(r#"{"font_size_px":16}"#).unwrap();
    assert_eq!(old.app_icon, AppIcon::Classic);
    assert_eq!(old.app_icon_custom, "");
    assert_eq!(old.font_size_px, 16);
    assert_eq!(AppearancePrefs::default().app_icon, AppIcon::Classic);
}

/// An icon a newer build wrote (or a hand-edited value) loads as Classic
/// and keeps every other appearance choice.
#[test]
fn an_unknown_icon_loads_classic_and_keeps_the_rest() {
    for stored in [r#""aurora""#, "42", "null", r#"{"id":"mint"}"#] {
        let json = format!(r#"{{"app_icon":{stored},"font_size_px":17,"layout":"floating"}}"#);
        let prefs: AppearancePrefs = serde_json::from_str(&json).unwrap();
        assert_eq!(prefs.app_icon, AppIcon::Classic, "{stored}");
        assert_eq!(prefs.font_size_px, 17);
        assert_eq!(prefs.layout, crate::layout_style::LayoutStyle::Floating);
    }
    let (dir, paths) = temp_paths("unknown");
    std::fs::create_dir_all(&paths.root).unwrap();
    std::fs::write(
        paths.root.join("appearance_prefs.json"),
        br#"{"app_icon":"aurora","font_size_px":18}"#,
    )
    .unwrap();
    let loaded = load_appearance_prefs(&paths);
    assert_eq!(
        (loaded.app_icon, loaded.font_size_px),
        (AppIcon::Classic, 18)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A hand-edited custom file name that is not one the import writes (a
/// path out of the folder) is dropped on load.
#[test]
fn a_custom_name_that_is_a_path_is_dropped_on_load() {
    let (dir, paths) = temp_paths("traversal");
    std::fs::create_dir_all(&paths.root).unwrap();
    for bad in [
        "../../secret.png",
        "custom-0123456789abcdef.png/../x",
        "C:\\\\x.png",
        "custom-xyz.png",
    ] {
        let json = serde_json::json!({ "app_icon": "custom", "app_icon_custom": bad });
        std::fs::write(paths.root.join("appearance_prefs.json"), json.to_string()).unwrap();
        let loaded = load_appearance_prefs(&paths);
        assert_eq!(loaded.app_icon_custom, "", "{bad}");
        assert_eq!(loaded.app_icon, AppIcon::Custom);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stored_names_parse_back() {
    for icon in AppIcon::BUILT_IN.into_iter().chain([AppIcon::Custom]) {
        assert_eq!(AppIcon::parse(icon.id()), Some(icon));
        let json = serde_json::to_string(&icon).unwrap();
        assert_eq!(json, format!("\"{}\"", icon.id()));
    }
    assert_eq!(AppIcon::parse("  Sunset "), Some(AppIcon::Sunset));
    assert_eq!(AppIcon::parse("aurora"), None);
}

/// Every shipped tile's asset path resolves to that icon's picture.
#[test]
fn tile_assets_resolve() {
    for icon in AppIcon::BUILT_IN {
        let path = icon.asset_path().unwrap();
        assert_eq!(asset(path), icon.png(), "{icon:?}");
        assert!(icon.png().is_some());
    }
    assert_eq!(AppIcon::Custom.asset_path(), None);
    assert_eq!(asset("app-icons/aurora.png"), None);
    assert_eq!(asset("icons/x.svg"), None);
}

#[test]
fn custom_file_names_are_only_what_the_import_writes() {
    assert!(custom::is_file_name(A_NAME));
    let made = custom::file_name(b"png bytes");
    assert!(custom::is_file_name(&made), "{made}");
    assert_eq!(made, custom::file_name(b"png bytes"), "stable");
    assert_ne!(made, custom::file_name(b"other bytes"));
    for bad in [
        "",
        "custom-.png",
        "custom-0123456789abcdeg.png",
        "x/custom-0123456789abcdef.png",
    ] {
        assert!(!custom::is_file_name(bad), "{bad}");
    }
    let root = std::path::Path::new("root");
    assert_eq!(custom::path(root, "../x.png"), None);
    assert_eq!(
        custom::path(root, A_NAME),
        Some(root.join(custom::FOLDER).join(A_NAME))
    );
}

/// A custom choice whose picture is unset or gone shows Classic.
#[test]
fn a_custom_choice_without_its_picture_shows_classic() {
    let dir = temp_dir("missing");
    assert_eq!(
        Artwork::of(AppIcon::Custom, None),
        Artwork::Shipped(AppIcon::Classic)
    );
    assert_eq!(
        Artwork::of(AppIcon::Custom, Some(&dir.join(A_NAME))),
        Artwork::Shipped(AppIcon::Classic)
    );
    assert_eq!(
        Artwork::of(AppIcon::Mint, Some(&dir.join(A_NAME))),
        Artwork::Shipped(AppIcon::Mint)
    );
}

#[test]
fn remove_others_keeps_only_the_current_picture() {
    let dir = temp_dir("cleanup");
    std::fs::create_dir_all(&dir).unwrap();
    let old = "custom-aaaaaaaaaaaaaaaa.png";
    let partial = "custom-bbbbbbbbbbbbbbbb.png.partial";
    for name in [A_NAME, old, partial, "unrelated.txt"] {
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    custom::remove_others(&dir, A_NAME);
    assert!(dir.join(A_NAME).exists());
    assert!(!dir.join(old).exists());
    assert!(!dir.join(partial).exists());
    assert!(dir.join("unrelated.txt").exists(), "only our files go");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The shipped pictures decode at the sizes the platforms are given.
#[cfg(feature = "ui")]
#[test]
fn the_pictures_decode_at_their_sizes() {
    let size = |png: &[u8]| {
        image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .map(|image| (image.width(), image.height()))
            .ok()
    };
    for icon in AppIcon::BUILT_IN {
        assert_eq!(size(icon.png().unwrap()), Some((256, 256)), "{icon:?}");
        if let Some(png) = icon.macos_png() {
            assert_eq!(size(png), Some((512, 512)), "{icon:?} macOS");
        }
        let small = Artwork::Shipped(icon).rgba(16).unwrap();
        assert_eq!((small.width(), small.height()), (16, 16));
    }
    assert_eq!(
        AppIcon::Classic.macos_png(),
        None,
        "Classic is the bundle icon"
    );
}

/// Any picture becomes a square PNG of the stored size from its centre,
/// and the import stores it under its content name.
#[cfg(feature = "ui")]
#[test]
fn an_imported_picture_is_squared_and_stored() {
    // 300x100: red on the left and right thirds, blue in the middle.
    let wide = image::RgbaImage::from_fn(300, 100, |x, _| {
        if (100..200).contains(&x) {
            image::Rgba([0, 0, 255, 255])
        } else {
            image::Rgba([255, 0, 0, 255])
        }
    });
    let dir = temp_dir("import");
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("wide.jpg.png");
    wide.save_with_format(&source, image::ImageFormat::Png)
        .unwrap();

    let folder = dir.join(custom::FOLDER);
    let name = custom::import(&folder, &source).unwrap();
    assert!(custom::is_file_name(&name));
    let stored = std::fs::read(folder.join(&name)).unwrap();
    assert_eq!(custom::file_name(&stored), name);
    let picture = image::load_from_memory(&stored).unwrap().into_rgba8();
    assert_eq!(
        (picture.width(), picture.height()),
        (custom::SIDE, custom::SIDE)
    );
    let centre = picture.get_pixel(custom::SIDE / 2, custom::SIDE / 2).0;
    assert_eq!(centre, [0, 0, 255, 255], "the middle square is kept");
    assert_eq!(
        Artwork::of(AppIcon::Custom, Some(&folder.join(&name))),
        Artwork::Custom(stored)
    );

    std::fs::write(dir.join("notes.txt"), b"not a picture").unwrap();
    assert_eq!(
        custom::import(&folder, &dir.join("notes.txt")),
        Err(custom::ImportError::NotAPicture)
    );
    assert_eq!(
        custom::import(&folder, &dir.join("missing.png")),
        Err(custom::ImportError::Read)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The tray takes only a picture of its own size; a wrong one leaves the
/// tray as it was.
#[test]
fn the_tray_refuses_a_picture_of_the_wrong_size() {
    let before = crate::tray::color_icon::revision();
    assert!(!crate::tray::color_icon::set(Some(vec![0; 12])));
    assert_eq!(crate::tray::color_icon::revision(), before);
}

/// A tray icon a newer build wrote loads as Classic; a file without one too.
#[test]
fn the_tray_choice_loads_like_the_app_icon() {
    let prefs: AppearancePrefs =
        serde_json::from_str(r#"{"tray_icon":"violet","app_icon":"mint"}"#).unwrap();
    assert_eq!(
        (prefs.tray_icon, prefs.app_icon),
        (AppIcon::Violet, AppIcon::Mint)
    );
    let unknown: AppearancePrefs = serde_json::from_str(r#"{"tray_icon":"aurora"}"#).unwrap();
    assert_eq!(unknown.tray_icon, AppIcon::Classic);
    assert_eq!(AppearancePrefs::default().tray_icon, AppIcon::Classic);
}

#[cfg(feature = "ui")]
#[test]
fn reimporting_the_same_picture_is_idempotent() {
    let dir = temp_dir("reimport");
    std::fs::create_dir_all(&dir).unwrap();
    let img = image::RgbaImage::from_pixel(32, 32, image::Rgba([40, 120, 200, 255]));
    let source = dir.join("pic.png");
    img.save_with_format(&source, image::ImageFormat::Png)
        .unwrap();
    let folder = dir.join(custom::FOLDER);
    let first = custom::import(&folder, &source).unwrap();
    let second = custom::import(&folder, &source).unwrap();
    assert_eq!(first, second);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "ui")]
#[test]
fn square_png_rejects_oversized_dimensions() {
    let mut png = Vec::new();
    let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 4]));
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    // Rewrite IHDR width & height (bytes 16..24) to 20000x20000 and fix IHDR CRC.
    assert!(png.len() > 33);
    let huge = 20_000u32.to_be_bytes();
    png[16..20].copy_from_slice(&huge);
    png[20..24].copy_from_slice(&huge);
    let crc = flate2::Crc::new();
    let mut hasher = crc;
    hasher.update(&png[12..29]);
    png[29..33].copy_from_slice(&hasher.sum().to_be_bytes());
    assert_eq!(custom::square_png(&png), Err(custom::ImportError::TooLarge));
}
