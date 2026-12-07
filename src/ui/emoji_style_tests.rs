//! The emoji set box in the UI (needs the `demo-capture` feature for
//! gpui-kit's test support): switching to an installed set draws emoji
//! from its sprites, switching back returns to the system font. No
//! network: the pack is a tiny fixture written into the app data root.
use crate::ui::app::QuillApp;
use crate::ui::emoji_sprites;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::emoji_sets_style::catalog::{EmojiSetId, load_current, save_current, set_dir};

/// Tests share one process-wide `safe_app_root`, so serialize tests that
/// read and write `<root>/emoji-sets/`.
static EMOJI_ROOT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn new_app(
    cx: &mut TestAppContext,
) -> (
    std::sync::MutexGuard<'static, ()>,
    Entity<QuillApp>,
    VisualTestContext,
) {
    let guard = EMOJI_ROOT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = quill::scratch::process_dir("quill-emoji-style-ui");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    if let Some(active_root) = quill::settings::safe_app_root() {
        let _ = std::fs::remove_dir_all(set_dir(&active_root, EmojiSetId::Custom));
        let _ = save_current(&active_root, EmojiSetId::System);
    }
    write_fixture_pack();
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (guard, app, vcx)
}

/// A one-sheet "Noto" pack: 😀 in cell 0 (red), 👍🏽 in cell 1 (blue).
fn write_fixture_pack() {
    let root = quill::settings::safe_app_root().unwrap();
    let dir = set_dir(&root, EmojiSetId::Noto);
    std::fs::create_dir_all(&dir).unwrap();
    let config = r#"{"version":1,"cell":16,"columns":2,"rows":1,"sheets":1,"index":{"😀":[0,0],"👍🏽":[0,1]}}"#;
    std::fs::write(dir.join("config.json"), config).unwrap();
    let mut sheet = image::RgbaImage::new(32, 16);
    for (x, _, pixel) in sheet.enumerate_pixels_mut() {
        *pixel = if x < 16 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 255, 255])
        };
    }
    let mut bytes = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
        .encode(&sheet, 32, 16, image::ExtendedColorType::Rgba8)
        .unwrap();
    std::fs::write(dir.join("emoji_0.webp"), bytes).unwrap();
}

#[gpui_kit::test]
fn switching_sets_draws_emoji_from_sprites(cx: &mut TestAppContext) {
    let (_guard, app, mut vcx) = new_app(cx);
    vcx.run_until_parked();
    app.update(&mut vcx, |app, cx| app.open_emoji_set_style(cx));
    vcx.run_until_parked();
    assert_eq!(emoji_sprites::active_set(), EmojiSetId::System);
    assert!(emoji_sprites::pieces("hi 😀").is_none());

    app.update(&mut vcx, |app, cx| {
        app.choose_emoji_set(EmojiSetId::Noto, cx)
    });
    vcx.run_until_parked();
    assert_eq!(emoji_sprites::active_set(), EmojiSetId::Noto);
    let root = quill::settings::safe_app_root().unwrap();
    assert_eq!(load_current(&root), EmojiSetId::Noto);
    // The first ask starts decoding the sheet; once in, the emoji is a
    // picture and the text around it stays text.
    let _ = emoji_sprites::pieces("hi 😀 and 👍🏽!");
    vcx.run_until_parked();
    let pieces = emoji_sprites::pieces("hi 😀 and 👍🏽!").expect("sprites");
    let kinds: Vec<bool> = pieces.iter().map(|p| p.image.is_some()).collect();
    assert_eq!(kinds, [false, true, false, true, false]);
    // Emoji the pack lacks keep the system font.
    assert!(emoji_sprites::pieces("🙂 only").is_none());

    app.update(&mut vcx, |app, cx| {
        app.choose_emoji_set(EmojiSetId::System, cx)
    });
    vcx.run_until_parked();
    assert_eq!(emoji_sprites::active_set(), EmojiSetId::System);
    assert_eq!(load_current(&root), EmojiSetId::System);
    assert!(emoji_sprites::pieces("hi 😀").is_none());
}

/// Sweep 09-X043: any new choice replaces the stage, which stops a download
/// in flight, so a download that lands later cannot switch away from the
/// set the user picked last.
#[gpui_kit::test]
fn a_new_choice_stops_the_download_in_flight(cx: &mut TestAppContext) {
    let (_guard, app, mut vcx) = new_app(cx);
    vcx.run_until_parked();
    let (progress, _worker) = quill::spell_download::Progress::start();
    let held = progress.clone();
    app.update(&mut vcx, |app, cx| {
        let task = cx.spawn(async move |_, _| {});
        app.preferences.emoji_style.stage = super::SetStage::Downloading {
            id: EmojiSetId::Twemoji,
            progress: held,
            task,
        };
        // The set in use is the system font; choosing it again is the
        // choice that leaves the download.
        app.choose_emoji_set(EmojiSetId::System, cx);
    });
    assert!(progress.is_cancelled(), "the download was told to stop");
    app.read_with(&vcx, |app, _| {
        assert!(app.preferences.emoji_style.stage.is_idle());
    });
}

