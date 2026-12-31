//! What a media bubble draws while its file goes up (tdesktop
//! `history_view_gif.cpp`, `history_view_photo.cpp`,
//! `history_view_document.cpp`): a ring with a cross that cancels, the sizes,
//! and "Failed" with a retry. The state is read from the message and
//! `updateFile` on every draw (`quill::upload_view`); the ring spins only
//! while its row is painted.

use super::*;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr};
use quill::upload_view::{UploadView, file_upload_view, upload_view};

impl UploadUi {
    /// Whether the upload can still be stopped (or, failed, acted on).
    fn can_cancel(self) -> bool {
        !matches!(
            (self.view, self.target),
            (UploadView::Processing { .. }, UploadTarget::Edit(..))
        )
    }
}

/// What a press on an upload's disc acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum UploadTarget {
    /// A message not on the server yet.
    Send(ChatId, MessageId),
    /// A media edit of a message that still shows its old media.
    Edit(ChatId, MessageId),
}

/// One upload as a bubble draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) struct UploadUi {
    pub(in crate::ui) view: UploadView,
    pub(in crate::ui) target: UploadTarget,
}

/// The upload `message`'s bubble shows, if any: its own send, or a media
/// edit still out.
pub(in crate::ui) fn upload_ui(
    message: &quill::state::HistoryMessage,
    session: Option<&Session>,
) -> Option<UploadUi> {
    let session = session?;
    let (chat_id, message_id) = (message.chat_id, message.id);
    if let Some(edit) = session
        .media
        .edit_uploads
        .of(chat_id, message_id, &session.requests)
    {
        let view = match edit.file {
            None => UploadView::Queued { total: 0 },
            // On the server already: only the edit itself is out.
            Some(file) => file_upload_view(file, &session.media.files)
                .unwrap_or(UploadView::Processing { total: 0 }),
        };
        return Some(UploadUi {
            view,
            target: UploadTarget::Edit(chat_id, message_id),
        });
    }
    upload_view(message, &session.media.files).map(|view| UploadUi {
        view,
        target: UploadTarget::Send(chat_id, message_id),
    })
}

/// The status line: sizes while it goes, "Failed" once it did not.
pub(in crate::ui) fn upload_status(view: UploadView) -> String {
    // `format_bytes` leaves zero blank; a count of what went says "0 B".
    let of = |done: i64, total: i64| {
        let done = match done {
            0 => "0 B".to_string(),
            done => format_bytes(done),
        };
        format!("{done} / {}", format_bytes(total))
    };
    match view {
        UploadView::Queued { total } if total > 0 => of(0, total),
        UploadView::Queued { .. } => tr(keys::Q_CHAT_UPLOADING).to_string(),
        UploadView::Progress { done, total } => of(done, total),
        UploadView::Processing { total } if total > 0 => of(total, total),
        UploadView::Processing { .. } => tr(keys::Q_CHAT_UPLOADING).to_string(),
        UploadView::Failed { .. } => tr(keys::ATTACH_FAILED).to_string(),
    }
}

/// The icon, ring and name of the disc: cancel while it goes, retry once it
/// failed, and a cross that removes a message that cannot be retried. An
/// edit whose file is up may already be on its way, so it has no cross.
fn upload_disc_face(upload: UploadUi) -> (Option<gpui_kit::assets::IconName>, bool, &'static str) {
    use gpui_kit::assets::IconName;
    if !upload.can_cancel() {
        return (None, true, tr(keys::Q_CHAT_UPLOADING));
    }
    match upload.view {
        UploadView::Failed { can_retry: true } => {
            (Some(IconName::RotateCcw), false, tr(keys::Q_CHAT_RETRY))
        }
        UploadView::Failed { can_retry: false } => {
            (Some(IconName::X), false, tr(keys::Q_CHAT_CANCEL_UPLOAD))
        }
        _ => (Some(IconName::X), true, tr(keys::Q_CHAT_CANCEL_UPLOAD)),
    }
}

