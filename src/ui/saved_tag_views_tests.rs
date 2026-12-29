//! The tag filter across windows, chats and jumps.

use super::*;
use quill::telegram::envelope::ReactionType;

const OTHER: ChatId = ChatId(77);
const SENT: i64 = 9_999;

/// Whether the history of `window` follows its newest row.
fn at_latest(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, window: Option<ChatId>) -> bool {
    app.update(vcx, |app, cx| {
        app.in_window_scope(window, cx, |app, cx| {
            app.history.scroller.read(cx).is_following_tail()
        })
        .expect("the window")
    })
}

#[gpui_kit::test]
fn a_send_shows_the_message_in_every_window_that_was_filtering(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let main = vcx.update(|window, _| window.window_handle());
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_chat_in_new_window(CHAT, window, cx);
    });
    settle(&mut vcx);
    let other = vcx
        .windows()
        .into_iter()
        .find(|handle| handle.window_id() != main.window_id())
        .expect("the chat's window");
    let mut own = VisualTestContext::from_window(other, &vcx);
    // The main window shows Saved Messages too, and both filter it.
    app.update(&mut vcx, |app, cx| {
        app.demo_session.as_mut().expect("demo").open_chat(CHAT);
        cx.notify();
    });
    settle(&mut vcx);
    settle(&mut own);
    for window in [None, Some(CHAT)] {
        let vcx = if window.is_some() { &mut own } else { &mut vcx };
        scroll_back(vcx);
        scroll_back(vcx);
        app.update(vcx, |app, cx| {
            app.in_window_scope(window, cx, |app, cx| {
                app.click_saved_tag(ReactionType::emoji("👍"), None, cx);
            });
        });
        settle(vcx);
    }
    // Sent from the chat's window.
    apply(&app, &mut own, message(SENT, None, true));
    for _ in 0..2 {
        settle(&mut own);
        settle(&mut vcx);
    }
    assert!(at_latest(&app, &mut own, Some(CHAT)), "the sending window");
    assert!(at_latest(&app, &mut vcx, None), "the main window");
}

/// The filter closed while its window had drawn nothing since, and another
/// chat was opened there: that chat opens where it would have.
#[gpui_kit::test]
fn another_chat_opens_in_its_own_place_after_a_send_closed_the_filter(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    apply(
        &app,
        &mut vcx,
        serde_json::json!({"@type": "updateNewChat", "chat": {"id": OTHER.0, "title": "Other",
            "type": {"@type": "chatTypePrivate", "user_id": OTHER.0}, "unread_count": 40,
            "last_read_inbox_message_id": FIRST + 19}}),
    );
    for id in FIRST..=LAST {
        let mut update = message(id, None, false);
        update["message"]["chat_id"] = OTHER.0.into();
        update["message"]["is_outgoing"] = false.into();
        apply(&app, &mut vcx, update);
    }
    let (_, chip) = chip(&app, &mut vcx);
    click(&mut vcx, chip);
    // No frame between the send and the other chat: one update.
    let json = message(SENT, None, true).to_string();
    app.update_in(&mut vcx, |app, window, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let seq = AtomicU64::new(session.last_seq + 1);
        session.apply(copy_and_parse(&json, &seq, &sink).expect("parses"));
        app.select_listed_chat(OTHER, window, cx)
    });
    settle(&mut vcx);
    assert!(!at_latest(&app, &mut vcx, None), "at the unread messages");
}

/// A jump closes the filter: the place it was opened from is forgotten.
#[gpui_kit::test]
fn the_latest_is_the_bottom_after_a_jump_out_of_the_filter(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    scroll_back(&mut vcx);
    let (_, chip) = chip(&app, &mut vcx);
    click(&mut vcx, chip);
    app.update(&mut vcx, |app, cx| {
        app.jump_to_message_from_outside(MessageId(FIRST + 1), cx);
    });
    settle(&mut vcx);
    assert_eq!(mode(&app, &mut vcx), None, "the jump left the filter");
    app.update(&mut vcx, |app, cx| app.jump_to_latest_messages(cx));
    settle(&mut vcx);
    assert!(at_latest(&app, &mut vcx, None));
    // The rows are replaced without a jump, as when the newest page lands.
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let history = session.histories.get_mut(&CHAT.0).expect("history");
        history.window_epoch += 1;
        cx.notify();
    });
    settle(&mut vcx);
    assert!(at_latest(&app, &mut vcx, None));
}

