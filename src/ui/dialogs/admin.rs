use super::super::admin_state::TypingSearch;
use super::super::app::QuillApp;
use super::super::group_search::SearchBox;
use gpui_kit::component::input::TextareaState;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::telegram::envelope::ChatAdminRights;
/// Phase D3b: admin management, shown as a box over the window
/// (`admin_boxes.rs`). Three flows share one slot:
/// - `Promote`: member picker (search + member list from
///   `getSupergroupMembers`) followed by the rights checkboxes; the
///   checkboxes start with every right enabled (mirrors the official
///   clients' "all rights" default).
/// - `EditRights`: rights checkboxes for an existing administrator,
///   pre-filled from `Session::admin_rights` once the `getChatMember`
///   lookup lands (`rights` stays `None` until then).
/// - `DemoteConfirm`: demote confirmation for one administrator.
pub struct AdminDialog {
    pub(crate) chat_id: ChatId,
    pub(crate) kind: AdminDialogKind,
    /// The last Submit: the box closes on its answer, stays on its error.
    pub(crate) submit: quill::state::Submit,
}

pub enum AdminDialogKind {
    Promote {
        search_input: Entity<TextareaState>,
        /// Typing in `search_input` searches once it pauses.
        typing: TypingSearch,
        rights: ChatAdminRights,
        selected_user: Option<i64>,
        /// Hand focus to the search field once the dialog has mounted.
        focus_on_mount: bool,
        /// The query last sent: the list shown is its page (Recent when
        /// empty), not whatever the field holds while typing.
        searched: String,
    },
    EditRights {
        user_id: i64,
        rights: Option<ChatAdminRights>,
    },
    DemoteConfirm {
        user_id: i64,
    },
}

impl AdminDialog {
    pub(crate) fn promote(
        window: &mut Window,
        cx: &mut Context<QuillApp>,
        chat_id: ChatId,
        rights: ChatAdminRights,
    ) -> Self {
        let search_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::Q_REST_SEARCH_MEMBERS))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        Self {
            chat_id,
            submit: Default::default(),
            kind: AdminDialogKind::Promote {
                typing: QuillApp::typing_search(&search_input, SearchBox::Promote, window, cx),
                search_input,
                rights,
                selected_user: None,
                focus_on_mount: true,
                searched: String::new(),
            },
        }
    }

    pub(crate) fn edit_rights(
        chat_id: ChatId,
        user_id: i64,
        rights: Option<ChatAdminRights>,
    ) -> Self {
        Self {
            chat_id,
            submit: Default::default(),
            kind: AdminDialogKind::EditRights { user_id, rights },
        }
    }

    pub(crate) fn demote_confirm(chat_id: ChatId, user_id: i64) -> Self {
        Self {
            chat_id,
            submit: Default::default(),
            kind: AdminDialogKind::DemoteConfirm { user_id },
        }
    }
}
