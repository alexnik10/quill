//! The chosen emoji set outside message text (#1758): the field, the header,
//! the pinned bar, folder names and right-to-left names. Every test reads
//! where the drawn frame painted the set's picture.
use crate::ui::app::QuillApp;
use crate::ui::bind_keys;
use crate::ui::emoji_sprites;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::component::input::TextareaState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Context, Entity, EntityInputHandler, Focusable, ImageId, IntoElement,
    ParentElement, Pixels, Point, Render, Styled, TestAppContext, VisualTestContext, Window, div,
    px, size,
};
use quill::emoji_sets_style::catalog::EmojiSetId;
use quill::emoji_sets_style::pack::SpritePack;
use quill::folder_icons::{FolderTabsMode, FolderTabsView};
use quill::ids::FileId;
use quill::telegram::envelope::{StickerFormat, StickerItem};
use std::path::PathBuf;
use std::sync::Arc;

const GRIN: &str = "😀";

/// A one-sheet pack with 😀, 👍🏽, ⭐ and a family.
fn fixture() -> (PathBuf, Arc<SpritePack>) {
    let dir = quill::scratch::process_dir("quill-emoji-everywhere")
        .join(format!("{:?}", std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = r#"{"version":1,"cell":16,"columns":4,"rows":1,"sheets":1,"index":{"😀":[0,0],"👍🏽":[0,1],"⭐":[0,2],"👨‍👩‍👧":[0,3]}}"#;
    let mut sheet = image::RgbaImage::new(64, 16);
    for (x, _, pixel) in sheet.enumerate_pixels_mut() {
        *pixel = image::Rgba([255, (x / 16 * 60) as u8, 0, 255]);
    }
    let mut bytes = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
        .encode(&sheet, 64, 16, image::ExtendedColorType::Rgba8)
        .unwrap();
    std::fs::write(dir.join("emoji_0.webp"), bytes).unwrap();
    (dir, Arc::new(SpritePack::parse(config.as_bytes()).unwrap()))
}

fn open(cx: &mut TestAppContext, demo: &str) -> (Entity<QuillApp>, VisualTestContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-emoji-everywhere"));
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named(demo);
    let handle = cx.open_window(size(px(1100.), px(760.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
        vcx.run_until_parked();
    }
}

fn use_set(vcx: &mut VisualTestContext, on: bool) {
    vcx.update(|window, cx| {
        let set = on.then(|| {
            let (dir, pack) = fixture();
            (EmojiSetId::Noto, dir, pack)
        });
        emoji_sprites::install(set, cx);
        window.refresh();
    });
    frames(vcx);
}

/// The images the drawn frame painted inside `region`.
fn images_in(window: &Window, region: &'static str) -> Vec<ImageId> {
    let bounds = window.find(region).bounds();
    window
        .painted_images_at()
        .into_iter()
        .filter(|(_, at)| bounds.contains(&at.center()))
        .map(|(image, _)| image)
        .collect()
}

/// How often the set's picture of `emoji` is painted inside `region`.
fn pictures(vcx: &mut VisualTestContext, region: &'static str, emoji: &str) -> usize {
    frames(vcx);
    let Some(id) = emoji_sprites::sprite(emoji).map(|image| image.id) else {
        return 0;
    };
    // The ask above may have started the decode.
    frames(vcx);
    let debug = vcx.debug_bounds(region);
    vcx.update(|window, _| {
        let bounds = debug.unwrap_or_else(|| window.find(region).bounds());
        window
            .painted_images_at()
            .into_iter()
            .filter(|(image, at)| *image == id && bounds.contains(&at.center()))
            .count()
    })
}

fn composer(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Entity<TextareaState> {
    app.read_with(vcx, |app, _| app.composer.clone())
}

fn type_into(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, text: &str) {
    let field = composer(app, vcx);
    let text = text.to_string();
    vcx.update(|window, cx| {
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        field.update(cx, |field, cx| field.set_value(text, window, cx));
    });
    frames(vcx);
}

/// One update from the server, applied as the app does.
fn update(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, json: &str) {
    app.update(vcx, |app, cx| {
        let sink: Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let session = app.demo_session.as_mut().expect("a session");
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let owned = quill::telegram::client::copy_and_parse(json, &seq, &sink).expect("read");
        session.apply(owned);
        cx.notify();
    });
    frames(vcx);
}

fn rename_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, title: &str) {
    update(
        app,
        vcx,
        &format!(r#"{{"@type":"updateChatTitle","chat_id":11,"title":"{title}"}}"#),
    );
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(quill::ids::ChatId(11));
        }
        cx.notify();
    });
    frames(vcx);
}

#[gpui_kit::test]
fn the_message_field_draws_the_set_and_keeps_the_text(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats-composer");
    let vcx = &mut vcx;
    let draft = "a 😀 b 👍🏽";
    type_into(&app, vcx, draft);
    use_set(vcx, true);
    assert_eq!(pictures(vcx, "composer-input-row", GRIN), 1);
    assert_eq!(pictures(vcx, "composer-input-row", "👍🏽"), 1);

    // The arrows step over an emoji, skin tone and all.
    let field = composer(&app, vcx);
    let end = draft.len();
    let caret = |vcx: &mut VisualTestContext| field.read_with(vcx, |f, _| f.selected_range());
    vcx.simulate_keystrokes("ctrl-end cmd-down");
    assert_eq!(caret(vcx), end..end);
    vcx.simulate_keystrokes("left");
    let before = end - "👍🏽".len();
    assert_eq!(caret(vcx), before..before);
    vcx.simulate_keystrokes("shift-right");
    assert_eq!(caret(vcx), before..end);

    // Copy, delete, paste and undo see the characters.
    let cmd = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    vcx.simulate_keystrokes(&format!("{cmd}-c"));
    assert_eq!(
        vcx.read_from_clipboard().and_then(|item| item.text()),
        Some("👍🏽".to_string())
    );
    vcx.simulate_keystrokes("backspace");
    assert_eq!(field.read_with(vcx, |f, _| f.value()), "a 😀 b ");
    vcx.dispatch_action(gpui_kit::component::input::Paste);
    frames(vcx);
    frames(vcx);
    assert_eq!(field.read_with(vcx, |f, _| f.value()), draft);
    vcx.simulate_keystrokes(&format!("{cmd}-z"));
    assert_eq!(field.read_with(vcx, |f, _| f.value()), "a 😀 b ");
    vcx.dispatch_action(gpui_kit::component::input::Redo);
    frames(vcx);

    // An input method composing next to an emoji.
    vcx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "に😀", None, window, cx);
        });
    });
    assert_eq!(pictures(vcx, "composer-input-row", GRIN), 2);
    vcx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "", window, cx)
        });
    });

    // What is sent is the text, and switching the set leaves the draft.
    assert_eq!(app.read_with(vcx, |app, cx| app.composer_markup(cx)), draft);
    use_set(vcx, false);
    assert!(emoji_sprites::sprite(GRIN).is_none());
    assert_eq!(field.read_with(vcx, |f, _| f.value()), draft);
    use_set(vcx, true);
    assert_eq!(pictures(vcx, "composer-input-row", GRIN), 1);
}

