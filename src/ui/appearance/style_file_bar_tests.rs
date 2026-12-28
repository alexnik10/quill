//! What a style file sets in the bars around a chat and in the folders,
//! measured in the drawn window, on both bases and in Compact.

use super::tests::{Named, bounds, come_back, follow, frames, open_demo};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px};
use quill::density::Density;
use quill::folder_icons::{FolderTabsMode, FolderTabsView};
use quill::ids::{ChatId, MessageId};

const BASES: [&str; 2] = ["classic", "floating"];

/// The bars example of docs/style-files.md, on `base`.
fn example(base: &str) -> String {
    let page = include_str!("../../../docs/style-files.md").replace("\r\n", "\n");
    let example = page
        .split("```text\n")
        .filter_map(|block| block.split("```").next())
        .find(|block| block.contains("composer.send.shape: picture"))
        .expect("the page has the example");
    example
        .replace("format: 1;\n", "")
        .replace("base: classic;", &format!("base: {base};"))
}

fn close(a: impl Into<f32>, b: f32) {
    let a = a.into();
    assert!((a - b).abs() <= 0.51, "{a} is not {b}");
}

fn drawn(vcx: &mut VisualTestContext, id: &'static str) -> bool {
    vcx.update(|window, _| window.try_find(id).is_some_and(|found| found.visible()))
}

fn header(vcx: &mut VisualTestContext) -> Bounds<Pixels> {
    vcx.debug_bounds("conversation-header").expect("a header")
}

fn open_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat: i64) {
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(ChatId(chat));
        }
        cx.notify();
    });
    frames(vcx);
}

fn reply(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let reply = quill::composer::ComposerReplyTo::new(ChatId(11), MessageId(101));
        app.chat_ui.set_reply(Some(reply));
        cx.notify();
    });
    frames(vcx);
}

/// One update from the server, applied as the app does.
fn update(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, json: &str) {
    app.update(vcx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let session = app.demo_session.as_mut().expect("a session");
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let owned =
            quill::telegram::client::copy_and_parse(json, &seq, &sink).expect("the update is read");
        session.apply(owned);
        cx.notify();
    });
    frames(vcx);
}

fn folders(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, view: FolderTabsView) {
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.folder_tabs_view = view;
            appearance.folder_tabs_mode = FolderTabsMode::ALL
                .into_iter()
                .find(|mode| mode.resolved(view) == (true, true))
                .expect("pictures with names");
        });
    });
    frames(vcx);
}

#[gpui_kit::test]
fn the_example_s_bars_are_drawn_on_both_bases(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-bars");
    let file = Named::new("bars");
    let (app, mut vcx) = open_demo(cx, "ready-pin", 760.);
    let vcx = &mut vcx;
    for base in BASES {
        file.write(&example(base));
        follow(&app, vcx, &file);
        // The header, the same with a status line as without one.
        let bar = header(vcx);
        close(bar.size.height, 54.);
        let find = bounds(vcx, "chat-find");
        let info = bounds(vcx, "chat-info-toggle");
        assert_eq!((find.size.width, find.size.height), (px(40.), px(40.)));
        close(info.left() - find.left(), 40.);
        let menu = bounds(vcx, "chat-more-menu");
        close(bar.right() - menu.right(), 17.);

        // The pinned bar; Floating has no line under it and 4 more room.
        let pinned = bounds(vcx, "pinned-message-bar");
        close(
            pinned.size.height,
            if base == "classic" { 49. } else { 52. },
        );
        assert_eq!(bounds(vcx, "pinned-bar-close").size.width, px(40.));

        // Attach, the field, emoji, then the microphone.
        let block = bounds(vcx, "composer-file-drop");
        let line = if base == "classic" { 1. } else { 0. };
        close(block.size.height, 46. + line);
        let attach = bounds(vcx, "composer-attach");
        let emoji = bounds(vcx, "composer-emoji");
        let send = bounds(vcx, "composer-send");
        for button in [attach, emoji, send] {
            assert_eq!((button.size.width, button.size.height), (px(40.), px(40.)));
        }
        close(attach.left() - block.left(), 2.);
        close(block.right() - send.right(), 2.);
        close(send.left() - emoji.left(), 44.);
        assert!(!drawn(vcx, "composer-format-menu"));

        // The strip of folders.
        close(bounds(vcx, "folder-tabs-strip").size.height, 33.);
    }
}