/// The ring and its glyph inside a disc.
fn picture_ring(key: u64, upload: UploadUi, ring: bool, glyph: Option<Icon>) -> Div {
    div()
        .relative()
        .size(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .when(ring, |this| {
            this.child(
                ProgressCircle::new(("upload-ring", key))
                    .absolute()
                    .inset_0()
                    .size(px(34.))
                    .color(gpui_kit::white())
                    .loading(upload.view.fraction().is_none())
                    .value(upload.view.fraction().unwrap_or(0.) * 100.)
                    .accessibility_label(tr(keys::Q_CHAT_UPLOADING)),
            )
        })
        .children(glyph)
}

/// The 48 px disc over a picture: a button, or plain progress once there is
/// nothing left to press.
fn picture_disc(
    key: u64,
    upload: UploadUi,
    context: SharedString,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let (icon, ring, action_label) = upload_disc_face(upload);
    let label: SharedString = if context.is_empty() {
        action_label.into()
    } else {
        format!("{action_label}, {context}").into()
    };
    let glyph = icon.map(|icon| Icon::new(icon).size(px(16.)).text_color(gpui_kit::white()));
    let disc = div()
        .id(("upload-disc", key))
        .debug_selector(move || format!("upload-disc-{key}"))
        .size(px(48.))
        .flex_none()
        .rounded_full()
        .bg(gpui_kit::black().opacity(0.5))
        .flex()
        .items_center()
        .justify_center()
        .child(picture_ring(key, upload, ring, glyph));
    if !upload.can_cancel() {
        return disc.into_any_element();
    }
    disc.role(gpui_kit::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .focus_ring_visible(cx.theme())
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.press_upload(upload, cx);
        }))
        .into_any_element()
}

/// Below this height the sizes would run into the ring.
const STATUS_MIN_HEIGHT: f32 = 110.;

/// The ring disc and the sizes over a photo, video, GIF or round video. Put
/// it in a `relative` box the picture fills.
pub(in crate::ui) fn upload_layer(
    key: u64,
    upload: UploadUi,
    // The tile's height, where it may be too short for the sizes.
    height: Option<Pixels>,
    context: impl Into<SharedString>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let roomy = height.is_none_or(|height| height >= px(STATUS_MIN_HEIGHT));
    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(picture_disc(key, upload, context.into(), cx)),
        )
        .when(roomy, |this| {
            this.child(
                div()
                    .debug_selector(move || format!("upload-status-{key}"))
                    .absolute()
                    .top_1()
                    .left_1()
                    .px_1p5()
                    .rounded_md()
                    .bg(gpui_kit::black().opacity(0.5))
                    .text_xs()
                    .text_color(gpui_kit::white())
                    .child(upload_status(upload.view)),
            )
        })
        .into_any_element()
}

/// `media` with the upload drawn over it, when there is one.
pub(in crate::ui) fn with_upload(
    key: u64,
    media: AnyElement,
    upload: Option<UploadUi>,
    context: impl Into<SharedString>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let Some(upload) = upload else {
        return media;
    };
    div()
        .relative()
        .child(media)
        .child(upload_layer(key, upload, None, context, cx))
        .into_any_element()
}

/// The 44 px disc of a file, song or voice row while it uploads.
pub(in crate::ui) fn row_disc(
    key: u64,
    upload: UploadUi,
    disc_bg: Hsla,
    disc_fg: Hsla,
    context: impl Into<SharedString>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let (icon, ring, action_label) = upload_disc_face(upload);
    let context = context.into();
    let label: SharedString = if context.is_empty() {
        action_label.into()
    } else {
        format!("{action_label}, {context}").into()
    };
    let disc = div()
        .id(("upload-row-disc", key))
        .debug_selector(move || format!("upload-disc-{key}"))
        .relative()
        .size(px(44.))
        .flex_none()
        .rounded_full()
        .bg(disc_bg)
        .flex()
        .items_center()
        .justify_center()
        .when(ring, |this| {
            this.child(
                div().absolute().inset(px(3.)).child(
                    ProgressCircle::new(("upload-row-ring", key))
                        .size_full()
                        .color(disc_fg)
                        .loading(upload.view.fraction().is_none())
                        .value(upload.view.fraction().unwrap_or(0.) * 100.)
                        .accessibility_label(tr(keys::Q_CHAT_UPLOADING)),
                ),
            )
        })
        .children(icon.map(|icon| Icon::new(icon).size(px(20.)).text_color(disc_fg)));
    if !upload.can_cancel() {
        return disc.into_any_element();
    }
    disc.role(gpui_kit::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .pressable(cx.theme())
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.press_upload(upload, cx);
        }))
        .into_any_element()
}