/// The tag's menu says what its first entry does now, and no hint is drawn
/// over it.
#[gpui_kit::test]
fn the_menu_of_the_filtering_tag_leads_back(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let (_, chip) = chip(&app, &mut vcx);
    click(&mut vcx, chip);
    let at = vcx.debug_bounds(chip).expect("the chip").center();
    let rest = |vcx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>| {
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        frames(vcx);
        vcx.executor().advance_clock(Duration::from_secs(1));
        frames(vcx);
    };
    let nudged = at + gpui_kit::point(px(1.), px(0.));
    rest(&mut vcx, nudged);
    assert!(vcx.debug_bounds("tag-hint").is_some(), "the hint");
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    frames(&mut vcx);
    rest(&mut vcx, nudged);
    assert!(
        vcx.debug_bounds("tag-hint").is_none(),
        "no hint over the menu"
    );
    // The first entry, by keyboard.
    vcx.simulate_keystrokes("down enter");
    settle(&mut vcx);
    assert_eq!(mode(&app, &mut vcx), None);
}

/// The menu stands inside its message's row, so the history's navigation
/// keys must leave it open and reach it.
#[gpui_kit::test]
fn history_keys_stay_with_a_menu_inside_a_row(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let (_, chip) = chip(&app, &mut vcx);
    click(&mut vcx, chip);
    let at = vcx.debug_bounds(chip).expect("the chip").center();
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    frames(&mut vcx);
    let in_menu = |vcx: &mut VisualTestContext| {
        vcx.update(|window, _| {
            window
                .context_stack()
                .iter()
                .any(|context| context.contains("PopupMenu"))
        })
    };
    assert!(in_menu(&mut vcx), "the menu has the keys");
    for key in ["pageup", "pagedown", "home", "end", "up", "down"] {
        vcx.simulate_keystrokes(key);
        frames(&mut vcx);
        assert!(in_menu(&mut vcx), "{key} left the menu open");
    }
}

/// The hint stands clear of the tag and of the reaction button on the
/// bubble's corner. The folders' place and the theme go together: neither
/// moves a message.
#[gpui_kit::test]
fn the_hint_of_a_tag_leaves_the_reaction_button_free(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-tag-hint");
    let (app, mut vcx) = open(cx);
    let paired = |look: &crate::ui::every_look_tests::Look| {
        (look.folders == quill::folder_icons::FolderTabsView::Left) == look.mode.is_dark()
    };
    crate::ui::every_look_tests::in_looks(&app, &mut vcx, 800., paired, |vcx, look| {
        settle(vcx);
        let (id, chip) = chip(&app, vcx);
        app.update(vcx, |app, cx| {
            let session = app.demo_session.as_mut().expect("demo session");
            crate::ui::demos::reaction_fixtures::seed_reaction_options(
                session,
                CHAT,
                MessageId(id),
            );
            cx.notify();
        });
        frames(vcx);
        let at = vcx.debug_bounds(chip).expect("the chip").center();
        for step in [2., 0.] {
            let to = at + gpui_kit::point(px(step), px(0.));
            vcx.simulate_mouse_move(to, None, Modifiers::default());
            frames(vcx);
        }
        vcx.executor().advance_clock(Duration::from_secs(1));
        frames(vcx);
        let hint = vcx.debug_bounds("tag-hint").expect("the hint");
        let button = vcx.debug_bounds("hover-reaction").expect("the button");
        let tag = vcx.debug_bounds(chip).expect("the chip");
        assert!(!hint.intersects(&button), "{look:?}: {hint:?} {button:?}");
        assert!(!hint.intersects(&tag), "{look:?}: {hint:?} {tag:?}");
        vcx.simulate_mouse_move(gpui_kit::point(px(1.), px(1.)), None, Modifiers::default());
        frames(vcx);
    });
}
