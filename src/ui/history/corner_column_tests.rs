//! The buttons beside the hovered bubble, measured in the drawn window: big
//! enough to hit, whole and in sight, clear of the scrollbar, and held while
//! the pointer is on them. Over the demo; nothing reaches Telegram.

use super::scrollbar_room;
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::history::demo_chat::{A, frames, select};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Entity, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point,
    px, size,
};
use quill::density::Density;
use quill::folder_icons::FolderTabsView;
use quill::glass::Material;
use quill::ids::{ChatId, ChatMessage, MessageId};
use quill::layout_style::LayoutStyle;
use quill::settings::{AppearancePrefs, ThemeChoice};
use std::time::Duration;

const CHANNEL: ChatId = ChatId(13);
/// `ready-post-summary`: a long post with a summary, so with every button.
const POST: i64 = 260;
const LONG: &str = "Enough words to fill the widest bubble there is and go on to a second line, \
    then a third one, whatever the width of the chat they are read in is, so that it wraps";

const SHORT_THEIRS: i64 = 3_001;
const SHORT_OURS: i64 = 3_002;
const LONG_THEIRS: i64 = 3_003;
const LONG_OURS: i64 = 3_004;
const LINE_THEIRS: i64 = 3_005;
const LINE_OURS: i64 = 3_006;
const CODE_THEIRS: i64 = 3_007;
const CODE_OURS: i64 = 3_008;
const RTL_THEIRS: i64 = 3_009;
const LAST_OURS: i64 = 3_010;
const ALL: [i64; 10] = [
    SHORT_THEIRS,
    SHORT_OURS,
    LONG_THEIRS,
    LONG_OURS,
    LINE_THEIRS,
    LINE_OURS,
    CODE_THEIRS,
    CODE_OURS,
    RTL_THEIRS,
    LAST_OURS,
];

fn open(cx: &mut TestAppContext, width: f32) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-post-summary");
    let handle = cx.open_window(size(px(width), px(1100.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let code = format!("let line = \\\"{}\\\";", "wide ".repeat(16));
    app.update(&mut vcx, |app, cx| {
        for id in ALL {
            let (ours, text) = match id {
                SHORT_THEIRS => (false, "ok"),
                SHORT_OURS | LAST_OURS => (true, "ok"),
                LONG_THEIRS => (false, LONG),
                LONG_OURS => (true, LONG),
                // About one full line in a chat of 380.
                LINE_THEIRS => (false, "Just about one line, no more"),
                LINE_OURS => (true, "Just about one line, no more"),
                CODE_THEIRS => (false, code.as_str()),
                CODE_OURS => (true, code.as_str()),
                _ => (false, "שלום לכולם"),
            };
            let entities = match id {
                CODE_THEIRS | CODE_OURS => format!(
                    r#"[{{"@type":"textEntity","offset":0,"length":{},"type":{{"@type":"textEntityTypePre"}}}}]"#,
                    text.replace("\\\"", "\"").len()
                ),
                _ => "[]".to_string(),
            };
            say(app, id, ours, text, &entities);
        }
        cx.notify();
    });
    frames(&mut vcx);
    (app, vcx)
}

fn say(app: &mut QuillApp, id: i64, ours: bool, text: &str, entities: &str) {
    apply(
        app,
        &format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":{ours},"date":1790700000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":{entities}}}}}}}}}"#
        ),
    );
}

fn apply(app: &mut QuillApp, json: &str) {
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
    let session = app.demo_session.as_mut().expect("a session");
    let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
    let owned = quill::telegram::client::copy_and_parse(json, &seq, &sink);
    session.apply(owned.expect("the update is read"));
}

/// A pointer comes to `at` in more than one move: the reaction button may
/// show up under it on the way.
fn point_at(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    for by in [1., 0.] {
        vcx.simulate_mouse_move(at + point(px(by), px(0.)), None, Modifiers::default());
        frames(vcx);
    }
}