#[gpui_kit::test]
fn the_header_draws_the_set(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats");
    let vcx = &mut vcx;
    use_set(vcx, true);
    rename_chat(&app, vcx, "Zed 😀");
    assert_eq!(pictures(vcx, "conversation-header", GRIN), 1);
}

#[gpui_kit::test]
fn a_right_to_left_name_draws_the_set(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats");
    let vcx = &mut vcx;
    use_set(vcx, true);
    rename_chat(&app, vcx, "שלום 😀");
    assert_eq!(pictures(vcx, "conversation-header", GRIN), 1);
    assert!(pictures(vcx, "chat-list-rows", GRIN) >= 1);
}

#[gpui_kit::test]
fn an_elided_or_missing_emoji_paints_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats");
    let vcx = &mut vcx;
    use_set(vcx, true);
    rename_chat(&app, vcx, &format!("{} 😀", "long name ".repeat(40)));
    assert_eq!(pictures(vcx, "conversation-header", GRIN), 0);
    // An emoji the pack lacks keeps the system glyph; its neighbour does not.
    rename_chat(&app, vcx, "🙂 and 😀");
    assert_eq!(pictures(vcx, "conversation-header", GRIN), 1);
    assert!(emoji_sprites::sprite("🙂").is_none());
}

#[gpui_kit::test]
fn a_sheet_that_lands_later_redraws(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats-composer");
    let vcx = &mut vcx;
    type_into(&app, vcx, GRIN);
    vcx.update(|window, cx| {
        let (dir, pack) = fixture();
        emoji_sprites::install(Some((EmojiSetId::Noto, dir, pack)), cx);
        window.refresh();
        // The first frame asks for the sheet and draws the system glyph: the
        // field holds no picture at all.
        window.render_frame(cx);
        assert_eq!(images_in(window, "composer-input-row"), []);
    });
    // Nothing else redraws: the landed sheet does.
    vcx.run_until_parked();
    let id = emoji_sprites::sprite(GRIN).expect("decoded").id;
    vcx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(images_in(window, "composer-input-row"), [id]);
    });
}

