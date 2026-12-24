//! A chat marked as unread while it is on screen is closed and stays marked
//! (Telegram Desktop `HistoryWidget::unreadCountUpdated` →
//! `closeCurrent`). Needs the `demo-capture` feature for gpui-kit's test
//! support.
use super::tests::{Harness, OPEN, OTHER, new_app, record_in_window};
use crate::ui::recording_state::CaptureFor;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext};
use quill::composer::{ComposerEdit, ComposerEditKind};
use quill::ids::{ChatId, MessageId, RequestId};
use quill::telegram::client::copy_and_parse;

/// The server's word that `chat` was marked (or unmarked) on another
/// device, then a frame of `window`.
fn mark(h: &Harness, cx: &mut TestAppContext, window: AnyWindowHandle, chat: ChatId, marked: bool) {
    h.settle(cx);
    h.app.update(cx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let json = format!(
            r#"{{"@type":"updateChatIsMarkedAsUnread","chat_id":{},"is_marked_as_unread":{marked}}}"#,
            chat.0
        );
        let session = app.demo_session.as_mut().expect("demo");
        app.demo_ui
            .seq
            .store(session.last_seq, std::sync::atomic::Ordering::SeqCst);
        let owned = copy_and_parse(&json, &app.demo_ui.seq, &sink).expect("parses");
        session.apply(owned);
        cx.notify();
    });
    let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
    cx.run_until_parked();
}

fn marked(h: &Harness, cx: &mut TestAppContext, chat: ChatId) -> bool {
    h.app.read_with(cx, |app, _| {
        app.session()
            .and_then(|s| s.chats.get(&chat.0))
            .is_some_and(|chat| chat.is_marked_as_unread)
    })
}

#[gpui_kit::test]
fn the_open_chat_closes_when_it_is_marked_unread(cx: &mut TestAppContext) {
    let h = new_app(cx);
    assert_eq!(h.open_chat(cx), Some(OPEN));
    mark(&h, cx, h.main, OPEN, true);
    assert_eq!(h.open_chat(cx), None);
    assert!(marked(&h, cx, OPEN), "the mark stays");
}

#[gpui_kit::test]
fn the_open_chat_stays_for_another_chats_mark_and_for_a_removed_one(cx: &mut TestAppContext) {
    let h = new_app(cx);
    mark(&h, cx, h.main, OTHER, true);
    mark(&h, cx, h.main, OPEN, false);
    assert!(marked(&h, cx, OTHER), "the update landed");
    assert_eq!(h.open_chat(cx), Some(OPEN));
}

#[gpui_kit::test]
fn a_chat_window_closes_when_its_chat_is_marked_unread(cx: &mut TestAppContext) {
    let h = new_app(cx);
    let window = h.open_in_new_window(OTHER, cx);
    mark(&h, cx, window, OTHER, true);
    assert!(
        cx.windows()
            .iter()
            .all(|open| open.window_id() != window.window_id()),
        "the window closed"
    );
    assert!(marked(&h, cx, OTHER));
}

fn frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let _ = cx.update_window(window, |_, window, cx| window.render_frame(cx));
    cx.run_until_parked();
}

fn is_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.windows()
        .iter()
        .any(|open| open.window_id() == window.window_id())
}

/// Telegram Desktop keeps the chat while its voice bar is up
/// (`HistoryWidget::preventsClose`); it closes when the recording ends.
#[gpui_kit::test]
fn a_recording_holds_the_marked_chat_until_it_ends(cx: &mut TestAppContext) {
    let h = new_app(cx);
    record_in_window(&h, None, CaptureFor::Message, cx);
    mark(&h, cx, h.main, OPEN, true);
    assert_eq!(h.open_chat(cx), Some(OPEN));
    assert!(h.app.read_with(cx, |app, _| app.recording_active()));
    h.app.update(cx, |app, cx| app.cancel_recording(cx));
    frame(cx, h.main);
    assert_eq!(h.open_chat(cx), None);
    assert!(marked(&h, cx, OPEN));
}

#[gpui_kit::test]
fn a_recording_holds_the_marked_chat_window_until_it_ends(cx: &mut TestAppContext) {
    let h = new_app(cx);
    let window = h.open_in_new_window(OTHER, cx);
    record_in_window(&h, Some(OTHER), CaptureFor::Message, cx);
    mark(&h, cx, window, OTHER, true);
    assert!(is_open(cx, window));
    assert!(h.app.read_with(cx, |app, _| app.recording_active()));
    h.app.update(cx, |app, cx| {
        app.in_window_scope(Some(OTHER), cx, |app, cx| app.cancel_recording(cx))
    });
    frame(cx, window);
    assert!(!is_open(cx, window));
}

