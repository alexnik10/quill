//! The shared-media gallery's row menu and multi-select (tdesktop
//! `Info::Media::ListWidget`): a right click offers Go to message, Cancel
//! download or Show in folder, Forward, Delete and Select; ticked rows get a
//! header with "N selected", Forward, Delete and Clear. Forward and Delete
//! reuse the chat's forward picker and delete box, and only what TDLib allows
//! for every ticked message (`messageProperties`) is offered.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::status_note::StatusNote;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::composer::ForwardDraft;
use quill::ids::{ChatId, FileId, MessageId};
use quill::lang::{keys, tr};
use quill::state::{
    MediaMenuFacts, MediaMenuItem, MenuFileView, SelectedMedia, SharedMediaAction, SharedMediaItem,
    SharedMediaState, SharedMediaTab, media_menu_items,
};
use quill::telegram::envelope::MessageActions;

/// What makes a gallery row ask for its message's actions.
#[derive(Clone, Copy)]
enum AskFor {
    Hover,
    Tick,
}

/// What a row's ask does to the session's menu facts.
#[derive(Debug, PartialEq, Eq)]
enum Ask {
    None,
    /// Ask again, keeping an answer already held.
    Refresh,
    /// Forget a refusal and ask.
    Fresh,
}

impl AskFor {
    fn ask(self, known: &quill::state::MenuActions, chat: ChatId, message: MessageId) -> Ask {
        if known.is_asked(chat, message) {
            return Ask::None;
        }
        match (self, known.is_failed(chat, message)) {
            (Self::Hover, true) => Ask::None,
            (Self::Hover, false) => Ask::Refresh,
            (Self::Tick, _) => Ask::Fresh,
        }
    }
}

#[cfg(test)]
mod ask_tests {
    use super::{Ask, AskFor};
    use quill::ids::{ChatId, MessageId, RequestId};
    use quill::state::MenuActions;

    #[test]
    fn a_refusal_stops_the_hover_but_a_tick_asks_again() {
        let (chat, message) = (ChatId(1), MessageId(2));
        let mut known = MenuActions::default();
        assert_eq!(AskFor::Hover.ask(&known, chat, message), Ask::Refresh);
        known.asked(chat, message, RequestId(1));
        assert_eq!(AskFor::Tick.ask(&known, chat, message), Ask::None);
        known.fail(chat, message, RequestId(1));
        assert_eq!(AskFor::Hover.ask(&known, chat, message), Ask::None);
        assert_eq!(AskFor::Tick.ask(&known, chat, message), Ask::Fresh);
    }
}

impl QuillApp {
    fn shared_media_gallery_mut(&mut self) -> Option<&mut SharedMediaState> {
        if self.live.is_some() {
            self.live
                .as_mut()
                .map(|live| &mut live.driver.session.media.shared_media)
        } else {
            self.demo_session
                .as_mut()
                .map(|session| &mut session.media.shared_media)
        }
    }

    /// The account and chat the open gallery shows.
    fn shared_media_gallery_owner(&self) -> Option<quill::ids::AccountChat> {
        let session = self.session()?;
        Some(quill::ids::AccountChat::new(
            session.account.clone(),
            session.media.shared_media.chat_id()?,
        ))
    }

    /// What TDLib last said `message_id` may do, when it was asked for this
    /// chat's message.
    fn shared_media_actions(&self, message_id: MessageId) -> Option<MessageActions> {
        let session = self.session()?;
        let chat = session.media.shared_media.chat_id()?;
        session.messages.menu_actions.get(chat, message_id)
    }

    /// Ask what a hovered row allows, so its menu and a tick know before
    /// they are used. The answer lands in the session a moment later.
    fn shared_media_hover(
        &mut self,
        message_id: MessageId,
        hovered: bool,
        _cx: &mut Context<Self>,
    ) {
        if hovered && self.shared_media_actions(message_id).is_none() {
            self.ask_shared_media_actions(message_id, AskFor::Hover);
        }
    }

    /// Ask what a row allows, unless an ask is out for it. After TDLib
    /// refused, a hover does not ask again (it would on every pass); a tick
    /// does, once, since it needs the answer for Forward and Delete.
    fn ask_shared_media_actions(&mut self, message_id: MessageId, why: AskFor) {
        let Some(chat) = self
            .session()
            .and_then(|session| session.media.shared_media.chat_id())
        else {
            return;
        };
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let known = &live.driver.session.messages.menu_actions;
        match why.ask(known, chat, message_id) {
            Ask::None => {}
            Ask::Refresh => {
                let _ = live.driver.refresh_message_menu_actions(chat, message_id);
            }
            // The refusal is forgotten first, so the new ask is recorded.
            Ask::Fresh => {
                let _ = live.driver.fetch_message_menu_actions(chat, message_id);
            }
        }
    }