#[gpui_kit::test]
fn the_pinned_bar_draws_the_set(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-pin");
    let vcx = &mut vcx;
    use_set(vcx, true);
    let pinned = app.read_with(vcx, |app, _| {
        let session = app.demo_session.as_ref().expect("a session");
        let message = session
            .open_chat_pinned_message()
            .expect("a pinned message");
        (message.chat_id.0, message.id.0)
    });
    let (chat, message) = pinned;
    update(
        &app,
        vcx,
        &format!(
            r#"{{"@type":"updateMessageContent","chat_id":{chat},"message_id":{message},"new_content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"pinned 😀","entities":[]}}}}}}"#
        ),
    );
    assert_eq!(pictures(vcx, "pinned-message-bar", GRIN), 1);
}

#[gpui_kit::test]
fn folder_names_draw_the_set(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-emoji-folder-prefs");
    let (app, mut vcx) = open(cx, "ready-folder-tabs");
    let vcx = &mut vcx;
    use_set(vcx, true);
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("a session");
        for folder in session.chat_list.chat_folders.iter_mut().take(1) {
            folder.name = "Fun 😀".into();
        }
        cx.notify();
    });
    for (view, region) in [
        (FolderTabsView::Top, "folder-tabs-row"),
        (FolderTabsView::Left, "folder-rail"),
    ] {
        app.update(vcx, |app, cx| {
            app.set_appearance(cx, |appearance| {
                appearance.folder_tabs_view = view;
                appearance.folder_tabs_mode = FolderTabsMode::ALL
                    .into_iter()
                    .find(|mode| mode.resolved(view) == (true, true))
                    .expect("pictures with names");
            });
        });
        assert_eq!(pictures(vcx, region, GRIN), 1, "{region}");
    }
}

/// A message whose only text is a spoiler with an emoji in it, above a newer
/// one so the chat list does not preview it.
fn spoiler(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    for (id, text, entities) in [
        (
            9001,
            "secret 😀",
            r#"{"@type":"textEntity","offset":0,"length":9,"type":{"@type":"textEntityTypeSpoiler"}}"#,
        ),
        (9002, "after", ""),
    ] {
        update(
            app,
            vcx,
            &format!(
                r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":false,"date":1790650000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[{entities}]}}}}}}}}"#
            ),
        );
    }
}

#[gpui_kit::test]
fn a_covered_spoiler_paints_no_picture(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats");
    let vcx = &mut vcx;
    rename_chat(&app, vcx, "Zed");
    use_set(vcx, true);
    spoiler(&app, vcx);
    assert_eq!(pictures(vcx, "conversation-slot", GRIN), 0);
    app.update(vcx, |app, cx| {
        app.message_ui.revealed.reveal_spoiler((11, 9001, 0, false));
        cx.notify();
    });
    assert_eq!(pictures(vcx, "conversation-slot", GRIN), 1);
}

