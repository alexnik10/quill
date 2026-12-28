//! What a reaction outside the view costs: nothing. Over a live driver whose
//! `tdjson` only records, so an ask is a request on the wire.

use crate::ui::task_rig_tests::{GROUP, Live, frames};
use gpui_kit::{Modifiers, TestAppContext, point, px};
use quill::ids::{MessageId, RequestId};
use quill::reaction_art::ReactionStickers;
use quill::settings_catalog::Page;
use quill::state::{MessageReactionOptions, MessageReactionsState, ReactionChoice, Session};
use quill::sticker_playback::player::DecodedFrames;
use quill::telegram::envelope::{StickerFormat, StickerItem};
use serde_json::json;
use std::sync::Arc;

const MESSAGE: MessageId = MessageId(210);
/// The file of the `n`th reaction's `select_animation`.
const FILES: i32 = 1_000;
/// The quick reactions offered before TDLib sends its list.
const QUICK: [&str; 8] = ["👍", "❤", "🔥", "🥰", "👏", "😁", "🤔", "🎉"];

/// `count` reactions of their own.
fn emoji(count: u32) -> Vec<String> {
    (0..count)
        .filter_map(|n| char::from_u32(0x1F600 + n))
        .map(String::from)
        .collect()
}

/// TDLib answered `getEmojiReaction` for each of `emoji`; no file is here.
fn know(session: &mut Session, emoji: &[String]) {
    for (n, emoji) in emoji.iter().enumerate() {
        let file = FILES + n as i32;
        let request = RequestId(900_000 + n as u64);
        let art = &mut session.stickers.reaction_art;
        art.asked(emoji, request);
        art.answered(
            Some(request),
            ReactionStickers {
                select: Some(StickerItem {
                    custom_emoji_id: None,
                    id: i64::from(file),
                    set_id: 0,
                    emoji: emoji.clone(),
                    width: 512,
                    height: 512,
                    format: StickerFormat::Tgs,
                    file_id: quill::ids::FileId(file),
                    thumb_file_id: None,
                    thumb_width: 0,
                    thumb_height: 0,
                    premium: None,
                }),
                ..Default::default()
            },
        );
    }
}

fn session(rig: &mut Live, change: impl FnOnce(&mut Session)) {
    rig.app.update(&mut rig.vcx, |app, cx| {
        change(&mut app.live.as_mut().expect("live").driver.session);
        cx.notify();
    });
    frames(&mut rig.vcx);
}

fn downloads(rig: &mut Live) -> Vec<i64> {
    rig.sent("downloadFile")
        .iter()
        .filter_map(|ask| ask["file_id"].as_i64())
        .filter(|file| *file >= i64::from(FILES))
        .collect()
}

fn asked(rig: &mut Live) -> usize {
    rig.sent("getEmojiReaction").len()
}

/// Clips for the first `count` files, so a cell can move.
fn fixtures(rig: &mut Live, count: i32) {
    rig.app.update(&mut rig.vcx, |app, cx| {
        for file in FILES..FILES + count {
            app.players.stickers.set_fixture(
                file,
                Arc::new(|edge| DecodedFrames {
                    frames: vec![vec![0; (edge as usize).pow(2) * 4]; 30],
                    fps: 30.0,
                }),
            );
        }
        app.players.stickers.freeze();
        cx.notify();
    });
    for _ in 0..3 {
        frames(&mut rig.vcx);
        rig.app
            .read_with(&rig.vcx, |app, _| app.players.stickers.settle());
        rig.app.update(&mut rig.vcx, |_, cx| cx.notify());
    }
    frames(&mut rig.vcx);
}

fn drawn(rig: &mut Live, kind: &str, emoji: &str) -> bool {
    let selector: &'static str = Box::leak(format!("reaction-picture-{kind}-{emoji}").into());
    rig.vcx.debug_bounds(selector).is_some()
}

