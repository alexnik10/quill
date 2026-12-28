//! The composer's state while a message is edited (`ChatUi` holds it; a
//! chat the view left keeps it, `composer/kept_edit.rs`).
#![deny(clippy::indexing_slicing)]

use gpui_kit::Task;
use quill::composer::{ComposerEdit, ComposerReplyTo};

/// The composer while a message is edited: the edit, the normal draft and
/// reply stashed for it (`DraftType::Normal`), and the "Cancel editing?" box
/// (`DialogKind::CancelEditConfirm`). One value, so the box cannot outlive
/// the edit.

#[derive(Debug)]
pub(super) struct EditMode {
    /// The composer slot the edit was opened in; it waits there while the
    /// view shows something else (`composer/kept_edit.rs`).
    pub(super) slot: Option<super::composer_sends::SendSlot>,
    /// Told apart from every other edit: a picker or an answer started for
    /// an edit applies only while this edit is still the one in place.
    pub(super) id: EditId,
    pub(super) stage: EditStage,
    pub(super) edit: ComposerEdit,
    /// Which of the field's markers the message had.
    pub(super) marks: Option<quill::composer::MessageMarks>,
    pub(super) stashed_draft: String,
    /// Reply that belonged to the stashed draft, restored with it on leaving.
    pub(super) stashed_reply: Option<ComposerReplyTo>,
    /// The "Edit Cover" file dialog, while it is up. It belongs to this edit:
    /// ending the edit, or starting another, drops the wait with it.
    pub(super) cover_pick: CoverPick,
    /// The "Edit Image" decode of the photo to edit, while it runs. It
    /// belongs to this edit like the cover dialog: ending the edit, or
    /// starting another, drops the decode with it.
    pub(super) image_decode: ImageDecode,
}

/// The full-size decode "Edit Image" waits for: not running, or running
/// as the task that holds its answer.
#[derive(Debug, Default)]
pub(super) enum ImageDecode {
    #[default]
    Idle,
    Decoding {
        _task: Task<()>,
    },
}

/// The file dialog of "Edit Cover" (tdesktop `VideoCoverUploader::choose`):
/// not up, or up with the task that waits for its answer.
#[derive(Debug, Default)]
pub(super) enum CoverPick {
    #[default]
    Idle,
    Picking {
        _task: Task<()>,
    },
}

/// One edit, told apart from every other (an edit cancelled and one started
/// on the same message are two).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EditId(u64);

impl EditId {
    pub(crate) fn next() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

impl EditMode {
    /// Whether the field (`markup`) or the file changed since the send that
    /// is out.
    pub(super) fn changed_since_sent(&self, markup: &str) -> bool {
        match &self.stage {
            EditStage::Sending { sent, .. } => {
                // Trimmed: that is what is sent, and Enter may leave its
                // newline in the field after the send.
                sent.markup.trim() != markup.trim() || sent.edit != self.edit.for_display()
            }
            EditStage::Editing
            | EditStage::ConfirmingCancel
            | EditStage::Waiting { .. }
            | EditStage::Deleting { .. } => false,
        }
    }

    /// The save landed with changes left over: the edit goes on, without
    /// the file that was just saved.
    pub(super) fn go_on_after_save(&mut self) {
        if let EditStage::Sending { sent, .. } = &self.stage {
            if self.edit.media_edit.replacement == sent.edit.media_edit.replacement {
                self.edit.media_edit.replacement = None;
                self.edit.media_edit.cover = None;
            }
            self.stage = EditStage::Editing;
        }
    }
}

/// Where an edit stands: being typed, asking "Cancel editing?", or sent and
/// waiting for TDLib's answer. The edit leaves edit mode on the answer
/// (`ok`); an error returns it to `Editing` with the text still in the
/// field. A sent edit cannot be cancelled: the answer decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum EditStage {
    Editing,
    /// The "Cancel editing?" box is open over the edit.
    ConfirmingCancel,
    /// Save was pressed while the replacement picture is being read: frame
    /// upkeep sends it when that very read lands. A read that fails or is
    /// dropped (another picture, a removed one) ends the wait with nothing
    /// sent, and so does closing the edit.
    Waiting {
        read: quill::composer::RenderJob,
        /// The field as it was when Save was pressed: that is what goes.
        asked: Box<AskedSave>,
    },
    Sending {
        request: quill::ids::RequestId,
        /// What went out, to tell what was changed since.
        sent: Box<SentEdit>,
    },
    /// The text was deleted and the delete box confirmed: `request` deletes
    /// the message. `ok`, or the message leaving, ends the edit; an error
    /// returns it to `Editing`.
    Deleting {
        request: quill::ids::RequestId,
    },
}

/// What the field held when Save was pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AskedSave {
    pub(super) text: quill::composer::FormattedText,
    pub(super) markup: String,
}

/// An edit and the field's markup as they were sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SentEdit {
    pub(super) edit: ComposerEdit,
    pub(super) markup: String,
}