impl QuillApp {
    /// The upload disc was pressed: retry a failed send, remove one that
    /// cannot be retried, else ask before cancelling (tdesktop
    /// `cancelUploadLayer`).
    pub(in crate::ui) fn press_upload(&mut self, upload: UploadUi, cx: &mut Context<Self>) {
        if !upload.can_cancel() {
            return;
        }
        match (upload.view, upload.target) {
            (UploadView::Failed { can_retry: true }, UploadTarget::Send(chat_id, message_id)) => {
                self.retry_failed_message(chat_id, message_id, cx);
            }
            (UploadView::Failed { can_retry: false }, UploadTarget::Send(chat_id, message_id)) => {
                self.cancel_message_upload(chat_id, message_id, cx);
            }
            _ => self.ask_cancel_upload(upload.target, cx),
        }
    }

    /// Open the "cancel this upload?" box.
    pub(in crate::ui) fn ask_cancel_upload(
        &mut self,
        target: UploadTarget,
        cx: &mut Context<Self>,
    ) {
        self.chat_ui.cancel_upload = Some(target);
        cx.notify();
    }

    /// Whether the "cancel this upload?" box is open. A send that finishes
    /// meanwhile leaves it; answering "Yes" then only says it could not.
    pub(in crate::ui) fn cancel_upload_asked(&self) -> bool {
        self.chat_ui.cancel_upload.is_some()
    }

    pub(in crate::ui) fn keep_uploading(&mut self, cx: &mut Context<Self>) {
        self.chat_ui.cancel_upload = None;
        cx.notify();
    }

    pub(in crate::ui) fn confirm_cancel_upload(&mut self, cx: &mut Context<Self>) {
        match self.chat_ui.cancel_upload.take() {
            Some(UploadTarget::Send(chat_id, message_id)) => {
                self.cancel_message_upload(chat_id, message_id, cx);
            }
            Some(UploadTarget::Edit(chat_id, message_id)) => {
                self.cancel_edit_upload(chat_id, message_id, cx);
            }
            None => {}
        }
        cx.notify();
    }

    /// Stop a media edit's upload; the edit bar that waits for it goes.
    fn cancel_edit_upload(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        // The edit bar waiting for the save that is being cancelled goes
        // back to editing, with what was picked still there.
        let waiting = self.chat_ui.edit_sending().filter(|_| {
            self.chat_ui
                .pending_edit()
                .is_some_and(|edit| edit.chat_id == chat_id && edit.message_id == message_id)
        });
        let Some(live) = self.live.as_mut() else {
            self.set_note(StatusNote::silent(tr(
                keys::Q_CHAT_DEMO_UPLOADS_CANCEL_WITH_LIVE,
            )));
            return;
        };
        let note = match live.driver.cancel_media_edit(chat_id, message_id) {
            Ok(_) => {
                if let Some(old) = waiting {
                    live.driver.session.acks.forget(old);
                    self.chat_ui.back_to_editing();
                }
                // The file may already have gone out, which TDLib's answer
                // does not tell: say only what stays true.
                StatusNote::info(tr(keys::Q_CHAT_STOPPING_EDIT_UPLOAD))
            }
            Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_CANCEL_THE_UPLOAD)),
        };
        self.set_note(note);
        cx.notify();
    }
}