/// Sweep 09-087: a pack that was just installed and does not load is a
/// failure the row shows, and no second download starts; one that loaded
/// before and no longer does is downloaded again.
#[gpui_kit::test]
fn a_fresh_pack_that_does_not_load_fails_instead_of_downloading_again(cx: &mut TestAppContext) {
    let (_guard, app, mut vcx) = new_app(cx);
    vcx.run_until_parked();
    // Twemoji has no files in the fixture root, so it cannot load.
    app.update(&mut vcx, |app, cx| {
        app.preferences
            .emoji_style
            .ready
            .insert(EmojiSetId::Twemoji);
        app.switch_emoji_set(EmojiSetId::Twemoji, true, cx);
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert!(
            matches!(
                &app.preferences.emoji_style.stage,
                super::SetStage::Failed {
                    id: EmojiSetId::Twemoji,
                    ..
                }
            ),
            "the failure stays on the row"
        );
        assert!(
            !app.preferences
                .emoji_style
                .ready
                .contains(&EmojiSetId::Twemoji)
        );
    });
}

fn make_custom_zip(name: &str, emojis: &[(&str, [u8; 4])]) -> Vec<u8> {
    use std::io::Write;

    let cols = emojis.len().max(1) as u32;
    let mut sheet = image::RgbaImage::new(cols * 16, 16);
    let mut index = Vec::new();
    for (i, (emoji, rgba)) in emojis.iter().enumerate() {
        index.push(format!(r#""{emoji}":[0,{i}]"#));
        for y in 0..16 {
            for x in 0..16 {
                sheet.put_pixel(i as u32 * 16 + x, y, image::Rgba(*rgba));
            }
        }
    }
    let mut webp = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .encode(&sheet, cols * 16, 16, image::ExtendedColorType::Rgba8)
        .unwrap();
    let cfg = format!(
        r#"{{"version":1,"name":"{name}","cell":16,"columns":{cols},"rows":1,"sheets":1,"index":{{{}}}}}"#,
        index.join(",")
    );
    let mut out = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("config.json", opts).unwrap();
    zip.write_all(cfg.as_bytes()).unwrap();
    zip.start_file("emoji_0.webp", opts).unwrap();
    zip.write_all(&webp).unwrap();
    zip.finish().unwrap();
    out.into_inner()
}

#[gpui_kit::test]
fn custom_pack_install_replace_and_remove(cx: &mut TestAppContext) {
    let (_guard, app, mut vcx) = new_app(cx);
    vcx.run_until_parked();
    let root = quill::settings::safe_app_root().unwrap();

    // Install a custom pack from file and switch to it.
    let zip1 = make_custom_zip(
        "My Custom Pack",
        &[
            ("😃", [255, 180, 0, 255]),
            ("😉", [0, 200, 100, 255]),
            ("😀", [255, 0, 0, 255]),
        ],
    );
    let file1 = root.join("pack1.zip");
    std::fs::write(&file1, zip1).unwrap();
    assert_eq!(
        quill::emoji_sets_style::download::install_file(&root, &file1),
        Ok(EmojiSetId::Custom)
    );
    app.update(&mut vcx, |app, cx| {
        app.preferences.emoji_style.ready.insert(EmojiSetId::Custom);
        app.switch_emoji_set(EmojiSetId::Custom, true, cx);
    });
    vcx.run_until_parked();
    assert_eq!(emoji_sprites::active_set(), EmojiSetId::Custom);
    assert_eq!(load_current(&root), EmojiSetId::Custom);
    app.read_with(&vcx, |app, _| {
        assert_eq!(
            app.preferences.emoji_style.custom_name.as_deref(),
            Some("My Custom Pack")
        );
        let preview = app
            .preferences
            .emoji_style
            .custom_preview
            .as_ref()
            .expect("custom preview decoded");
        assert_eq!(preview.len(), 4);
        assert!(preview[0].is_some());
        assert!(preview[1].is_some());
        assert!(preview[2].is_none());
    });
    let _ = emoji_sprites::pieces("hi 😀");
    vcx.run_until_parked();
    assert!(emoji_sprites::pieces("hi 😀").is_some());

    // Replacing the custom pack while Custom is already active reloads the atlas.
    let zip2 = make_custom_zip("Replaced Pack", &[("🚀", [0, 120, 255, 255])]);
    let file2 = root.join("pack2.zip");
    std::fs::write(&file2, zip2).unwrap();
    assert_eq!(
        quill::emoji_sets_style::download::install_file(&root, &file2),
        Ok(EmojiSetId::Custom)
    );
    app.update(&mut vcx, |app, cx| {
        app.switch_emoji_set(EmojiSetId::Custom, true, cx);
    });
    vcx.run_until_parked();
    app.read_with(&vcx, |app, _| {
        assert_eq!(
            app.preferences.emoji_style.custom_name.as_deref(),
            Some("Replaced Pack")
        );
    });
    let _ = emoji_sprites::pieces("go 🚀");
    vcx.run_until_parked();
    assert!(emoji_sprites::pieces("go 🚀").is_some());
    assert!(emoji_sprites::pieces("hi 😀").is_none());

    // Removing the custom pack reverts cleanly to System.
    app.update(&mut vcx, |app, cx| {
        app.remove_custom_emoji_set(cx);
    });
    vcx.run_until_parked();
    assert_eq!(emoji_sprites::active_set(), EmojiSetId::System);
    assert_eq!(load_current(&root), EmojiSetId::System);
    assert!(!set_dir(&root, EmojiSetId::Custom).exists());
    app.read_with(&vcx, |app, _| {
        assert!(
            !app.preferences
                .emoji_style
                .ready
                .contains(&EmojiSetId::Custom)
        );
        assert!(app.preferences.emoji_style.custom_name.is_none());
        assert!(app.preferences.emoji_style.custom_preview.is_none());
    });
}