#[gpui_kit::test]
fn an_edit_holds_the_marked_chat_and_keeps_its_text(cx: &mut TestAppContext) {
    let h = new_app(cx);
    h.settle(cx);
    cx.update_window(h.main, |_, window, cx| {
        h.app.update(cx, |app, cx| {
            let edit = ComposerEdit {
                chat_id: OPEN,
                message_id: MessageId(1),
                kind: ComposerEditKind::Text,
                scheduled: false,
                caption_above: false,
                media_edit: Default::default(),
                link_preview: Default::default(),
                own_preview_url: String::new(),
            };
            app.chat_ui.enter_edit(edit, String::new(), None);
            app.set_composer_markup("rewritten", window, cx);
        });
    })
    .unwrap();
    mark(&h, cx, h.main, OPEN, true);
    assert_eq!(h.open_chat(cx), Some(OPEN));
    assert!(h.app.read_with(cx, |app, cx| {
        app.chat_ui.is_editing() && app.composer_markup(cx) == "rewritten"
    }));
    cx.update_window(h.main, |_, window, cx| {
        h.app
            .update(cx, |app, cx| app.finish_edit_restore_draft(window, cx));
    })
    .unwrap();
    frame(cx, h.main);
    assert_eq!(h.open_chat(cx), None);
}

/// A box over the chat (poll, checklist, files to send) holds what was typed
/// or picked in it.
#[gpui_kit::test]
fn an_open_box_holds_the_marked_chat(cx: &mut TestAppContext) {
    let h = new_app(cx);
    h.settle(cx);
    cx.update_window(h.main, |_, window, cx| {
        window.open_alert_dialog(cx, |alert, _, _| alert.title("box"));
    })
    .unwrap();
    mark(&h, cx, h.main, OPEN, true);
    assert_eq!(h.open_chat(cx), Some(OPEN));
    cx.update_window(h.main, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    frame(cx, h.main);
    assert_eq!(h.open_chat(cx), None);
}

/// Telegram Desktop's pinned messages section stays, and going back to the
/// history shows the chat anew (`showHistory`), which removes the mark.
#[gpui_kit::test]
fn the_pinned_view_keeps_the_chat_and_going_back_removes_the_mark(cx: &mut TestAppContext) {
    let h = new_app(cx);
    h.settle(cx);
    h.app.update(cx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        // Its list is still loading, so the view has something to wait for.
        session
            .messages
            .pinned_messages
            .entry((OPEN.0, quill::ids::TopicId::None))
            .or_default()
            .begin_with(RequestId(7_001));
        app.open_pinned_messages_view(OPEN, cx);
    });
    mark(&h, cx, h.main, OPEN, true);
    assert_eq!(h.open_chat(cx), Some(OPEN));
    h.app
        .update(cx, |app, cx| app.close_pinned_messages_view(cx));
    frame(cx, h.main);
    assert_eq!(h.open_chat(cx), Some(OPEN));
    assert!(!marked(&h, cx, OPEN));
}

/// The field's text is kept per chat, though the window closes from code.
#[gpui_kit::test]
fn typed_text_outlives_the_closed_window(cx: &mut TestAppContext) {
    let h = new_app(cx);
    let window = h.open_in_new_window(OTHER, cx);
    cx.update_window(window, |_, window, cx| {
        h.app.update(cx, |app, cx| {
            app.in_window_scope(Some(OTHER), cx, |app, cx| {
                app.set_composer_markup("typed", window, cx);
            });
        });
    })
    .unwrap();
    mark(&h, cx, window, OTHER, true);
    assert!(!is_open(cx, window));
    let again = h.open_in_new_window(OTHER, cx);
    let kept = cx
        .update_window(again, |_, _, cx| {
            h.app.update(cx, |app, cx| {
                app.in_window_scope(Some(OTHER), cx, |app, cx| app.composer_markup(cx))
            })
        })
        .unwrap();
    assert_eq!(kept.as_deref(), Some("typed"));
}

/// Attached files wait in the send box, which holds the chat like any box.
#[gpui_kit::test]
fn attached_files_hold_the_marked_chat(cx: &mut TestAppContext) {
    let h = new_app(cx);
    h.settle(cx);
    let photo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("docs/screenshots/fixtures/demo-thumb.png");
    h.app.update(cx, |app, cx| {
        let attachment = quill::composer::ComposerAttachment::pick(
            &photo,
            quill::composer::AttachmentKind::Photo,
        );
        app.seed_demo_attachments(attachment.into_iter().collect());
        cx.notify();
    });
    frame(cx, h.main);
    frame(cx, h.main);
    mark(&h, cx, h.main, OPEN, true);
    assert_eq!(h.open_chat(cx), Some(OPEN));
    assert_eq!(
        h.app
            .read_with(cx, |app, _| app.pending_attachments().len()),
        1
    );
}
