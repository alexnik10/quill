//! Trackpad swipes over the history and the chat list on a demo
//! `QuillApp`. Nothing is sent: the demo session has no sender.

use crate::ui::app::{ChatListFilter, QuillApp};
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Entity, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    TouchPhase, VisualTestContext, point, px, size,
};
use quill::chat_swipe::SwipeAction;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    // The user's window has the focus: one without lets go of a swipe.
    vcx.update(|window, _| window.activate_window());
    // The demo account with one folder after "All chats".
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let seq = AtomicU64::new(9_000);
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let json = r#"{"@type":"updateChatFolders","chat_folders":[{"@type":"chatFolderInfo","id":3,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Work","entities":[]},"animate_custom_emoji":false}}],"main_chat_list_position":0,"are_tags_enabled":false}"#;
        let owned = quill::telegram::client::copy_and_parse(json, &seq, &sink).expect("parsed");
        session.apply(owned);
        app.open_folder_tab(None, cx);
    });
    frames(&mut vcx);
    (app, vcx)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.render_frame(cx));
    }
    cx.run_until_parked();
}

fn wheel(cx: &mut VisualTestContext, at: Point<Pixels>, phase: TouchPhase, dx: f32, dy: f32) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        modifiers: Modifiers::default(),
        touch_phase: phase,
        source: gpui_kit::ScrollSource::Pointer,
    });
}

/// Fingers down and `travel` px sideways (right is positive), still held.
fn drag(cx: &mut VisualTestContext, at: Point<Pixels>, travel: f32) {
    wheel(cx, at, TouchPhase::Started, 0., 0.);
    let step = 10_f32.copysign(travel);
    for _ in 0..(travel / step) as usize {
        wheel(cx, at, TouchPhase::Moved, step, 0.);
    }
}

fn swipe(cx: &mut VisualTestContext, at: Point<Pixels>, travel: f32) {
    drag(cx, at, travel);
    wheel(cx, at, TouchPhase::Ended, 0., 0.);
    frames(cx);
}

