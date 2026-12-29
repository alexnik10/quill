//! Message menu, selection, links and per-message toggles in the history.
#![deny(clippy::indexing_slicing)]

use super::*;
use gpui_kit::*;
use quill::ids::ChatId;

/// What a right-press was over, for the message menu that opens in the same
/// event. The press owns its end: the task that drops it is held here, so a
/// press where no menu opened cannot hand its link or item to a later menu
/// at the same point.
#[derive(Default)]
pub(crate) enum RightPress {
    #[default]
    None,
    Pressed {
        position: Point<Pixels>,
        link: Option<quill::text::LinkTarget>,
        item: Option<quill::composer::ReplyItem>,
        _end: Task<()>,
    },
}

pub(crate) struct MessageUi {
    /// What floats over the window: the open context menu (a message's, a
    /// chat row's, the archive row's or a folder tab's) or the peek preview of
    /// a chat row. One value, so opening one closes the others.
    pub(super) menu: super::chat_list_state::ChatOverlay,
    /// Page, report and sticker-set dialogs of the message menu's extras.
    pub(super) menu_ui: super::message_menu_ui::MessageMenuUi,
    /// What the latest right-press was over (a link, a task or a poll
    /// option), until the press ends.
    pub(super) right_press: RightPress,
    /// TDLib's info / error text for a deep link, shown in this window's
    /// box (`DialogKind::DeepLinkInfo`): each window has its own, so a
    /// second link's text never replaces the first window's.
    pub(super) deep_link_info: Option<String>,
    /// The "Open this link?" box (`DialogKind::OpenLink`).
    pub(super) open_link_confirm: Option<super::entity_links::OpenLinkConfirm>,
    /// A clicked message entity (mention, hashtag, link…) waiting for
    /// render to act on it (`entity_links`).
    pub(super) pending_link: Option<super::entity_links::PendingLink>,
    /// A left press on a row that may become a drag selection, and the
    /// range it covers once it did (`selection_drag`).
    pub(super) selection_drag: super::selection_drag::SelectionDrag,
    /// Keyboard focus of the history while selecting: a row press or a
    /// drag moves focus here, so Space, Up and Down act on the rows and
    /// not on the composer (tdesktop focuses `HistoryInner`).
    pub(super) history_focus: FocusHandle,
    /// Screen-reader focus among the history's messages (`history_a11y`).
    pub(super) a11y: super::history_a11y::HistoryA11y,
    /// Phase 4.1: revealed text-entity spoilers, keyed by
    /// (chat id, message id, run index, is-caption block). Message ids are
    /// only unique within a chat, so the chat id is part of the key.
    pub(super) revealed: super::message_text::revealed::Revealed,
    /// B1: one-time custom keyboards the user already tapped
    /// (`(chat_id, message_id)`), hidden locally after use.
    pub(super) dismissed_keyboards: std::collections::HashSet<quill::ids::ChatMessage>,
    /// Keyboards the user hid with the composer's keyboard button.
    pub(super) collapsed_keyboards: std::collections::HashSet<quill::ids::ChatMessage>,
    /// A bot request button's share dialog (`DialogKind::RequestShare`).
    pub(super) request_share: Option<super::request_share::RequestShare>,
    /// "About These Ads" box (`DialogKind::SponsoredAbout`) is open.
    pub(super) sponsored_about: Option<super::sponsored_about::SponsoredAbout>,
    /// Sponsored message ids painted inside the history's viewport last
    /// frame, with the chat painted; reported to TDLib as viewed at the next
    /// frame start (`report_visible_sponsored`) when that chat is still open.
    pub(super) rendered_sponsored: std::rc::Rc<std::cell::RefCell<Vec<(ChatId, i64)>>>,
    /// The custom emoji card of this window: tapped, asked for, shown (it
    /// times itself out; a new tap of the same emoji starts the timer over).
    /// It shows here, over the window of the tap; the session keeps the
    /// answer under the request that asked until this window takes it.
    pub(super) custom_emoji: super::custom_emoji_card::CustomEmojiCard,
    /// B4: poll voter-list viewer.
    pub(super) poll_voters_dialog: Option<PollVotersDialog>,
    /// B15: the inline "Add an Option" panel (`addPollOption`).
    pub(super) poll_add_option: Option<PollAddOption>,
    /// The message menu's "Add Fact Check" / "Edit Fact Check" dialog.
    pub(super) fact_check_dialog: Option<super::fact_check::FactCheckDialog>,
    /// Saved Messages: "Add Name" / "Edit Name" for a tag, in the window
    /// whose tag menu asked.
    pub(super) saved_tag_dialog: Option<super::saved_sublists::SavedTagDialog>,
}

impl MessageUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<QuillApp>) -> Self {
        let history_focus = cx.focus_handle().tab_stop(true);
        let a11y = super::history_a11y::HistoryA11y::new(&history_focus, window, cx);
        Self {
            menu: Default::default(),
            menu_ui: super::message_menu_ui::MessageMenuUi::new(window, cx),
            right_press: RightPress::None,
            deep_link_info: None,
            open_link_confirm: None,
            pending_link: None,
            selection_drag: Default::default(),
            history_focus,
            a11y,
            revealed: Default::default(),
            dismissed_keyboards: std::collections::HashSet::new(),
            collapsed_keyboards: std::collections::HashSet::new(),
            request_share: None,
            sponsored_about: None,
            rendered_sponsored: Default::default(),
            custom_emoji: Default::default(),
            poll_voters_dialog: None,
            poll_add_option: None,
            fact_check_dialog: None,
            saved_tag_dialog: None,
        }
    }
}

/// Nothing to say: its state is the account's only app-side.
/// The Block from replies box keeps its target in the session
/// (`users_state.replies_block`), which goes to the background with the
/// account, and the Instant View reader in `messages.instant_view`, closed here
/// so it does not come back over the restored screen.
impl super::on_screen::Farewell for MessageUi {
    fn farewell(
        app: &mut super::app::QuillApp,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<super::app::QuillApp>,
    ) {
        super::emoji_effect::forget_account_notes();
        if app
            .session()
            .is_some_and(|session| session.messages.message_report.is_some())
        {
            app.close_message_report(window, cx);
        }
        if let Some(session) = app.session_mut() {
            session.messages.instant_view = None;
        }
        if app
            .session()
            .is_some_and(|session| session.users_state.replies_block.is_some())
        {
            app.close_replies_block(cx);
        }
    }
}