/// Settings, Chats, scrolled so the quick reaction picker is past the top or
/// below the bottom of the page.
fn settings_without_the_picker(rig: &mut Live) {
    rig.vcx.simulate_resize(gpui_kit::size(px(1200.), px(300.)));
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.open_settings(Some(Page::Chats), cx);
        cx.notify();
    });
    frames(&mut rig.vcx);
    let page = rig
        .vcx
        .debug_bounds("settings-page-chats")
        .expect("the page");
    let picker = rig
        .vcx
        .debug_bounds("quick-reaction-strip")
        .expect("laid out");
    assert!(
        picker.top() >= page.bottom(),
        "the picker starts out of view: {picker:?} {page:?}"
    );
}

/// Wheel the page until `picker` sits in its middle, or `past` above it.
fn scroll_picker(rig: &mut Live, past: bool) {
    let page = rig
        .vcx
        .debug_bounds("settings-page-chats")
        .expect("the page");
    let picker = rig
        .vcx
        .debug_bounds("quick-reaction-strip")
        .expect("laid out");
    let to = if past {
        page.top() - picker.size.height - px(20.)
    } else {
        page.top() + px(40.)
    };
    rig.app.update(&mut rig.vcx, |app, cx| {
        let scroll = app.settings_scroll(Page::Chats);
        let offset = scroll.offset();
        scroll.set_offset(point(offset.x, offset.y + to - picker.top()));
        cx.notify();
    });
    frames(&mut rig.vcx);
}

#[gpui_kit::test]
fn a_quick_reaction_picker_out_of_view_asks_for_nothing(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    settings_without_the_picker(&mut rig);
    assert_eq!(asked(&mut rig), 0, "no stickers");

    scroll_picker(&mut rig, false);
    assert_eq!(asked(&mut rig), QUICK.len(), "asked once it shows");

    // Known, scrolled away: no file and no clip.
    scroll_picker(&mut rig, true);
    let quick: Vec<String> = QUICK.iter().map(|e| e.to_string()).collect();
    session(&mut rig, |session| know(session, &quick));
    assert_eq!(downloads(&mut rig), Vec::<i64>::new(), "no file");
    fixtures(&mut rig, QUICK.len() as i32);
    assert!(!drawn(&mut rig, "moving", "👍"), "no tick");
    assert!(!drawn(&mut rig, "still", "👍"));

    scroll_picker(&mut rig, false);
    assert!(drawn(&mut rig, "still", "👍"));
}

#[gpui_kit::test]
fn only_the_quick_reaction_under_the_pointer_or_the_keys_moves(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    settings_without_the_picker(&mut rig);
    scroll_picker(&mut rig, false);
    let quick: Vec<String> = QUICK.iter().map(|e| e.to_string()).collect();
    session(&mut rig, |session| know(session, &quick));
    fixtures(&mut rig, QUICK.len() as i32);
    for emoji in QUICK {
        assert!(drawn(&mut rig, "still", emoji), "{emoji} rests");
    }

    let thumb = rig.vcx.debug_bounds("quick-reaction-0").expect("cell");
    rig.vcx
        .simulate_mouse_move(thumb.center(), None, Modifiers::default());
    frames(&mut rig.vcx);
    assert!(drawn(&mut rig, "moving", "👍"));
    assert!(drawn(&mut rig, "still", "❤"));

    rig.vcx
        .simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    frames(&mut rig.vcx);
    assert!(drawn(&mut rig, "still", "👍"));

    // The keys reach the cells, and the focused one moves.
    let focused = |rig: &mut Live| QUICK.iter().filter(|e| drawn(rig, "moving", e)).count();
    for _ in 0..80 {
        rig.vcx.simulate_keystrokes("tab");
        frames(&mut rig.vcx);
        if focused(&mut rig) > 0 {
            break;
        }
    }
    assert_eq!(focused(&mut rig), 1);
}