/// A message of another person in the open chat, and a point on its row.
fn a_message(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> (MessageId, Point<Pixels>) {
    app.read_with(cx, |app, _| {
        let view = app.history.viewport.get().expect("painted").full;
        let hits = app.history.hit_rows.borrow();
        hits.iter()
            .filter(|(_, bounds)| view.contains(&bounds.center()))
            .find_map(|(index, bounds)| {
                let message = app.history.rows.get(*index)?.first_message()?;
                (message.id.0 > 0 && !message.pending() && !message.failed())
                    .then_some((message.id, bounds.center()))
            })
            .expect("a message row on screen")
    })
}

fn chat_list_centre(cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.debug_bounds("chat-list-rows")
        .expect("chat list painted")
        .center()
}

fn replying_to(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> Option<MessageId> {
    app.read_with(cx, |app, _| app.chat_ui.reply().map(|r| r.message_id))
}

fn open_chat(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> Option<ChatId> {
    app.read_with(cx, |app, _| app.open_chat_id())
}

fn folder(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> Option<i32> {
    app.read_with(cx, |app, _| app.chat_list.view.folder())
}

#[gpui_kit::test]
fn a_left_swipe_slides_the_message_and_replies(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let (message, at) = a_message(&app, vcx);
    assert!(vcx.debug_bounds("swipe-reply-row").is_none());
    drag(vcx, at, -300.);
    frames(vcx);
    let row = vcx.debug_bounds("swipe-reply-row").expect("the row slides");
    let view = app.read_with(vcx, |app, _| app.history.viewport.get().unwrap().full);
    assert!(row.left() < view.left(), "{row:?} in {view:?}");
    assert_eq!(replying_to(&app, vcx), None, "still held");
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(replying_to(&app, vcx), Some(message));
    assert!(open_chat(&app, vcx).is_some());
}

#[gpui_kit::test]
fn a_short_or_a_vertical_swipe_does_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat = open_chat(&app, vcx);
    let (_, at) = a_message(&app, vcx);
    swipe(vcx, at, -120.);
    assert_eq!(replying_to(&app, vcx), None);
    swipe(vcx, at, 50.);
    assert_eq!(open_chat(&app, vcx), chat);
    // Mostly vertical: the list's, however far it drifts sideways.
    wheel(vcx, at, TouchPhase::Started, 0., 0.);
    for _ in 0..40 {
        wheel(vcx, at, TouchPhase::Moved, -10., 30.);
    }
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(replying_to(&app, vcx), None);
    assert_eq!(open_chat(&app, vcx), chat);
}

#[gpui_kit::test]
fn a_right_swipe_over_the_history_goes_back(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    assert!(open_chat(&app, vcx).is_some());
    let (_, at) = a_message(&app, vcx);
    drag(vcx, at, 140.);
    frames(vcx);
    assert!(vcx.debug_bounds("section-swipe-arrow").is_some());
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(open_chat(&app, vcx), None);
}

#[gpui_kit::test]
fn swipes_over_the_chat_list_change_the_folder(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let at = chat_list_centre(vcx);
    assert_eq!(folder(&app, vcx), None);
    swipe(vcx, at, -140.);
    assert_eq!(folder(&app, vcx), Some(3));
    // No folder after the last one.
    swipe(vcx, at, -140.);
    assert_eq!(folder(&app, vcx), Some(3));
    swipe(vcx, at, 140.);
    // Out of a folder with no chats.
    assert_eq!(folder(&app, vcx), None);
    let menu_open = |app: &QuillApp| {
        matches!(
            app.main_menu.stage,
            crate::ui::main_menu_grid::MenuStage::Open { .. }
        )
    };
    assert!(!app.read_with(vcx, |app, _| menu_open(app)));
    assert!(open_chat(&app, vcx).is_some(), "the chat stays open");
    // Before the first tab is the main menu.
    swipe(vcx, at, 140.);
    assert!(app.read_with(vcx, |app, _| menu_open(app)));
}

#[gpui_kit::test]
fn a_right_swipe_leaves_the_archive(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_chat_list_view(ChatListFilter::Archived, None);
        cx.notify();
    });
    frames(vcx);
    let at = chat_list_centre(vcx);
    let filter = |app: &QuillApp| app.chat_list.view.filter();
    swipe(vcx, at, -140.);
    assert!(app.read_with(vcx, |app, _| filter(app) == ChatListFilter::Archived));
    swipe(vcx, at, 140.);
    assert!(app.read_with(vcx, |app, _| filter(app) == ChatListFilter::All));
}

#[gpui_kit::test]
fn a_quick_action_keeps_the_left_swipe_for_the_row(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, _| {
        app.appearance.swipe_action = SwipeAction::Mute
    });
    let at = chat_list_centre(vcx);
    drag(vcx, at, -140.);
    frames(vcx);
    assert!(vcx.debug_bounds("section-swipe-arrow").is_none());
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(folder(&app, vcx), None);
}

#[gpui_kit::test]
fn a_swipe_held_when_quill_locks_runs_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let (_, at) = a_message(&app, vcx);
    drag(vcx, at, -300.);
    app.update(vcx, |app, cx| app.set_locked(true, cx));
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(replying_to(&app, vcx), None);
}

fn history_pulling(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> bool {
    app.read_with(cx, |app, _| app.chat_ui.section_swipe.machine.pulling())
}

fn list_pulling(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> bool {
    app.read_with(cx, |app, _| app.chat_list.section_swipe.machine.pulling())
}

/// Apply one TDLib update to the demo session.
fn apply(app: &Entity<QuillApp>, cx: &mut VisualTestContext, json: &str) {
    app.update(cx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let seq = AtomicU64::new(9_100);
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let owned = quill::telegram::client::copy_and_parse(json, &seq, &sink).expect("parsed");
        session.apply(owned);
        cx.notify();
    });
}

#[gpui_kit::test]
fn a_cancelled_swipe_springs_back_and_runs_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let (_, at) = a_message(&app, vcx);
    drag(vcx, at, -300.);
    assert!(history_pulling(&app, vcx));
    wheel(vcx, at, TouchPhase::Cancelled, 0., 0.);
    assert!(!history_pulling(&app, vcx));
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(replying_to(&app, vcx), None);
    // Fingers that rested and lifted (`MayBegin`, `Cancelled`) leave
    // nothing armed for a phaseless smooth-scroll mouse.
    wheel(vcx, at, TouchPhase::Started, 0., 0.);
    wheel(vcx, at, TouchPhase::Cancelled, 0., 0.);
    for _ in 0..30 {
        wheel(vcx, at, TouchPhase::Moved, -10., 0.);
    }
    assert!(!history_pulling(&app, vcx));
}