/// The buttons a reader sees beside message `id`.
fn buttons(vcx: &mut VisualTestContext, id: i64) -> Vec<Bounds<Pixels>> {
    vcx.update(|window, _| {
        ["summary", "fast-share", "reply", "actions"]
            .iter()
            .filter_map(|name| window.try_find(format!("message-{name}-{id}")))
            .map(|found| found.bounds())
            .collect()
    })
}

/// The rows of the messages in sight, first to last: id, and a point on it.
fn rows(app: &Entity<QuillApp>, vcx: &VisualTestContext) -> Vec<(i64, Point<Pixels>)> {
    app.read_with(vcx, |app, _| {
        let view = app.history.viewport.get().expect("a history").readable;
        // The space under a message belongs to no row.
        let gap = app.shape().message_gap;
        let rows = app.history.hit_rows.borrow();
        rows.iter()
            .filter_map(|(ix, bounds)| {
                let row = app.history.rows.get(*ix)?;
                let first = row.first_message()?;
                if crate::ui::service_row::is_service_row(&first.content) {
                    return None;
                }
                let seen = bounds.intersect(&view);
                // A date over the row is part of it, and one floats in the
                // middle of the history's top: not at the row's lower left.
                let at = point(seen.left() + px(20.), seen.bottom() - px(gap + 8.));
                (seen.size.height > px(gap + 20.)).then_some((first.id.0, at))
            })
            .collect()
    })
}

/// Point at every row in sight and check its buttons; how many were seen.
fn check_rows(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, look: &str) -> usize {
    let mut seen = 0;
    for (id, at) in rows(app, vcx) {
        point_at(vcx, at);
        let all = buttons(vcx, id);
        assert!(!all.is_empty(), "{look}: {id} has none at {at:?}");
        let (view, room) = vcx.update(|_, cx| {
            let view = app.read(cx).history.viewport.get().expect("a history");
            (view, scrollbar_room(cx))
        });
        for (ix, button) in all.iter().enumerate() {
            let here = format!("{look}: {id}, {ix} of {all:?} in {view:?}");
            assert!(button.size.width >= px(28.), "{here}");
            assert!(button.size.height >= px(28.), "{here}");
            assert!(button.left() >= view.readable.left(), "{here}");
            assert!(button.right() <= view.readable.right(), "{here}");
            assert!(button.right() <= view.full.right() - room, "{here}");
            assert!(button.top() >= view.readable.top(), "{here}");
            assert!(button.bottom() <= view.readable.bottom(), "{here}");
            for other in all.iter().skip(ix + 1) {
                assert!(!button.intersects(other), "{here}");
            }
        }
        // The pointer goes to the outer ones and finds them there still.
        for button in all.iter().take(1).chain(all.last()) {
            point_at(vcx, button.center());
            assert_eq!(buttons(vcx, id), all, "{look}: {id} at {button:?}");
        }
        seen += all.len();
    }
    seen
}

fn set(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    change: impl FnOnce(&mut AppearancePrefs),
) {
    app.update(vcx, |app, cx| app.set_appearance(cx, change));
    frames(vcx);
    app.update(vcx, |_, cx| cx.notify());
    frames(vcx);
}

/// Each chat in one look, both bubbles and plain rows.
fn check_look(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, look: &str) {
    for bubbles in [true, false] {
        set(app, vcx, |prefs| prefs.bubbles = bubbles);
        for chat in [A, CHANNEL] {
            select(app, vcx, chat);
            // Floating crosses from chat to chat, and the page takes no
            // pointer until that is over.
            vcx.executor().advance_clock(Duration::from_secs(1));
            frames(vcx);
            let look = format!("{look}, bubbles {bubbles}, chat {}", chat.0);
            assert!(check_rows(app, vcx, &look) > 2, "{look}: rows in sight");
        }
    }
}