#[gpui_kit::test]
fn a_failed_or_lost_reaction_lookup_is_tried_again(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    settings_without_the_picker(&mut rig);
    scroll_picker(&mut rig, false);
    assert_eq!(asked(&mut rig), QUICK.len());
    rig.answer(
        "getEmojiReaction",
        json!({"@type": "error", "code": 500, "message": "no"}),
    );
    for _ in 0..3 {
        session(&mut rig, |_| {});
    }
    assert_eq!(asked(&mut rig), QUICK.len(), "never in a loop");

    // Opening the page again is one more try.
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.close_settings();
        cx.notify();
    });
    frames(&mut rig.vcx);
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.open_settings(Some(Page::Chats), cx);
        cx.notify();
    });
    frames(&mut rig.vcx);
    scroll_picker(&mut rig, false);
    assert_eq!(asked(&mut rig), QUICK.len() + 1);

    // A request that is gone without an answer is asked again.
    let lost = rig
        .sent("getEmojiReaction")
        .iter()
        .find(|ask| ask["emoji"] == "👍")
        .and_then(|ask| ask["@extra"].as_str()?.parse().ok())
        .expect("asked");
    session(&mut rig, |session| {
        session.requests.take(RequestId(lost));
    });
    assert_eq!(asked(&mut rig), QUICK.len() + 2);
}

/// A message of the open group whose menu offers `offered`.
fn open_menu(rig: &mut Live, offered: &[String]) {
    rig.take(json!({"@type": "updateNewMessage", "message": {
        "id": MESSAGE.0, "chat_id": GROUP.0, "is_outgoing": false, "date": 1_790_000_000,
        "content": {"@type": "messageText",
            "text": {"@type": "formattedText", "text": "hi", "entities": []}}}}));
    rig.open(GROUP);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_message_menu(
            crate::ui::menu_states::MessageMenuState {
                chat_id: GROUP,
                message_id: MESSAGE,
                position: point(px(600.), px(300.)),
            },
            window,
            cx,
        );
    });
    offer(rig, offered, false);
}

fn offer(rig: &mut Live, offered: &[String], custom: bool) {
    let top: Vec<ReactionChoice> = offered.iter().cloned().map(ReactionChoice::Emoji).collect();
    session(rig, |session| {
        session.stickers.message_reaction_options.set(
            GROUP,
            MESSAGE,
            MessageReactionsState::Ready(MessageReactionOptions {
                chat_id: GROUP,
                message_id: MESSAGE,
                top,
                recent: Vec::new(),
                popular: Vec::new(),
                allow_custom_emoji: custom,
                premium_locked: Vec::new(),
                paid_offered: false,
            }),
        );
    });
}

#[gpui_kit::test]
fn a_grid_row_out_of_view_asks_for_nothing(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    let offered = emoji(80);
    session(&mut rig, |session| know(session, &offered));
    open_menu(&mut rig, &offered);
    let more = rig
        .vcx
        .debug_bounds("reaction-strip-expand")
        .expect("Show all");
    rig.vcx.simulate_click(more.center(), Modifiers::default());
    frames(&mut rig.vcx);
    frames(&mut rig.vcx);
    // Seven rows of eight show; the collapsed strip had the first seven.
    let files = downloads(&mut rig);
    assert!(files.contains(&i64::from(FILES + 8)), "{files:?}");
    assert!(
        files.iter().all(|file| *file < i64::from(FILES + 56)),
        "{files:?}"
    );
    fixtures(&mut rig, 80);
    assert!(drawn(&mut rig, "moving", &offered[8]));
    assert!(!drawn(&mut rig, "moving", &offered[72]), "out of view");
}

#[gpui_kit::test]
fn a_panel_row_out_of_view_asks_for_nothing(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    let offered = emoji(80)
        .into_iter()
        .chain((0..100).filter_map(|n| char::from_u32(0x1F400 + n).map(String::from)))
        .collect::<Vec<_>>();
    session(&mut rig, |session| know(session, &offered));
    open_menu(&mut rig, &offered);
    // Only the selector's asks count from here: close the strip's menu first.
    let before = downloads(&mut rig);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_reaction_selector(GROUP, MESSAGE, point(px(600.), px(100.)), window, cx);
    });
    frames(&mut rig.vcx);
    frames(&mut rig.vcx);
    // Nine cells a row; the panel is under eleven rows tall.
    let files: Vec<i64> = downloads(&mut rig)
        .into_iter()
        .filter(|file| !before.contains(file))
        .collect();
    assert!(files.contains(&i64::from(FILES + 9)), "{files:?}");
    assert!(
        files.iter().all(|file| *file < i64::from(FILES + 99)),
        "{files:?}"
    );
    fixtures(&mut rig, 180);
    assert!(drawn(&mut rig, "moving", &offered[9]));
    // Built below the panel, or not built at all: never moving.
    assert!(!drawn(&mut rig, "moving", &offered[108]));
}