#[gpui_kit::test]
fn losing_focus_mid_swipe_runs_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let (_, at) = a_message(&app, vcx);
    drag(vcx, at, -300.);
    frames(vcx);
    assert!(history_pulling(&app, vcx), "a held pull outlives frames");
    vcx.deactivate_window();
    frames(vcx);
    assert!(!history_pulling(&app, vcx));
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(replying_to(&app, vcx), None);

    vcx.update(|window, _| window.activate_window());
    frames(vcx);
    let list = chat_list_centre(vcx);
    drag(vcx, list, -140.);
    assert!(list_pulling(&app, vcx));
    vcx.deactivate_window();
    frames(vcx);
    assert!(!list_pulling(&app, vcx));
    wheel(vcx, list, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(folder(&app, vcx), None);
}

#[gpui_kit::test]
fn jitter_back_on_the_first_tab_leaves_the_left_swipe_to_the_row(cx: &mut TestAppContext) {
    use super::SwipeSurface;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, _| {
        app.appearance.swipe_action = SwipeAction::Archive
    });
    let at = chat_list_centre(vcx);
    let mut feed = |phase: TouchPhase, dx: f32| {
        let event = ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
            modifiers: Modifiers::default(),
            touch_phase: phase,
            source: gpui_kit::ScrollSource::Pointer,
        };
        vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.section_swipe_wheel(SwipeSurface::ChatList, &event, true, window, cx)
            })
        })
    };
    // The first event leans right, toward the main menu; the fingers then
    // go left, where the row's quick action is.
    assert!(!feed(TouchPhase::Started, 0.));
    assert!(!feed(TouchPhase::Moved, 1.));
    for _ in 0..20 {
        assert!(!feed(TouchPhase::Moved, -20.), "the row sees it");
    }
    assert!(!feed(TouchPhase::Ended, 0.));
    frames(vcx);
    assert!(!list_pulling(&app, vcx));
    assert!(!app.read_with(vcx, |app, _| matches!(
        app.main_menu.stage,
        crate::ui::main_menu_grid::MenuStage::Open { .. }
    )));
}

#[gpui_kit::test]
fn a_message_deleted_while_held_is_not_replied_to(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat = open_chat(&app, vcx).expect("a chat open");
    let (message, at) = a_message(&app, vcx);
    drag(vcx, at, -300.);
    apply(
        &app,
        vcx,
        &format!(
            r#"{{"@type":"updateDeleteMessages","chat_id":{},"message_ids":[{}],"is_permanent":true,"from_cache":false}}"#,
            chat.0, message.0
        ),
    );
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(replying_to(&app, vcx), None);
}

#[gpui_kit::test]
fn a_folder_gone_or_another_tab_at_release_is_not_opened(cx: &mut TestAppContext) {
    use crate::ui::chat_list_state::SidebarTab;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let at = chat_list_centre(vcx);
    drag(vcx, at, -140.);
    assert!(list_pulling(&app, vcx));
    app.update(vcx, |app, _| app.chat_list.tab = SidebarTab::Contacts);
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(folder(&app, vcx), None);
    assert!(app.read_with(vcx, |app, _| app.chat_list.tab == SidebarTab::Contacts));

    app.update(vcx, |app, cx| app.open_folder_tab(None, cx));
    frames(vcx);
    drag(vcx, at, -140.);
    assert!(list_pulling(&app, vcx));
    apply(
        &app,
        vcx,
        r#"{"@type":"updateChatFolders","chat_folders":[],"main_chat_list_position":0,"are_tags_enabled":false}"#,
    );
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(folder(&app, vcx), None);
}