/// Every look of a window `width` wide in `layout`.
fn check_window(cx: &mut TestAppContext, layout: LayoutStyle, width: f32, folders: FolderTabsView) {
    let _prefs = own_appearance_prefs(&format!("quill-corner-{layout:?}-{width}"));
    let (app, mut vcx) = open(cx, width);
    let vcx = &mut vcx;
    for (density, material, theme) in [
        (Density::Standard, Material::Solid, ThemeChoice::Light),
        (Density::Compact, Material::Glass, ThemeChoice::Dark),
    ] {
        set(&app, vcx, |prefs| {
            prefs.layout = layout;
            prefs.density = density;
            prefs.material = material;
            prefs.theme = theme;
            prefs.folder_tabs_view = folders;
        });
        let look = format!("{width}, {layout:?}, {density:?}, {material:?}, {theme:?}");
        check_look(&app, vcx, &look);
    }
}

/// A window this narrow draws Classic whatever is chosen.
#[gpui_kit::test]
fn the_buttons_fit_a_narrow_chat(cx: &mut TestAppContext) {
    check_window(cx, LayoutStyle::Classic, 380., FolderTabsView::Top);
}

#[gpui_kit::test]
fn the_buttons_fit_a_medium_classic_window(cx: &mut TestAppContext) {
    check_window(cx, LayoutStyle::Classic, 760., FolderTabsView::Left);
}

#[gpui_kit::test]
fn the_buttons_fit_a_medium_floating_window(cx: &mut TestAppContext) {
    check_window(cx, LayoutStyle::Floating, 760., FolderTabsView::Top);
}

#[gpui_kit::test]
fn the_buttons_fit_a_wide_classic_window(cx: &mut TestAppContext) {
    check_window(cx, LayoutStyle::Classic, 1500., FolderTabsView::Top);
}

#[gpui_kit::test]
fn the_buttons_fit_a_wide_floating_window(cx: &mut TestAppContext) {
    check_window(cx, LayoutStyle::Floating, 1500., FolderTabsView::Left);
}

#[gpui_kit::test]
fn a_long_post_has_its_buttons_in_one_column(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-corner-post");
    let (app, mut vcx) = open(cx, 1100.);
    let vcx = &mut vcx;
    select(&app, vcx, CHANNEL);
    let post = app.read_with(vcx, |app, _| {
        app.history.painted_row_center(MessageId(POST))
    });
    point_at(vcx, post);
    let all = buttons(vcx, POST);
    assert_eq!(all.len(), 4, "summary, share, reply and more: {all:?}");
    for (upper, lower) in all.iter().zip(all.iter().skip(1)) {
        assert_eq!(upper.left(), lower.left(), "{all:?}");
        assert!(upper.bottom() < lower.top(), "{all:?}");
    }
}

/// In a narrow chat a line about as wide as it gets has no room for its
/// buttons side by side: the first lies over the row above, and a click
/// there is still the button's, for the message it belongs to.
#[gpui_kit::test]
fn a_button_over_the_row_above_is_its_own_message_s(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-corner-over");
    let (app, mut vcx) = open(cx, 380.);
    let vcx = &mut vcx;
    select(&app, vcx, A);
    // One of these is that wide, whatever the font's widths.
    app.update(vcx, |app, cx| {
        for words in 10..26 {
            let text = "in ".repeat(words as usize);
            say(app, 3_100 + words, false, text.trim_end(), "[]");
        }
        cx.notify();
    });
    frames(vcx);
    let mut found = None;
    for (id, at) in rows(&app, vcx) {
        point_at(vcx, at);
        let row = app.read_with(vcx, |app, _| app.history.painted_row_center(MessageId(id)));
        let all = buttons(vcx, id);
        let column = all.first().copied().filter(|_| all.len() == 2);
        if let Some(reply) = column.filter(|reply| reply.top() < row.y - px(32.)) {
            found = Some((id, reply));
            break;
        }
    }
    let (id, reply) = found.expect("a line with its buttons over the row above");
    let at = point(reply.center().x, reply.top() + px(3.));
    point_at(vcx, at);
    vcx.simulate_click(at, Modifiers::default());
    frames(vcx);
    app.read_with(vcx, |app, _| {
        let reply = app.chat_ui.reply().expect("a reply started");
        assert_eq!(reply.message_id, MessageId(id));
    });
}