#[gpui_kit::test]
fn a_custom_emoji_in_the_field_keeps_its_own_picture(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats-composer");
    let vcx = &mut vcx;
    use_set(vcx, true);
    type_into(&app, vcx, "");
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.insert_composer_custom_emoji(GRIN, 4242, window, cx)
        });
    });
    let grin = |vcx: &mut VisualTestContext| pictures(vcx, "composer-input-row", GRIN);
    // Not loaded yet: the fallback emoji, once, from the set.
    assert_eq!(grin(vcx), 1);
    let id = emoji_sprites::sprite(GRIN).expect("decoded").id;
    vcx.update(|window, _| assert_eq!(images_in(window, "composer-input-row"), [id]));

    // Loaded: its own picture alone, nothing of the set under or over it.
    let path = crate::ui::demo::demo_thumb_png_path();
    update(
        &app,
        vcx,
        &format!(
            r#"{{"@type":"updateFile","file":{}}}"#,
            crate::ui::demo::demo_file_json(7_301, &path, true)
        ),
    );
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("a session");
        session.stickers.emoji.custom_emoji_stickers.update(|list| {
            list.push(StickerItem {
                custom_emoji_id: Some(4242),
                id: 4242,
                set_id: 1,
                emoji: GRIN.into(),
                width: 100,
                height: 100,
                format: StickerFormat::Webp,
                file_id: FileId(7_301),
                thumb_file_id: None,
                thumb_width: 0,
                thumb_height: 0,
                premium: None,
            });
        });
        cx.notify();
    });
    assert_eq!(grin(vcx), 0);
    vcx.update(|window, _| assert_eq!(images_in(window, "composer-input-row").len(), 1));
}

#[gpui_kit::test]
fn a_line_of_many_emoji_places_each(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats-composer");
    let vcx = &mut vcx;
    use_set(vcx, true);
    type_into(&app, vcx, &"😀 ".repeat(12));
    assert_eq!(pictures(vcx, "composer-input-row", GRIN), 12);
    let id = emoji_sprites::sprite(GRIN).expect("decoded").id;
    let lefts: Vec<_> = vcx.update(|window, _| {
        window
            .painted_images_at()
            .into_iter()
            .filter(|(image, _)| *image == id)
            .map(|(_, at)| at.origin.x)
            .collect()
    });
    // Evenly spaced, left to right.
    let step = lefts[1] - lefts[0];
    assert!(step > px(0.), "{lefts:?}");
    for pair in lefts.windows(2) {
        assert!((pair[1] - pair[0] - step).abs() < px(0.5), "{lefts:?}");
    }
}

/// One text in a box of its own, to see where its picture lands.
struct Line {
    text: &'static str,
    width: f32,
}

impl Render for Line {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(self.width))
            .text_size(px(FONT))
            .line_height(px(LINE))
            .child(self.text)
    }
}

const FONT: f32 = 20.;
const LINE: f32 = 30.;
/// The test text system's advances: 0.6 em per glyph, twice that for a
/// character of two UTF-16 units, which it also takes for a colour emoji.
const NARROW: f32 = 0.6 * FONT;
const WIDE: f32 = 1.2 * FONT;

/// Where `text` in a `width` box paints its emoji glyphs with the system set,
/// and its pictures of `emoji` with the fixture set.
fn placed(
    cx: &mut TestAppContext,
    text: &'static str,
    width: f32,
    emoji: &str,
) -> (Vec<Point<Pixels>>, Vec<Bounds<Pixels>>) {
    cx.update(gpui_kit::init);
    let (_, vcx) = cx.add_window_view(move |_, _| Line { text, width });
    frames(vcx);
    let glyphs = vcx.update(|window, _| window.painted_emoji_at());
    use_set(vcx, true);
    let _ = emoji_sprites::sprite(emoji);
    frames(vcx);
    let id = emoji_sprites::sprite(emoji).expect("decoded").id;
    let pictures = vcx.update(|window, _| {
        assert_eq!(window.painted_emoji_at(), [], "no glyph under a picture");
        window
            .painted_images_at()
            .into_iter()
            .filter(|(image, _)| *image == id)
            .map(|(_, at)| at)
            .collect()
    });
    use_set(vcx, false);
    (glyphs, pictures)
}

#[track_caller]
fn near(actual: Pixels, expected: f32) {
    assert!(
        (actual - px(expected)).abs() < px(0.1),
        "{actual:?} is not {expected}"
    );
}

#[gpui_kit::test]
fn a_right_to_left_line_places_the_picture_in_the_glyph_s_room(cx: &mut TestAppContext) {
    let (glyphs, pictures) = placed(cx, "שלום 😀", 300., GRIN);
    assert_eq!((glyphs.len(), pictures.len()), (1, 1));
    // The emoji reads last, so it is painted first from the left.
    near(glyphs[0].x, 0.);
    near(pictures[0].center().x, WIDE / 2.);
    near(pictures[0].center().y, LINE / 2.);
    near(pictures[0].size.width, 1.1 * FONT);
}

