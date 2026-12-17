//! The forward panel follows tdesktop's share box: Enter toggles the first
//! match and Send exists only while a chat is ticked (needs the
//! `demo-capture` feature for gpui-kit's test support).
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::composer::ForwardDraft;
use quill::ids::{ChatId, MessageId};

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, Entity<QuillShell>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-privacy")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some((view, shell.clone()));
        Root::new(shell, window, cx)
    });
    let (app, shell) = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, shell, vcx)
}

#[gpui_kit::test]
fn enter_toggles_the_first_match_and_does_not_send(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        // A message the history holds: a draft of a missing one is empty.
        let (first, message) = {
            let session = app.demo_session.as_ref().expect("demo session");
            let (chat, history) = session
                .histories
                .iter()
                .find(|(_, history)| !history.messages.is_empty())
                .expect("a chat with messages");
            let id = history.messages.keys().next().copied().expect("a message");
            (ChatId(*chat), MessageId(id))
        };
        app.share.forward =
            ForwardDraft::from_message(first, quill::ids::TopicId::None, message, false).map_or(
                crate::ui::forward_stage::ForwardStage::None,
                crate::ui::forward_stage::ForwardStage::Selecting,
            );
        app.open_forward_picker(window, cx);
        assert_eq!(app.share.tick_count(), 0);
        app.activate_first_forward_destination(cx);
        assert_eq!(app.share.tick_count(), 1);
        // A second Enter unticks it again (selectActive toggles); it never sends.
        app.activate_first_forward_destination(cx);
        assert_eq!(app.share.tick_count(), 0);
        assert!(app.share.forward.picker_open());
        // Ctrl+Enter with nothing ticked does nothing.
        app.submit_share_from_search(window, cx);
        assert!(app.share.forward.picker_open());
    });
}

/// What was typed in the share box goes with the box, on whichever way out,
/// and the next box starts empty with nothing ticked.
#[gpui_kit::test]
fn the_share_boxs_text_and_ticks_go_with_the_box(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        let (chat, message) = {
            let session = app.demo_session.as_ref().expect("demo session");
            let (chat, history) = session
                .histories
                .iter()
                .find(|(_, history)| !history.messages.is_empty())
                .expect("a chat with messages");
            let id = history.messages.keys().next().copied().expect("a message");
            (ChatId(*chat), MessageId(id))
        };
        app.share.forward =
            ForwardDraft::from_message(chat, quill::ids::TopicId::None, message, false).map_or(
                crate::ui::forward_stage::ForwardStage::None,
                crate::ui::forward_stage::ForwardStage::Selecting,
            );
        app.open_forward_picker(window, cx);
        app.share.toggle_tick(chat);
        app.share
            .comment_input
            .update(cx, |input, cx| input.set_value("look", window, cx));
        app.share
            .search_input
            .update(cx, |input, cx| input.set_value("ann", window, cx));
        app.close_forward_picker(window, cx);
    });
    vcx.run_until_parked();
    vcx.simulate_resize(size(px(1101.), px(800.)));
    vcx.run_until_parked();
    app.update_in(vcx, |app, window, cx| {
        assert!(app.share.comment_input.read(cx).value().is_empty());
        assert!(app.share.search_input.read(cx).value().is_empty());
        app.open_forward_picker(window, cx);
        assert_eq!(app.share.tick_count(), 0, "a new box starts with no ticks");
    });
}

/// The Shift+click anchor is the selection's: a new selection starts with
/// none, not with the row an earlier one ended on.
#[gpui_kit::test]
fn a_new_selection_starts_without_the_old_ones_anchor(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        let (chat, ids) = {
            let session = app.demo_session.as_ref().expect("demo session");
            let (chat, history) = session
                .histories
                .iter()
                .find(|(_, history)| history.messages.len() >= 2)
                .expect("a chat with two messages");
            let ids: Vec<MessageId> = history.messages.keys().map(|id| MessageId(*id)).collect();
            (ChatId(*chat), ids)
        };
        let (first, second) = (ids[0], ids[1]);
        app.toggle_forward_select(chat, first, false, cx);
        app.set_selection_anchor(first);
        assert_eq!(app.selection_anchor(), Some(first));
        app.end_selection(window, cx);
        assert_eq!(app.selection_anchor(), None, "the selection took it along");
        app.toggle_forward_select(chat, second, false, cx);
        assert_eq!(app.selection_anchor(), None, "a new selection has none yet");
    });
}