#[gpui_kit::test]
fn a_constant_header_is_as_high_with_a_status_as_without(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-header");
    let file = Named::new("header");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    let typing = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext, on: bool| {
        let json = match on {
            true => {
                r#"{"@type":"updateChatAction","chat_id":11,"topic_id":null,"sender_id":{"@type":"messageSenderUser","user_id":11},"action":{"@type":"chatActionTyping"}}"#
            }
            false => {
                r#"{"@type":"updateChatAction","chat_id":11,"topic_id":null,"sender_id":{"@type":"messageSenderUser","user_id":11},"action":{"@type":"chatActionCancel"}}"#
            }
        };
        update(app, vcx, json);
    };
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        let without = header(vcx).size.height;
        typing(&app, vcx, true);
        assert!(header(vcx).size.height > without, "the base fits its text");
        file.write(&format!("base: {base}; header.height: 54;"));
        follow(&app, vcx, &file);
        close(header(vcx).size.height, 54.);
        typing(&app, vcx, false);
        close(header(vcx).size.height, 54.);
        // Too low for its text: the bar grows.
        file.write(&format!(
            "base: {base}; header.height: 40; header.name.text.size: 20;
            header.status.text.size: 18;"
        ));
        follow(&app, vcx, &file);
        close(header(vcx).size.height, 32. + 29. + 1.);
    }
}

#[gpui_kit::test]
fn every_choice_of_the_message_field_goes_both_ways(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-composer");
    let file = Named::new("composer");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    for base in BASES {
        for (last, hidden) in [(true, false), (false, true), (true, true), (false, false)] {
            let place = if last { "last" } else { "first" };
            let button = if hidden { "hidden" } else { "shown" };
            let shape = if last { "picture" } else { "circle" };
            file.write(&format!(
                "base: {base}; composer.emoji.place: {place}; composer.format.button: {button};
                composer.send.shape: {shape};"
            ));
            follow(&app, vcx, &file);
            let left = |vcx: &mut VisualTestContext, id: &'static str| bounds(vcx, id).left();
            let emoji = left(vcx, "composer-emoji");
            assert!(left(vcx, "composer-attach") < emoji);
            assert!(emoji < left(vcx, "composer-send"));
            let row = bounds(vcx, "composer-input-row");
            assert_eq!(emoji > row.center().x, last, "{base}");
            assert_eq!(drawn(vcx, "composer-format-menu"), !hidden);
            app.read_with(vcx, |app, _| {
                assert_eq!(app.shape().send_filled(), !last);
            });

            // The panel stands over its button.
            vcx.update(|window, cx| window.click("composer-emoji", cx));
            frames(vcx);
            vcx.executor()
                .advance_clock(std::time::Duration::from_millis(400));
            frames(vcx);
            let button = bounds(vcx, "composer-emoji");
            let panel = bounds(vcx, "media-panel");
            assert!(panel.left() <= button.left() && panel.right() >= button.right());
            assert!(panel.bottom() <= button.top());
            app.update(vcx, |app, cx| {
                let _ = app.close_media_panel(cx);
                cx.notify();
            });
            frames(vcx);
        }
    }
}