    pub(super) fn shared_media_hover_listener(
        &self,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let owner = cx.entity().downgrade();
        move |hovered, _, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.shared_media_hover(message_id, *hovered, cx);
            });
        }
    }

    pub(super) fn shared_media_selecting(&self) -> bool {
        self.session()
            .is_some_and(|session| !session.media.shared_media.selection.is_empty())
    }

    pub(super) fn shared_media_is_selected(&self, message_id: MessageId) -> bool {
        self.session()
            .is_some_and(|session| session.media.shared_media.is_selected(message_id))
    }

    /// A click on a row or tile while rows are ticked ticks or unticks it.
    pub(super) fn toggle_shared_media_selection(
        &mut self,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        let known = self.shared_media_actions(message_id);
        let entry = SelectedMedia::from_actions(message_id, known.as_ref());
        if let Some(state) = self.shared_media_gallery_mut() {
            state.toggle_selected(entry);
        }
        // A row ticked before TDLib answered asks for its own properties; the
        // answer lands on the ticked entry by message id.
        if known.is_none() {
            self.ask_shared_media_actions(message_id, AskFor::Tick);
        }
        cx.notify();
    }

    fn clear_shared_media_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = self.shared_media_gallery_mut() {
            state.clear_selection();
        }
        cx.notify();
    }

    pub(super) fn shared_media_menu_facts(&self, item: &SharedMediaItem) -> MediaMenuFacts {
        let Some(session) = self.session() else {
            return MediaMenuFacts::default();
        };
        let chat = session.media.shared_media.chat_id();
        let actions = self.shared_media_actions(item.message_id);
        let downloading = item.file.0 != 0
            && (session
                .media
                .downloads
                .is_downloading(item.file.0, &session.media.files)
                || session.requests.has_download(item.file));
        let on_disk = session.has_local_file(item.file);
        let protected = chat.is_some_and(|chat| session.chat_has_protected_content(chat));
        let gallery = &session.media.shared_media;
        let can_forward = actions.is_some_and(|a| a.can_be_forwarded);
        let can_delete = actions
            .is_some_and(|a| a.can_be_deleted_only_for_self || a.can_be_deleted_for_all_users);
        // Show in folder is for documents, not for photos and videos in the cache.
        let document_tab = !matches!(
            gallery.active_tab,
            SharedMediaTab::Media
                | SharedMediaTab::Photos
                | SharedMediaTab::Videos
                | SharedMediaTab::Gifs
        );
        MediaMenuFacts {
            is_message: item.action == SharedMediaAction::Message,
            file: if downloading {
                MenuFileView::Downloading
            } else if document_tab
                && on_disk
                && !protected
                && actions.is_none_or(|a| a.can_be_saved)
            {
                MenuFileView::OnDisk
            } else {
                MenuFileView::Remote
            },
            can_forward,
            can_delete,
            selected: session.media.shared_media.is_selected(item.message_id),
            // tdesktop `hasSelectRestriction`: nothing to forward or delete.
            can_select: actions.is_none_or(|_| can_forward || can_delete),
            group_can_forward: gallery.can_forward_selection(),
            group_can_delete: gallery.can_delete_selection(),
            can_preview: gallery.active_tab == SharedMediaTab::Files,
        }
    }

    /// The right-click menu of a message row or tile.
    pub(super) fn shared_media_context_menu(
        &self,
        item: &SharedMediaItem,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let facts = self.shared_media_menu_facts(item);
        let (message_id, file) = (item.message_id, item.file);
        let owner = cx.entity().downgrade();
        // The chat the menu was built for: a click acts on it only while
        // the gallery still shows it.
        let built_for = self.shared_media_gallery_owner();
        move |mut menu, window, _| {
            let mut facts = facts;
            facts.can_preview &= window.can_preview_files();
            for kind in media_menu_items(&facts) {
                let owner = owner.clone();
                let built_for = built_for.clone();
                menu = menu.item(PopupMenuItem::new(menu_label(kind)).on_click(
                    move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            if built_for.is_none() || this.shared_media_gallery_owner() != built_for
                            {
                                return;
                            }
                            this.shared_media_menu_action(kind, message_id, file, window, cx);
                        });
                    },
                ));
            }
            menu
        }
    }

    pub(super) fn shared_media_menu_action(
        &mut self,
        kind: MediaMenuItem,
        message_id: MessageId,
        file: FileId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_id) = self
            .session()
            .and_then(|session| session.media.shared_media.chat_id())
        else {
            return;
        };
        match kind {
            MediaMenuItem::GoToMessage => self.jump_to_shared_media_item_ui(message_id, cx),
            MediaMenuItem::CancelDownload => self.cancel_media_download(file, cx),
            MediaMenuItem::QuickLook => self.preview_downloaded_file(file, window, cx),
            MediaMenuItem::ShowInFolder => self.reveal_downloaded_file(file, cx),
            MediaMenuItem::Forward => {
                self.begin_forward_one(chat_id, message_id, false, window, cx)
            }
            MediaMenuItem::Delete => {
                let entry = SelectedMedia::from_actions(
                    message_id,
                    self.shared_media_actions(message_id).as_ref(),
                );
                if entry.can_delete {
                    self.confirm_delete_ids(
                        chat_id,
                        vec![message_id],
                        entry.can_revoke,
                        window,
                        cx,
                    );
                }
            }
            MediaMenuItem::Select => self.toggle_shared_media_selection(message_id, cx),
            MediaMenuItem::ForwardSelected => self.forward_shared_media_selection(window, cx),
            MediaMenuItem::DeleteSelected => self.delete_shared_media_selection(window, cx),
            MediaMenuItem::ClearSelection => self.clear_shared_media_selection(cx),
        }
    }

    /// The header over a ticked gallery: "N selected" with Forward, Delete
    /// and Clear. Forward and Delete show only when every ticked message
    /// allows it.
    pub(super) fn shared_media_selection_bar(
        &self,
        tab: SharedMediaTab,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.session()?.media.shared_media;
        let count = state.selection.len();
        if count == 0 {
            return None;
        }
        let (can_forward, can_delete) =
            (state.can_forward_selection(), state.can_delete_selection());
        Some(
            div()
                .id("shared-media-selection-bar")
                .debug_selector(|| "shared-media-selection-bar".to_owned())
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(tab.selection_title(count)),
                )
                .child(
                    Button::new("shared-media-forward")
                        .label(tr(keys::CONTEXT_FORWARD_MSG))
                        .primary()
                        .small()
                        .disabled(!can_forward)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.forward_shared_media_selection(window, cx);
                        })),
                )
                .child(
                    Button::new("shared-media-delete")
                        .label(tr(keys::BOX_DELETE))
                        .small()
                        .disabled(!can_delete)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.delete_shared_media_selection(window, cx);
                        })),
                )
                .child(
                    div()
                        .debug_selector(|| "shared-media-clear".to_owned())
                        .child(
                            Button::new("shared-media-clear")
                                .label(tr(keys::Q_OPS_CLEAR))
                                .ghost()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_shared_media_selection(cx);
                                })),
                        ),
                )
                .into_any_element(),
        )
    }

    fn forward_shared_media_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.session().map(|s| &s.media.shared_media) else {
            return;
        };
        let (Some(chat_id), true) = (state.chat_id(), state.can_forward_selection()) else {
            return;
        };
        // The chat's own selection stays: its draft is not replaced.
        if self.share.forward.is_some() && !self.share.forward.picker_open() {
            self.set_note(StatusNote::error(tr(
                keys::Q_OPS_FINISH_THE_CHAT_SELECTION_FIRST,
            )));
            cx.notify();
            return;
        }
        let draft = ForwardDraft {
            from_chat_id: chat_id,
            from_topic: self.open_topic_id(chat_id),
            message_ids: state.selected_ids(),
            send_copy: false,
            remove_caption: false,
            topic_id: None,
            range_anchor: None,
        };
        self.share.forward.begin_selection(draft);
        self.clear_shared_media_selection(cx);
        self.open_forward_picker(window, cx);
    }

    fn delete_shared_media_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.session().map(|s| &s.media.shared_media) else {
            return;
        };
        let (Some(chat_id), true) = (state.chat_id(), state.can_delete_selection()) else {
            return;
        };
        let (ids, revoke) = (state.selected_ids(), state.can_revoke_selection());
        self.confirm_delete_ids(chat_id, ids, revoke, window, cx);
    }
}