#[gpui_kit::test]
fn forward_picker_shows_archived_chats_and_preserves_ticks_across_folders_and_search(
    cx: &mut TestAppContext,
) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.demo_seed_share_chats();
        let (chat, message) = {
            let session = app.demo_session.as_ref().expect("demo session");
            let (chat, history) = session
                .histories
                .iter()
                .find(|(_, history)| !history.messages.is_empty())
                .expect("a chat with messages");
            let id = history.messages.keys().next().copied().expect("a message");
            (ChatId(*chat), MessageId(id))
        };
        app.share.forward =
            ForwardDraft::from_message(chat, quill::ids::TopicId::None, message, false).map_or(
                crate::ui::forward_stage::ForwardStage::None,
                crate::ui::forward_stage::ForwardStage::Selecting,
            );
        app.open_forward_picker(window, cx);
        assert_eq!(app.share.forward.folder(), None);

        // "All" includes Main chats, Saved Messages, and Archived Project (68).
        let all_rows = app.chooser_rows_in_folder("", None);
        assert!(all_rows.iter().any(|r| r.id == ChatId(68) && r.archived));
        assert!(all_rows.iter().any(|r| r.id == ChatId(62) && !r.archived));

        // Tick a Main chat in All.
        app.toggle_share_destination(ChatId(62), cx);
        assert_eq!(app.share.tick_count(), 1);

        // Switch to folder 1 ("Work"): contains 61, 63, 68, 67 (not 62).
        app.select_forward_folder(Some(1), cx);
        assert_eq!(app.share.forward.folder(), Some(1));
        let work_rows = app.chooser_rows_in_folder("", Some(1));
        assert!(work_rows.iter().any(|r| r.id == ChatId(68)));
        assert!(!work_rows.iter().any(|r| r.id == ChatId(62)));
        assert_eq!(
            app.share.tick_count(),
            1,
            "selection persists across folder switch"
        );

        // Search within folder 1 for "Archived" and tick Archived Project (68).
        app.share
            .search_input
            .update(cx, |input, cx| input.set_value("Archived", window, cx));
        let filtered = app.chooser_rows_in_folder("Archived", Some(1));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, ChatId(68));
        app.activate_first_forward_destination(cx);
        assert_eq!(app.share.tick_count(), 2);

        // Clear search and switch back to All: both selections stay ticked.
        app.share
            .search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        app.select_forward_folder(None, cx);
        assert_eq!(app.share.tick_count(), 2);
        assert!(app.share.is_ticked(ChatId(62)));
        assert!(app.share.is_ticked(ChatId(68)));
    });
}

#[gpui_kit::test]
fn deleted_active_folder_falls_back_to_all_destinations(cx: &mut TestAppContext) {
    let (app, _shell, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.demo_seed_share_chats();
        let (chat, message) = {
            let session = app.demo_session.as_ref().expect("demo session");
            let (chat, history) = session
                .histories
                .iter()
                .find(|(_, history)| !history.messages.is_empty())
                .expect("a chat with messages");
            let id = history.messages.keys().next().copied().expect("a message");
            (ChatId(*chat), MessageId(id))
        };
        app.share.forward =
            ForwardDraft::from_message(chat, quill::ids::TopicId::None, message, false).map_or(
                crate::ui::forward_stage::ForwardStage::None,
                crate::ui::forward_stage::ForwardStage::Selecting,
            );
        app.open_forward_picker(window, cx);
        app.select_forward_folder(Some(1), cx);
        assert_eq!(app.active_forward_folder(), Some(1));

        // Remove folder 1 from session.chat_list.chat_folders while the picker is open.
        if let Some(session) = app.demo_session.as_mut() {
            session.chat_list.chat_folders.retain(|f| f.id != 1);
        }

        // active_forward_folder() normalizes the stale folder id to None ("All").
        assert_eq!(app.active_forward_folder(), None);
        let rows = app.chooser_rows_in_folder("", app.active_forward_folder());
        assert!(rows.iter().any(|r| r.id == ChatId(62)));
        assert!(rows.iter().any(|r| r.id == ChatId(68) && r.archived));

        // Enter activates the first destination from the "All" list.
        let first_id = rows.first().expect("non-empty All list").id;
        app.activate_first_forward_destination(cx);
        assert_eq!(app.share.tick_count(), 1);
        assert!(app.share.is_ticked(first_id));
    });
}