/// Tab goes through the row in the order it is drawn.
#[gpui_kit::test]
fn tab_follows_the_order_of_the_message_field(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-tab-order");
    let file = Named::new("tab-order");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    let focused = |vcx: &mut VisualTestContext| {
        vcx.update(|window, _| {
            ["composer-attach", "composer-emoji", "composer-send"]
                .into_iter()
                .find(|id| {
                    window
                        .try_find(*id)
                        .is_some_and(|found| found.focused() == Some(true))
                })
        })
    };
    for (place, before, after) in [
        ("first", Some("composer-emoji"), Some("composer-send")),
        ("last", Some("composer-attach"), Some("composer-emoji")),
    ] {
        file.write(&format!(
            "composer.emoji.place: {place}; composer.format.button: hidden;"
        ));
        follow(&app, vcx, &file);
        let focus = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.composer.update(cx, |input, cx| input.focus(window, cx));
                });
            });
            frames(vcx);
        };
        focus(vcx);
        vcx.update(|window, cx| window.focus_prev(cx));
        frames(vcx);
        assert_eq!(focused(vcx), before, "before the field, {place}");
        focus(vcx);
        vcx.update(|window, cx| window.focus_next(cx));
        frames(vcx);
        assert_eq!(focused(vcx), after, "after the field, {place}");
    }
}

#[gpui_kit::test]
fn the_bar_over_the_field_and_the_bars_in_its_place_follow(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-bottom");
    let file = Named::new("bottom");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    reply(&app, vcx);
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        let natural = bounds(vcx, "composer-reply-quote").size.height;
        file.write(&example(base));
        follow(&app, vcx, &file);
        close(bounds(vcx, "composer-reply-quote").size.height, 49.);
        assert!(natural > px(49.));
        // More room for the message grows the bar, never the button.
        let block = bounds(vcx, "composer-file-drop").size.height;
        assert!(block >= px(46. + 49.));
    }
}

/// Sizes the example leaves alone, and the menu of a button that moved.
#[gpui_kit::test]
fn paddings_gaps_and_menus_follow_the_file(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-paddings");
    let file = Named::new("paddings");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    for base in BASES {
        file.write(&format!(
            "base: {base}; composer.side_padding: 20; composer.gap: 4; composer.button.width: 50;
            composer.button.press_area: 36; header.side_padding: 24; header.gap: 6;
            header.button.width: 46; header.button.press_area: 30;"
        ));
        follow(&app, vcx, &file);
        let block = bounds(vcx, "composer-file-drop");
        let attach = bounds(vcx, "composer-attach");
        assert_eq!(attach.size.width, px(36.));
        close(attach.left() - block.left(), 27.);
        close(bounds(vcx, "composer-emoji").left() - attach.left(), 54.);
        let find = bounds(vcx, "chat-find");
        assert_eq!(find.size.width, px(30.));
        close(bounds(vcx, "chat-info-toggle").left() - find.left(), 52.);
        vcx.update(|window, cx| window.click("composer-attach", cx));
        frames(vcx);
        let menu =
            vcx.update(|window, _| window.try_find("popup-menu").map(|found| found.bounds()));
        let menu = menu.expect("the attach menu");
        // It opens upwards and ends just above the button.
        assert!(menu.bottom() <= attach.top() && menu.bottom() > attach.top() - px(12.));
        assert!(menu.left() <= attach.right() && menu.right() >= attach.left());
        vcx.simulate_keystrokes("escape");
        frames(vcx);
    }
}

/// The counter on a folder is as high as the file says, also with thousands.
#[gpui_kit::test]
fn a_folder_s_counter_follows_the_file(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-counter");
    let file = Named::new("counter");
    let (app, mut vcx) = open_demo(cx, "ready-folder-tabs", 760.);
    let vcx = &mut vcx;
    let folder = app.read_with(vcx, |app, _| {
        let session = app.demo_session.as_ref().expect("a session");
        session.chat_list.chat_folders.first().expect("a folder").id
    });
    update(
        &app,
        vcx,
        &format!(
            r#"{{"@type":"updateUnreadChatCount","chat_list":{{"@type":"chatListFolder","chat_folder_id":{folder}}},"marked_as_unread_count":0,"marked_as_unread_unmuted_count":0,"total_count":15000,"unread_count":12000,"unread_unmuted_count":12000}}"#
        ),
    );
    let badge = ("folder-badge", 12000_usize);
    for base in BASES {
        for view in [FolderTabsView::Top, FolderTabsView::Left] {
            folders(&app, vcx, view);
            file.write(&example(base));
            follow(&app, vcx, &file);
            let counter = bounds(vcx, badge);
            close(counter.size.height, 17.);
            assert!(counter.size.width > px(17.));
            if view == FolderTabsView::Left {
                let column = bounds(vcx, "folder-rail");
                assert!(counter.left() >= column.left() && counter.right() <= column.right());
            }
        }
    }
}