/// One item of an album of photos, or of files.
fn album_item(id: i64, album: i64, ours: bool, photo: bool) -> String {
    let file = format!(
        r#"{{"@type":"file","id":{id},"size":10,"expected_size":10,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"r{id}","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":10}}}}"#
    );
    let content = if photo {
        format!(
            r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{file},"width":320,"height":200,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"has_spoiler":false,"is_secret":false}}"#
        )
    } else {
        format!(
            r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"file-{id}.pdf","mime_type":"application/pdf","document":{file}}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}"#
        )
    };
    format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":{ours},"date":1790700000,"media_album_id":"{album}","content":{content}}}}}"#
    )
}

/// An album's "…" keeps off its reaction button and off the column that
/// opens from it, down to the album's last strip under the chat's top.
#[gpui_kit::test]
fn an_album_s_button_keeps_off_its_reaction_button(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-corner-album");
    let (app, mut vcx) = open(cx, 1100.);
    let vcx = &mut vcx;
    select(&app, vcx, A);
    let albums = [
        (4_001, 9_401, false, true),
        (4_011, 9_402, true, true),
        (4_021, 9_403, false, false),
        (4_031, 9_404, true, false),
    ];
    app.update(vcx, |app, cx| {
        for (first, album, ours, photo) in albums {
            apply(app, &album_item(first, album, ours, photo));
            apply(app, &album_item(first + 1, album, ours, photo));
        }
        for id in 4_100..4_116 {
            say(app, id, false, LONG, "[]");
        }
        cx.notify();
    });
    frames(vcx);
    let wheel = |vcx: &mut VisualTestContext, by: f32| {
        let view = app.read_with(vcx, |app, _| app.history.viewport.get());
        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: view.expect("a history").readable.center(),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        frames(vcx);
    };
    let bubble_of = |album: i64| {
        let bubble = ChatMessage::new(A, MessageId(album));
        crate::ui::vanish::painted_now(bubble).and_then(|painted| painted.1)
    };
    let view_of = |vcx: &VisualTestContext| {
        let view = app.read_with(vcx, |app, _| app.history.viewport.get());
        view.expect("a history").readable
    };
    // The new messages are unread: from the bar over them to the end.
    for _ in 0..4 {
        wheel(vcx, -5_000.);
    }
    // From the last to the first: 45 px of each left under the chat's top.
    for (first, album, ours, _) in albums.into_iter().rev() {
        let mut left = None;
        for _ in 0..40 {
            left = bubble_of(album).map(|b| f32::from(b.bottom() - view_of(vcx).top()));
            match left {
                Some(left) if (left - 45.).abs() < 1. => break,
                Some(left) => wheel(vcx, 45. - left),
                None => wheel(vcx, 500.),
            }
        }
        let bubble = bubble_of(album).expect("the album is drawn");
        let view = view_of(vcx);
        assert!(left.is_some_and(|left| (left - 45.).abs() < 1.), "{left:?}");
        point_at(vcx, point(bubble.center().x, view.top() + px(10.)));
        let all = buttons(vcx, first);
        let [more] = all.as_slice() else {
            panic!("{album}: {all:?}");
        };
        assert!(
            vcx.debug_bounds("hover-reaction").is_some(),
            "{album} has a reaction button"
        );
        let reaction = crate::ui::hover_reaction::resting_box(bubble, view, ours, false);
        let clear = match ours {
            true => more.right() <= reaction.left(),
            false => more.left() >= reaction.right(),
        };
        assert!(clear, "{album}: {more:?} on {reaction:?}");
    }
}