fn menu_label(kind: MediaMenuItem) -> String {
    match kind {
        MediaMenuItem::GoToMessage => tr(keys::Q_OPS_GO_TO_MESSAGE),
        MediaMenuItem::CancelDownload => tr(keys::Q_OPS_CANCEL_DOWNLOAD),
        MediaMenuItem::QuickLook => tr(keys::Q_OPS_QUICK_LOOK),
        MediaMenuItem::ShowInFolder if cfg!(target_os = "macos") => tr(keys::Q_AV_SHOW_IN_FINDER),
        MediaMenuItem::ShowInFolder => tr(keys::Q_AV_SHOW_IN_FOLDER),
        MediaMenuItem::Forward => tr(keys::CONTEXT_FORWARD_MSG),
        MediaMenuItem::Delete => tr(keys::BOX_DELETE),
        MediaMenuItem::Select => tr(keys::CONTEXT_SELECT_MSG),
        MediaMenuItem::ForwardSelected => tr(keys::CONTEXT_FORWARD_SELECTED),
        MediaMenuItem::DeleteSelected => tr(keys::CONTEXT_DELETE_SELECTED),
        MediaMenuItem::ClearSelection => tr(keys::CONTEXT_CLEAR_SELECTION),
    }
    .to_string()
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "shared_media_select_tests.rs"]
mod tests;