/// A column of pictures alone has its own width.
#[gpui_kit::test]
fn a_column_of_pictures_has_its_own_width(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-rail-icons");
    let file = Named::new("rail-icons");
    let (app, mut vcx) = open_demo(cx, "ready-folder-tabs", 760.);
    let vcx = &mut vcx;
    folders(&app, vcx, FolderTabsView::Left);
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.folder_tabs_mode = FolderTabsMode::IconsOnly;
        });
    });
    for base in BASES {
        file.write(&format!(
            "base: {base}; folder_rail.icons.width: 64; folder_rail.width: 90;"
        ));
        follow(&app, vcx, &file);
        close(bounds(vcx, "folder-rail").size.width, 64.);
    }
}

#[gpui_kit::test]
fn the_join_bar_holds_a_button_or_is_one(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-join");
    let file = Named::new("join");
    let (app, mut vcx) = open_demo(cx, "ready-channels", 760.);
    let vcx = &mut vcx;
    for base in BASES {
        file.write(&format!("base: {base}; channel_bar.height: 60;"));
        follow(&app, vcx, &file);
        let (bar, button) = (bounds(vcx, "channel-bar"), bounds(vcx, "channel-join"));
        close(bar.size.height, 60.);
        assert_eq!(button.size.height, px(32.));
        file.write(&example(base));
        follow(&app, vcx, &file);
        let (bar, button) = (bounds(vcx, "channel-bar"), bounds(vcx, "channel-join"));
        close(bar.size.height, 46.);
        assert!(button.size.height >= px(44.9), "{base}: {button:?}");
        assert!(button.size.width > px(200.));
    }
}

#[gpui_kit::test]
fn the_folder_column_follows_the_file(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-rail");
    let file = Named::new("rail");
    let (app, mut vcx) = open_demo(cx, "ready-folder-tabs", 760.);
    let vcx = &mut vcx;
    folders(&app, vcx, FolderTabsView::Left);
    let item = ("folder-rail-item", 0_usize);
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        close(bounds(vcx, "folder-rail").size.width, 68.);
        let natural = bounds(vcx, item).size.height;
        file.write(&example(base));
        follow(&app, vcx, &file);
        close(bounds(vcx, "folder-rail").size.width, 72.);
        let tile = bounds(vcx, item);
        assert!(tile.size.height >= px(61.9) && tile.size.height > natural);
        // A tint behind all of it, and no bar.
        let accent = gpui_kit::Hsla::from(crate::ui::chat_theme::accent());
        let fills = vcx.update(|window, _| {
            let at = tile.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    at.contains(&quad.bounds.center())
                        && quad
                            .background
                            .as_solid()
                            .is_some_and(|fill| fill.a > 0. && (fill.h - accent.h).abs() < 1e-4)
                })
                .map(|quad| quad.bounds.size.width.as_f32() / window.scale_factor())
                .collect::<Vec<_>>()
        });
        assert!(fills.iter().any(|width| *width > 60.), "{fills:?}");
        assert!(fills.iter().all(|width| *width != 4.), "{fills:?}");
        // Below the text the tint still reaches the neighbour's edge.
        let next = bounds(vcx, ("folder-rail-item", 1_usize));
        close(next.top() - tile.bottom(), 0.);
    }
}