#[gpui_kit::test]
fn a_saved_messages_tag_draws_the_reaction_picture(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    let me = quill::ids::ChatId(81);
    rig.take(json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": "81"}}));
    rig.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": me.0,
        "title": "Saved Messages", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": me.0},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "99", "is_pinned": false}]}}),
    );
    rig.open(me);
    rig.take(
        json!({"@type": "updateSavedMessagesTags", "saved_messages_topic_id": 0,
        "tags": {"@type": "savedMessagesTags", "tags": [{"@type": "savedMessagesTag",
            "tag": {"@type": "reactionTypeEmoji", "emoji": "👍"},
            "label": "work", "count": 2}]}}),
    );
    let cell = rig
        .vcx
        .debug_bounds("saved-tag-picture-glyph-👍")
        .expect("the emoji until the picture is there");
    assert_eq!(asked(&mut rig), 1);

    session(&mut rig, |session| know(session, &["👍".to_string()]));
    fixtures(&mut rig, 1);
    let picture = rig
        .vcx
        .debug_bounds("saved-tag-picture-still-👍")
        .expect("the picture");
    assert_eq!(picture, cell, "in the emoji's cell");
}

/// Frames come only from what the app asks for here: `frames` would draw
/// the picture in whether or not the probe asked for it.
#[gpui_kit::test]
fn one_resize_that_shows_the_picker_redraws_it_once(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    settings_without_the_picker(&mut rig);
    rig.vcx
        .simulate_resize(gpui_kit::size(px(1200.), px(2000.)));
    rig.vcx.run_until_parked();
    assert_eq!(asked(&mut rig), QUICK.len(), "its pictures are asked for");

    let redraws = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = redraws.clone();
    let _watch = rig
        .vcx
        .update(|_, cx| cx.observe(&rig.app, move |_, _| seen.set(seen.get() + 1)));
    for _ in 0..10 {
        rig.vcx
            .executor()
            .advance_clock(std::time::Duration::from_millis(16));
        rig.vcx.run_until_parked();
    }
    assert_eq!(redraws.get(), 0, "it settles");

    let quick: Vec<String> = QUICK.iter().map(|e| e.to_string()).collect();
    session(&mut rig, |session| know(session, &quick));
    fixtures(&mut rig, QUICK.len() as i32);
    assert!(drawn(&mut rig, "still", "👍"));
}

#[gpui_kit::test]
fn a_reopened_page_has_nothing_under_the_pointer(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    settings_without_the_picker(&mut rig);
    scroll_picker(&mut rig, false);
    let quick: Vec<String> = QUICK.iter().map(|e| e.to_string()).collect();
    session(&mut rig, |session| know(session, &quick));
    fixtures(&mut rig, QUICK.len() as i32);
    let thumb = rig.vcx.debug_bounds("quick-reaction-0").expect("cell");
    rig.vcx
        .simulate_mouse_move(thumb.center(), None, Modifiers::default());
    frames(&mut rig.vcx);
    assert!(drawn(&mut rig, "moving", "👍"));

    // Closed under the pointer, which leaves while no cell is there to see.
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.close_settings();
        cx.notify();
    });
    frames(&mut rig.vcx);
    rig.vcx
        .simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    rig.app.update(&mut rig.vcx, |app, cx| {
        app.open_settings(Some(Page::Chats), cx);
        cx.notify();
    });
    frames(&mut rig.vcx);
    scroll_picker(&mut rig, false);
    assert!(drawn(&mut rig, "still", "👍"));
    assert!(!drawn(&mut rig, "moving", "👍"));
}