#[gpui_kit::test]
fn a_wrapped_line_places_the_picture_on_its_row(cx: &mut TestAppContext) {
    let (glyphs, pictures) = placed(cx, "mmmm mmmm 😀", 100., GRIN);
    assert_eq!((glyphs.len(), pictures.len()), (1, 1));
    assert!(glyphs[0].y > px(LINE), "on the second row: {glyphs:?}");
    near(pictures[0].center().x, f32::from(glyphs[0].x) + WIDE / 2.);
    near(pictures[0].center().y, LINE * 1.5);
}

#[gpui_kit::test]
fn an_emoji_of_several_glyphs_gets_one_picture_over_them_all(cx: &mut TestAppContext) {
    // The test text system shapes the family as three emoji and two joiners.
    let (glyphs, pictures) = placed(cx, "a 👨‍👩‍👧 b", 300., "👨‍👩‍👧");
    assert_eq!((glyphs.len(), pictures.len()), (3, 1));
    let room = 3. * WIDE + 2. * NARROW;
    near(glyphs[0].x, 2. * NARROW);
    near(pictures[0].center().x, 2. * NARROW + room / 2.);
    near(pictures[0].size.width, 1.1 * FONT);
}

#[gpui_kit::test]
fn a_picture_is_no_wider_than_a_narrow_room(cx: &mut TestAppContext) {
    // ⭐ is one UTF-16 unit, so the test text system gives it a text glyph's
    // room, narrower than the picture's usual 1.1 em.
    let (_, pictures) = placed(cx, "a⭐b", 300., "⭐");
    assert_eq!(pictures.len(), 1);
    near(pictures[0].size.width, NARROW);
    near(pictures[0].left(), NARROW);
    near(pictures[0].center().y, LINE / 2.);
}

fn reveal(app: &Entity<QuillApp>, cx: &mut gpui_kit::App) {
    app.update(cx, |app, cx| {
        app.message_ui.revealed.reveal_spoiler((11, 9001, 0, false));
        cx.notify();
    });
}

#[gpui_kit::test]
fn a_covered_spoiler_paints_no_system_emoji(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats");
    let vcx = &mut vcx;
    rename_chat(&app, vcx, "Zed");
    spoiler(&app, vcx);
    vcx.update(|window, _| assert_eq!(window.painted_emoji_at().len(), 0));
    vcx.update(|_, cx| reveal(&app, cx));
    frames(vcx);
    vcx.update(|window, _| assert_eq!(window.painted_emoji_at().len(), 1));
}

#[gpui_kit::test]
fn a_covered_spoiler_shows_nothing_while_the_sheet_loads(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats");
    let vcx = &mut vcx;
    rename_chat(&app, vcx, "Zed");
    spoiler(&app, vcx);
    // Nothing is parked from here on, so the sheet never lands.
    vcx.update(|window, cx| {
        let (dir, pack) = fixture();
        emoji_sprites::install(Some((EmojiSetId::Noto, dir, pack)), cx);
        window.refresh();
        window.render_frame(cx);
        assert_eq!(window.painted_emoji_at().len(), 0);
        reveal(&app, cx);
        window.render_frame(cx);
        assert_eq!(window.painted_emoji_at().len(), 1);
    });
}

#[gpui_kit::test]
fn an_emoji_in_code_draws_the_set(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx, "ready-chats");
    let vcx = &mut vcx;
    rename_chat(&app, vcx, "Zed");
    use_set(vcx, true);
    for (id, kind) in [(9003, "textEntityTypeCode"), (9004, "textEntityTypePre")] {
        update(
            &app,
            vcx,
            &format!(
                r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":false,"date":1790650000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"run 😀","entities":[{{"@type":"textEntity","offset":0,"length":6,"type":{{"@type":"{kind}"}}}}]}}}}}}}}"#
            ),
        );
    }
    // A newer message, so the chat list previews neither.
    spoiler(&app, vcx);
    assert_eq!(pictures(vcx, "conversation-slot", GRIN), 2);
}