#[gpui_kit::test]
fn the_mark_under_a_folder_is_a_line_or_a_pill(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-tabs");
    let file = Named::new("tabs");
    let (app, mut vcx) = open_demo(cx, "ready-folder-tabs", 760.);
    let vcx = &mut vcx;
    folders(&app, vcx, FolderTabsView::Top);
    let line = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| app.folders.tabs_underline.drawn_bounds())
    };
    for base in BASES {
        file.write(&format!("base: {base}; folder_tabs.mark: line;"));
        follow(&app, vcx, &file);
        frames(vcx);
        let whole = line(&app, vcx).expect("a line");
        close(whole.size.height, 2.);
        file.write(&format!(
            "base: {base}; folder_tabs.mark: line; folder_tabs.mark.width: label;
            folder_tabs.mark.height: 3; folder_tabs.height: 40;"
        ));
        follow(&app, vcx, &file);
        frames(vcx);
        let label = line(&app, vcx).expect("a line");
        close(label.size.height, 3.);
        assert!(label.size.width < whole.size.width, "{label:?} {whole:?}");
        assert!(label.size.width > px(5.));
        close(bounds(vcx, "folder-tabs-strip").size.height, 40.);
        file.write(&format!("base: {base}; folder_tabs.mark: pill;"));
        follow(&app, vcx, &file);
        assert_eq!(line(&app, vcx), None, "{base}");
    }
}

/// Heights a file names without a value for Compact stay out of it.
#[gpui_kit::test]
fn compact_keeps_its_own_heights(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-bars-compact");
    let file = Named::new("bars-compact");
    let (app, mut vcx) = open_demo(cx, "ready-pin", 760.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.density = Density::Compact);
    });
    frames(vcx);
    let was = header(vcx).size.height;
    file.write(&example("classic"));
    follow(&app, vcx, &file);
    assert!(header(vcx).size.height <= was);
    assert_eq!(bounds(vcx, "composer-attach").size.height, px(32.));
    file.write("header.height@compact: 50;");
    come_back(vcx);
    close(header(vcx).size.height, 50.);
}

/// Other bar heights leave the message read at the top where it is.
#[gpui_kit::test]
fn a_reload_of_the_bars_keeps_the_place(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-bars-place");
    let file = Named::new("bars-place");
    let (app, mut vcx) = open_demo(cx, "ready-unread-landing", 500.);
    let vcx = &mut vcx;
    file.write("");
    follow(&app, vcx, &file);
    open_chat(&app, vcx, 11);
    app.update(vcx, |app, cx| {
        app.history.scroller.update(cx, |state, cx| {
            state.scroll_to_item(40, cx);
        });
    });
    frames(vcx);
    let place = |vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, cx| {
            app.history.scroller.read(cx).logical_scroll_top().item_ix
        })
    };
    assert_eq!(place(vcx), 40);
    for body in [
        example("classic"),
        "header.height: 90; composer.height: 80;".to_string(),
        String::new(),
    ] {
        file.write(&body);
        come_back(vcx);
        assert_eq!(place(vcx), 40);
    }
}

/// A forward as one line, with its options in a menu on it.
#[gpui_kit::test]
fn a_forward_takes_the_bar_s_height(cx: &mut TestAppContext) {
    use crate::ui::forward_stage::ForwardStage;
    let _prefs = own_appearance_prefs("quill-style-prefs-forward");
    let file = Named::new("forward");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    update(
        &app,
        vcx,
        r#"{"@type":"updateNewMessage","message":{"id":901,"chat_id":11,"is_outgoing":false,"date":1790640000,"content":{"@type":"messagePhoto","photo":{"@type":"photo","has_stickers":false,"minithumbnail":{"@type":"minithumbnail","width":40,"height":30,"data":"/9j/4AAQSkZJRg=="},"sizes":[]},"caption":{"@type":"formattedText","text":"","entities":[]},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}}"#,
    );
    app.update(vcx, |app, cx| {
        let draft = quill::composer::ForwardDraft::from_message(
            ChatId(11),
            quill::ids::TopicId::None,
            MessageId(901),
            false,
        )
        .expect("a forward");
        app.share.forward = ForwardStage::Bar {
            draft,
            dest: ChatId(11),
        };
        cx.notify();
    });
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        assert!(drawn(vcx, "forward-bar-change"));
        file.write(&format!("base: {base}; composer_bar.height: 49;"));
        follow(&app, vcx, &file);
        close(bounds(vcx, "forward-bar").size.height, 49.);
        for button in ["forward-bar-options", "forward-bar-cancel"] {
            assert!(drawn(vcx, button), "{base} {button}");
        }
        assert!(!drawn(vcx, "forward-bar-change"));
        // The picture stands in the bar, as a reply's does.
        let bar = bounds(vcx, "forward-bar");
        let picture = vcx
            .debug_bounds("forward-line-thumb")
            .expect("the picture forwarded");
        assert_eq!(picture.size.height, px(32.));
        assert!(picture.top() >= bar.top() && picture.bottom() <= bar.bottom());
    }
    vcx.update(|window, cx| window.click("forward-bar-cancel", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.share.forward.bar_shown().is_none());
    });
}