#[gpui_kit::test]
fn a_message_tdlib_allows_no_reply_for_offers_no_swipe(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat = open_chat(&app, vcx).expect("a chat open");
    let (message, at) = a_message(&app, vcx);
    // TDLib answered: no reply here, none in another chat.
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.messages.menu_actions.set(
            chat,
            message,
            quill::telegram::envelope::MessageActions::default(),
        );
    });
    drag(vcx, at, -300.);
    frames(vcx);
    assert!(vcx.debug_bounds("swipe-reply-row").is_none());
    assert!(!history_pulling(&app, vcx));
    wheel(vcx, at, TouchPhase::Ended, 0., 0.);
    frames(vcx);
    assert_eq!(replying_to(&app, vcx), None);
}

#[gpui_kit::test]
fn the_reply_icon_shows_beside_the_sliding_row(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let (_, at) = a_message(&app, vcx);
    drag(vcx, at, -300.);
    frames(vcx);
    let row = vcx.debug_bounds("swipe-reply-row").expect("the row slides");
    let icon = vcx
        .debug_bounds("swipe-reply-circle")
        .expect("the icon shows");
    assert!(
        icon.right() > row.right(),
        "{icon:?} uncovered right of {row:?}"
    );
}

/// A message in the middle of the view: the reply bar opening under the
/// history does not push its row out of the window.
fn a_middle_message(
    app: &Entity<QuillApp>,
    cx: &mut VisualTestContext,
) -> (MessageId, Point<Pixels>) {
    app.read_with(cx, |app, _| {
        let middle = app.history.viewport.get().expect("painted").full.center();
        let hits = app.history.hit_rows.borrow();
        hits.iter()
            .filter(|(_, bounds)| bounds.top() <= middle.y && middle.y < bounds.bottom())
            .find_map(|(index, bounds)| {
                let message = app.history.rows.get(*index)?.first_message()?;
                Some((message.id, bounds.center()))
            })
            .expect("a message in the middle")
    })
}

/// Lets `ms` pass on the executor's clock, with the frames asked for in it
/// and none besides.
fn pass(cx: &mut VisualTestContext, ms: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    cx.run_until_parked();
}

/// A long history scrolls, so the kit's bounce takes its scroll events in
/// the capture phase and stops them there, the end of the gesture included.
/// The swipe listener sits under the list to hear that end and let go.
#[gpui_kit::test]
fn a_left_swipe_replies_in_a_history_that_scrolls(cx: &mut TestAppContext) {
    use crate::ui::history::demo_chat;
    let (app, mut vcx) = demo_chat::open(cx, 120);
    let vcx = &mut vcx;
    vcx.update(|window, _| window.activate_window());
    demo_chat::select(&app, vcx, demo_chat::A);
    let (message, at) = a_middle_message(&app, vcx);
    swipe(vcx, at, -300.);
    assert_eq!(replying_to(&app, vcx), Some(message));
    // Let go, the row springs back on the executor's clock.
    assert!(!history_pulling(&app, vcx), "let go");
    assert!(vcx.debug_bounds("swipe-reply-row").is_some(), "on its way");
    pass(vcx, quill::chat_swipe::SLIDE_MS + 50);
    assert!(vcx.debug_bounds("swipe-reply-row").is_none(), "back");
}

/// Nothing animates behind another app, so a row is put back at once when
/// the window loses the focus, held or already springing back.
#[gpui_kit::test]
fn losing_focus_leaves_no_row_pulled(cx: &mut TestAppContext) {
    use crate::ui::history::demo_chat;
    let (app, mut vcx) = demo_chat::open(cx, 120);
    let vcx = &mut vcx;
    demo_chat::select(&app, vcx, demo_chat::A);
    for held in [true, false] {
        vcx.update(|window, _| window.activate_window());
        frames(vcx);
        let (_, at) = a_middle_message(&app, vcx);
        drag(vcx, at, -300.);
        if !held {
            wheel(vcx, at, TouchPhase::Ended, 0., 0.);
        }
        assert!(vcx.debug_bounds("swipe-reply-row").is_some(), "{held}");
        vcx.deactivate_window();
        pass(vcx, 1_000);
        assert!(vcx.debug_bounds("swipe-reply-row").is_none(), "{held}");
    }
}