/// Without the Aa button its one format the field's menu did not have, a code
/// block within one line, is in that menu.
#[gpui_kit::test]
fn a_code_block_needs_no_button(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-code-block");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.composer.update(cx, |input, cx| {
                input.set_value("one line", window, cx);
                input.set_selected_range(0..8, cx);
                input.focus(window, cx);
            });
        });
    });
    frames(vcx);
    vcx.update(|window, cx| {
        window.dispatch_action(Box::new(crate::ui::actions::ComposerCodeBlock), cx);
    });
    frames(vcx);
    let kinds = app.read_with(vcx, |app, cx| {
        format!("{:?}", app.composer_formatted(cx).entities)
    });
    assert!(kinds.contains("Pre"), "{kinds}");
}

/// Bars in the message field's place have none of its buttons: larger press
/// areas do not make them lower, and they are as high as the field's.
#[gpui_kit::test]
fn a_note_in_the_field_s_place_is_as_high_as_the_field(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-note");
    let file = Named::new("note");
    let (app, mut vcx) = open_demo(cx, "ready-group-commands", 760.);
    let vcx = &mut vcx;
    let chat = app.read_with(vcx, |app, _| app.open_chat_id().expect("a group").0);
    update(
        &app,
        vcx,
        &format!(
            r#"{{"@type":"updateChatPermissions","chat_id":{chat},"permissions":{{"@type":"chatPermissions","can_send_basic_messages":false}}}}"#
        ),
    );
    for base in BASES {
        let line = if base == "classic" { 1. } else { 0. };
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        let own = bounds(vcx, "composer-note").size.height;
        file.write(&format!("base: {base}; composer.button.press_area: 40;"));
        follow(&app, vcx, &file);
        assert_eq!(bounds(vcx, "composer-note").size.height, own, "{base}");
        file.write(&example(base));
        follow(&app, vcx, &file);
        close(bounds(vcx, "composer-note").size.height, 46. + line);
    }
}

/// The sentence over a bar that is its button keeps off the bar's edges and
/// a card's round corners, on one line and on several.
#[gpui_kit::test]
fn a_sentence_over_a_whole_bar_has_its_own_space(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-sentence");
    let file = Named::new("sentence");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 760.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("a session");
        session.payments.premium_option = Some(false);
        session.payments.paid_messages.record_answer(
            11,
            quill::paid_messages::CanSend::RestrictsNewChats,
            1,
            false,
        );
        cx.notify();
    });
    for width in [1100., 380.] {
        vcx.simulate_resize(gpui_kit::size(px(width), px(760.)));
        if width < 400. {
            update(
                &app,
                vcx,
                r#"{"@type":"updateChatTitle","chat_id":11,"title":"Somebody with a name so long that the sentence takes three lines"}"#,
            );
        }
        for base in BASES {
            file.write(&example(base));
            follow(&app, vcx, &file);
            let bar = bounds(vcx, "bottom-action-bar");
            let button = bounds(vcx, "bottom-action");
            let text = vcx
                .debug_bounds("bottom-sentence-text")
                .expect("the sentence");
            assert!(text.left() - bar.left() >= px(12.), "{base} {width}");
            assert!(bar.right() - text.right() >= px(12.), "{base} {width}");
            assert!(text.top() - bar.top() >= px(12.), "{base} {width}");
            assert!(button.top() - text.bottom() >= px(8.), "{base} {width}");
            assert!(button.bottom() <= bar.bottom());
            if width < 400. {
                assert!(text.size.height > px(40.), "on several lines: {text:?}");
            }
        }
    }
}
