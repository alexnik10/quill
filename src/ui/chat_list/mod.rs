//! chat-list behavior: tabs, folders, select mode, archive/pin/unread, community hub.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::app::{ChatListFilter, PaneMode};
use super::chat_row::{
    ChatListItem, chat_list_caption, chat_list_skeleton_row, chat_row_has_tags, chat_row_height,
    static_chat_row,
};
use super::chat_row::{FolderTagContext, PinnedChatDrag};
use super::notifications::notification_settings_json;
use super::*;
use crate::ui::chat_list::pictures::ListForm;
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::*;
use gpui_kit::gpui::Size as ItemSize;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::auth::AuthView;
use quill::community_mode;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::state::{ChatSummary, RequestPurpose, Session};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{
    AuthorizationState, ChatKind, ChatNotificationSettings, MUTE_FOREVER,
};
use quill::telegram::requests_privacy::PrivacySettingKey;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

pub(super) fn apply_ready_mute_archive(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    seq: &AtomicU64,
) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let muted = ChatNotificationSettings::default().with_mute_for(MUTE_FOREVER);
    let jsons = [
        format!(
            r#"{{"@type":"updateChatNotificationSettings","chat_id":11,"notification_settings":{}}}"#,
            notification_settings_json(&muted)
        ),
        r#"{"@type":"updateChatPosition","chat_id":12,"position":{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"0","is_pinned":false}}"#
            .to_string(),
        r#"{"@type":"updateChatRemovedFromList","chat_id":12,"chat_list":{"@type":"chatListMain"}}"#
            .to_string(),
        r#"{"@type":"updateChatPosition","chat_id":12,"position":{"@type":"chatPosition","list":{"@type":"chatListArchive"},"order":"20","is_pinned":false}}"#
            .to_string(),
        r#"{"@type":"updateChatAddedToList","chat_id":12,"chat_list":{"@type":"chatListArchive"}}"#
            .to_string(),
    ];
    for json in jsons {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

/// Slice CL3: chat-list screenshot fixture — chat 11 (private) carries
/// 2 unread mentions (the @ badge; the single-digit main counter hides
/// per TGX `setCounter`), chat 12 (private) carries an unread reaction
/// (the ♥ badge) and is muted + blocked so the badge dims and its row
/// menu offers Unblock. Chat 11 is reportable and unblocked, so the row
/// menu (opened on chat 11) shows Report / Block user.
/// All injected through the normal reducer, no live Telegram.
pub(super) fn apply_ready_chat_list_3(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    seq: &AtomicU64,
) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let jsons = [
        r#"{"@type":"updateChatUnreadMentionCount","chat_id":11,"unread_mention_count":2}"#
            .to_string(),
        r#"{"@type":"updateChatUnreadReactionCount","chat_id":12,"unread_reaction_count":1}"#
            .to_string(),
    ];
    for json in jsons {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
    // Capability flags TDLib sends on real chats but the demo seed
    // doesn't carry — set directly like the CL1 fixture does.
    if let Some(chat) = session.chats.get_mut(&11) {
        chat.can_be_deleted_only_for_self = true;
        chat.can_be_reported = true;
    }
    if let Some(chat) = session.chats.get_mut(&12) {
        chat.blocked = true;
        chat.notification_settings =
            ChatNotificationSettings::default().with_mute_for(MUTE_FOREVER);
    }
}

pub(super) fn apply_ready_pin(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let extra = session.request(RequestPurpose::PinChatMessage, Some(ChatId(11)));
    let jsons = [
        format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
        r#"{"@type":"updateMessageIsPinned","chat_id":11,"message_id":101,"is_pinned":true}"#
            .to_string(),
    ];
    for json in jsons {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

impl QuillApp {
    /// Slice CL: the long-press delay before the peek preview opens
    /// (600 ms keeps quick taps unmistakably clicks).
    pub(super) const CHAT_PREVIEW_LONG_PRESS: Duration = Duration::from_millis(600);

    pub(super) fn select_listed_chat(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_chat_with(chat_id, false, window, cx);
    }

    /// Open `chat_id` as the conversation. `thread_switch` moves a resolved
    /// comment thread into its discussion group (the driver keeps the
    /// thread) instead of selecting the chat from scratch.
    pub(super) fn select_chat_with(
        &mut self,
        chat_id: ChatId,
        thread_switch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = super::chat_window::ChatOpen::new(chat_id);
        let open = if thread_switch {
            open.thread_switch(None)
        } else {
            open
        };
        self.select_chat_request(open, window, cx);
    }

    /// Show `open`'s chat in the window it belongs to
    /// (`route_chat_open`), landing on what the request carries. Returns
    /// whether the window in place opened it.
    pub(super) fn select_chat_request(
        &mut self,
        open: super::chat_window::ChatOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // An agent driving the window opens granted chats only.
        if !self.agent_may_open(open.chat_id) {
            return false;
        }
        let Some(open) = self.route_chat_open(open, cx) else {
            return false;
        };
        if self.newsfeed.is_open() {
            self.close_newsfeed_view(cx);
        }
        let super::chat_window::ChatOpen {
            chat_id,
            thread_switch,
            thread,
            open_at,
            reply,
            topic,
            carry,
        } = open;
        self.flush_leaving_draft(cx);
        // A reply aimed at this chat from another one survives the draft
        // restore below ("Reply in Another Chat").
        // It rides in the request from another window, or waits in this
        // window's composer.
        let carried_reply = reply
            .or_else(|| self.chat_ui.reply().cloned())
            .filter(|reply| reply.target_chat == Some(chat_id));
        // A thread resolved in a chat window moves here with its chat.
        if let Some(thread) = thread
            && let Some(live) = self.live.as_mut()
        {
            live.driver.session.threads.thread = Some(thread);
            live.driver.session.view_generation.bump();
        }
        // Choosing a chat from the list ends the peek at it.
        self.history.forum_peek = crate::ui::history_state::ForumPeek::Off;
        self.close_sidebar_drawer(window, cx);
        // A chat opened from anywhere (a link, a notification) shows over
        // Settings' place.
        self.close_settings();
        self.enter_chat_ui(chat_id, cx);
        // Any direct chat open outside Newsfeed clears any stale Newsfeed
        // return target (even re-selecting the same chat from the chat list);
        // Newsfeed-originated opens install their new return point via carry.
        if self.windows.scope.is_none() {
            self.chat_ui.newsfeed_return = None;
        }
        // Voice notes and music keep playing across chats (the player bar
        // follows, as in Telegram Desktop).
        self.leave_gifs_here(self.open_chat_id());
        self.leave_sticker_chat(
            None,
            self.open_chat_id(),
            super::sticker_player::Leaving::Chat,
            cx,
        );
        if self.gif_panel_open() {
            self.close_gif_panel(cx);
        }
        if self.sticker_panel_open() {
            if let Some(live) = self.live.as_mut() {
                live.driver.close_sticker_panel();
            } else if let Some(session) = self.demo_session.as_mut() {
                session.stickers.stickers.close();
            }
        }
        // The open chat chosen again, with no reply thread or topic over
        // its history to leave.
        let reselect = !thread_switch
            && open_at.is_none()
            && !self.thread_active()
            && self.session().is_some_and(|s| {
                s.open_chat_id() == Some(chat_id) && s.open_forum_topic().is_none()
            });
        let open = self.chat_open_at(chat_id, open_at);
        if let Some(live) = self.live.as_mut() {
            let driver = &mut live.driver;
            let result = if thread_switch {
                driver.switch_to_thread_chat()
            } else {
                driver.select_chat_open(chat_id, open)
            };
            self.set_note(match result {
                Ok(_) => StatusNote::default(),
                Err(_) => StatusNote::error(tr(keys::Q_CHATLIST_COULD_NOT_OPEN_CHAT)),
            });
        } else if let Some(session) = self.demo_session.as_mut() {
            // The demo history is all in memory and never trimmed
            // (`Session::keep_all_histories`): a saved position is in the
            // window already.
            session.open_chat(chat_id);
            if let quill::state::HistoryOpen::Message(message_id) = open {
                session.begin_jump_from(message_id, quill::state::JumpOrigin::Outside);
            }
        }
        if reselect {
            self.reselect_open_chat(cx);
        }
        self.restore_open_draft(window, cx);
        if carried_reply.is_some() {
            self.chat_ui.set_reply(carried_reply);
        }
        let text = self.composer.read(cx).value().to_string();
        self.sync_composer_typing(&text);
        // Telegram Desktop's info column follows the open chat.
        if self
            .session()
            .is_some_and(|s| s.users_state.open_info_panel.is_some())
        {
            match self.session().and_then(|s| s.chat_info_target(chat_id)) {
                Some(target) => self.open_info_panel_target(target, window, cx),
                None => self.close_info_panel(cx),
            }
        }
        if let Some(topic) = topic {
            self.select_topic_ui(topic, cx);
        }
        self.apply_open_carry(chat_id, carry, Some(window), cx);
        cx.notify();
        true
    }

    /// Slice G10: open the communities hub dialog (side-menu entry).
    pub(super) fn open_community_hub(&mut self, cx: &mut Context<Self>) {
        self.admin.community.hub_open = true;
        self.open_box(crate::ui::shell::DialogKind::CommunityHub);
        cx.notify();
    }

    pub(super) fn close_community_hub(&mut self, cx: &mut Context<Self>) {
        self.admin.community.hub_open = false;
        cx.notify();
    }

    /// Parity slice `parity:communities-chatlist-mode`: enter community
    /// chat-list mode from the hub's "View chats" button. Replaces any
    /// folder tab / category filter (like `Archived` does); fires
    /// `getCommunityFullInfo` so membership resolves for communities
    /// never opened in the info panel (deduped by the driver).
    pub(super) fn enter_community_chat_list_mode(
        &mut self,
        community_id: i64,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.tab = SidebarTab::Chats;
        self.set_chat_list_view(ChatListFilter::Community(community_id), None);
        if let Some(live) = self.live.as_mut()
            && let Err(err) = live.driver.get_community_full_info(community_id)
        {
            self.set_note(StatusNote::error(user_error_for(
                keys::Q_NOTES_FAILED_COMMUNITY_INFO,
                &err,
            )));
        }
        cx.notify();
    }

    /// Parity slice `parity:communities-chatlist-mode`: leave the mode
    /// (banner ✕). Selecting a folder tab or the Unread/Archived tabs
    /// also exits it — they overwrite `chat_filter`.
    pub(super) fn exit_community_chat_list_mode(&mut self, cx: &mut Context<Self>) {
        if matches!(self.chat_list.view.filter(), ChatListFilter::Community(_)) {
            self.set_chat_list_view(ChatListFilter::All, self.chat_list.view.folder());
            cx.notify();
        }
    }

    /// Parity slice `parity:communities-chatlist-mode`: the mode banner
    /// under the folder tabs — the community name plus an ✕ that exits
    /// the mode (kit `Button`, same treatment as the CL3 select bar).
    pub(super) fn community_mode_banner(
        &self,
        community_id: i64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let name = self
            .session()
            .and_then(|s| s.groups.communities.get(&community_id))
            .map(|c| c.name.clone())
            .unwrap_or_else(|| tr(keys::Q_CHATLIST_COMMUNITY).to_string());
        div()
            .id("community-mode-banner")
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().accent.opacity(0.12))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .font_semibold()
                    .child(format!("👥 {name}")),
            )
            .child(
                Button::new("community-mode-clear")
                    .label("✕")
                    .ghost()
                    .accessibility_label(tr(keys::Q_CHATLIST_SHOW_ALL_CHATS))
                    .tooltip(tr(keys::Q_CHATLIST_SHOW_ALL_CHATS))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.exit_community_chat_list_mode(cx);
                    })),
            )
    }

    /// Parity slice `parity:communities-chatlist-mode`: the folder tabs
    /// plus the mode banner directly underneath when the mode is active
    /// (the banner's ✕ exits the mode).
    pub(super) fn folder_tabs_with_community_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // "Tabs on the left": the folders live in the column beside the
        // list, so only the community banner stays here.
        let tabs = (!self.folder_rail_active()).then(|| self.folder_tabs(cx));
        if let ChatListFilter::Community(community_id) = self.chat_list.view.filter() {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(tabs)
                .child(self.community_mode_banner(community_id, cx))
                .into_any_element()
        } else {
            tabs.map(IntoElement::into_any_element)
                .unwrap_or_else(|| div().into_any_element())
        }
    }

    /// Slice CL3: multi-select mode — enter with one chat checked (from
    /// the row-menu "Select" item).
    pub(super) fn enter_select_mode(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        self.drop_unlisted_selection();
        self.chat_list.selected.insert(chat_id.0);
        cx.notify();
    }

    /// Slice CL3: leave multi-select mode, clearing the checks.
    pub(super) fn exit_select_mode(&mut self, cx: &mut Context<Self>) {
        self.chat_list.selected.clear();
        cx.notify();
    }

    /// Slice CL3: toggle one row's check in multi-select mode; the last
    /// uncheck exits the mode.
    pub(super) fn toggle_chat_selected(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        self.drop_unlisted_selection();
        if !self.chat_list.selected.remove(&chat_id.0) {
            self.chat_list.selected.insert(chat_id.0);
        }
        cx.notify();
    }

    /// Slice CL3: "Select unread" — check every listed chat with unread
    /// messages or a marked-as-unread flag (TGX `ChatsController`
    /// select-unread): the rows of the folder or category shown, the
    /// archive's where it is listed. A chat outside them is not checked.
    pub(super) fn select_unread_chats(&mut self, cx: &mut Context<Self>) {
        // Collect first: the listed chats borrow `self`, so the ids must be
        // owned before touching `selected`.
        let unread: Vec<i64> = self
            .listed_main_chats()
            .into_iter()
            .chain(self.listed_archived_chats())
            .filter(|chat| chat.is_unread())
            .map(|chat| chat.id.0)
            .collect();
        self.drop_unlisted_selection();
        for id in unread {
            self.chat_list.selected.insert(id);
        }
        cx.notify();
    }

    /// Slice CL3: bulk pin for the selection, all-or-nothing like TGX:
    /// if any selected chat is unpinned, pin all; otherwise unpin all.
    /// Reuses `toggle_chat_pin` (with its rollback note) per chat that
    /// still needs the change.
    pub(super) fn toggle_selected_pins(&mut self, cx: &mut Context<Self>) {
        let chats = self.selected_chat_pin_states();
        let pin_all = chats.iter().any(|(_, pinned)| !pinned);
        for (id, pinned) in chats {
            if pinned != pin_all && !self.try_toggle_chat_pin(id, cx) {
                // The limit box is up: the rest would only ask it again.
                break;
            }
        }
        self.chat_list.selected.clear();
        cx.notify();
    }

    /// Slice CL3: bulk mark-as-read for the selection, reusing the
    /// single-chat mark-read path (`toggle_chat_marked_as_unread`
    /// does the TGX `viewMessages` flow when there is unread state).
    pub(super) fn mark_selected_read(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<ChatId> = self.selected_chat_ids();
        for id in ids {
            // `toggle_chat_marked_as_unread` is a genuine toggle: calling it
            // on a fully-read chat would mark it *unread* — never do that
            // under a "Read" button.
            let unread = self
                .session()
                .and_then(|s| s.chats.get(&id.0))
                .is_some_and(|chat| chat.is_unread());
            if unread {
                self.toggle_chat_marked_as_unread(id, cx);
            }
        }
        self.chat_list.selected.clear();
        cx.notify();
    }

    /// Slice CL3: bulk mute for the selection, all-or-nothing like TGX:
    /// if any selected chat is unmuted, mute all; otherwise unmute all.
    /// Reuses `apply_chat_mute` (mute-forever / unmute, like the row menu)
    /// per chat that still needs the change.
    pub(super) fn toggle_selected_mute(&mut self, cx: &mut Context<Self>) {
        let chats: Vec<(ChatId, bool)> = self
            .selected_chat_ids()
            .into_iter()
            .map(|id| {
                let muted = self.session().is_some_and(|s| {
                    s.chats
                        .get(&id.0)
                        .is_some_and(|chat| s.effective_muted(chat))
                });
                (id, muted)
            })
            .collect();
        let mute_all = chats.iter().any(|(_, muted)| !muted);
        for (id, muted) in chats {
            if muted != mute_all {
                self.apply_chat_mute(id, if mute_all { MUTE_FOREVER } else { 0 }, cx);
            }
        }
        self.chat_list.selected.clear();
        cx.notify();
    }

    /// Slice CL3: bulk archive for the selection, all-or-nothing like
    /// TGX: if any selected chat is unarchived, archive all; otherwise
    /// unarchive all. Reuses `toggle_archive` per chat that still needs
    /// the change.
    pub(super) fn toggle_selected_archive(&mut self, cx: &mut Context<Self>) {
        let chats: Vec<(ChatId, bool)> = self
            .selected_chat_ids()
            .into_iter()
            .map(|id| {
                let archived = self
                    .session()
                    .and_then(|s| s.chats.get(&id.0))
                    .is_some_and(|chat| chat.in_archive());
                (id, archived)
            })
            .collect();
        let archive_all = chats.iter().any(|(_, archived)| !archived);
        for (id, archived) in chats {
            if archived != archive_all {
                self.toggle_archive(id, cx);
            }
        }
        self.chat_list.selected.clear();
        cx.notify();
    }

    /// Slice CL3: per-selected-chat pin state, honoring the pinned flag
    /// of the list the chat actually sits in (main vs archive).
    pub(super) fn selected_chat_pin_states(&self) -> Vec<(ChatId, bool)> {
        self.selected_chat_ids()
            .into_iter()
            .map(|id| {
                let pinned = self
                    .session()
                    .and_then(|s| s.chats.get(&id.0))
                    .is_some_and(|chat| {
                        if chat.in_archive() {
                            chat.archive_is_pinned()
                        } else {
                            chat.is_pinned()
                        }
                    });
                (id, pinned)
            })
            .collect()
    }

    /// Slice CL3: bulk delete — confirms first, like the single-chat
    /// row-menu path.
    pub(super) fn delete_selected_chats(&mut self, cx: &mut Context<Self>) {
        // The chats to delete are the ones selected now, carried by the
        // action.
        let ids = self.selected_chat_ids();
        if !ids.is_empty() {
            self.open_group_confirm(
                GroupConfirmAction::RemoveSelectedChats { ids, revoke: false },
                cx,
            );
        }
    }

    pub(super) fn open_chats_tab(&mut self, cx: &mut Context<Self>) {
        self.chat_list.tab = SidebarTab::Chats;
        cx.notify();
    }

    pub(super) fn open_contacts_tab(&mut self, cx: &mut Context<Self>) {
        self.chat_list.show_tab(SidebarTab::Contacts);
        // Slice A6: the sync toggle gates the `getContacts` refresh —
        // with sync off the tab shows the last loaded snapshot.
        let sync_on = self
            .session()
            .map(|s| s.settings.contact_prefs.sync_enabled)
            .unwrap_or(true);
        if sync_on
            && let Some(live) = self.live.as_mut()
            && let Err(err) = live.driver.fetch_contacts()
        {
            self.set_note(StatusNote::error(user_error_for(
                keys::Q_NOTES_FAILED_CONTACTS,
                &err,
            )));
        }
        // With sync off a list that was never loaded, or was invalidated,
        // still loads.
        self.refetch_open_contacts();
        cx.notify();
    }

    /// Phase C2i: open the Recent-calls tab — first page of the
    /// server-side call history plus both call privacy settings. Demo
    /// mode injects synthetic data instead (screenshot proof).
    pub(super) fn open_calls_tab(&mut self, cx: &mut Context<Self>) {
        self.chat_list.show_tab(SidebarTab::Calls);
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.fetch_call_history() {
                self.screen.connection.set_note_for(
                    &self.screen.windows,
                    StatusNote::error(user_error_for(keys::Q_NOTES_FAILED_CALL_HISTORY, &err)),
                );
            }
            for key in [PrivacySettingKey::AllowCalls, PrivacySettingKey::PeerToPeer] {
                if let Err(err) = live.driver.fetch_privacy_rules(key) {
                    self.screen.connection.set_note_for(
                        &self.screen.windows,
                        StatusNote::error(user_error_for(keys::Q_NOTES_FAILED_CALL_PRIVACY, &err)),
                    );
                }
            }
            // Slice S4: the call-settings "Use less data for calls"
            // toggle reads the TDLib-backed per-network settings —
            // fetch the presets so it shows the true value (guarded:
            // once per session).
            let _ = live.driver.fetch_auto_download_presets();
        }
        cx.notify();
    }

    pub(super) fn open_folder_tab(&mut self, folder: Option<i32>, cx: &mut Context<Self>) {
        self.set_chat_list_view(ChatListFilter::All, folder);
        self.chat_list.tab = SidebarTab::Chats;
        let mut had_error = false;
        if let (Some(live), Some(folder_id)) = (self.live.as_mut(), folder)
            && let Err(err) = live.driver.load_folder_chats(folder_id)
        {
            self.set_note(StatusNote::error(user_error_for(
                keys::Q_NOTES_FAILED_FOLDER,
                &err,
            )));
            had_error = true;
        }
        // A shared folder: has its owner added chats?
        self.poll_folder_new_chats();
        if had_error {
            cx.notify();
        } else {
            self.notify_chat_list(cx);
        }
    }

    /// The height a chat's row is drawn at in the list `shown` describes:
    /// the virtual list and pinned reordering reckon with the same one.
    pub(in crate::ui) fn listed_row_height(
        &self,
        chat: &ChatSummary,
        shown: &FolderTagContext,
    ) -> Pixels {
        let setting = self.appearance.preview_lines;
        let m = self.shape();
        // The narrow list draws neither tag strips nor preview lines.
        if shown.form == ListForm::Pictures {
            return chat_row_height(false, setting, &m);
        }
        let folder = self.chat_list.view.folder();
        chat_row_height(
            chat_row_has_tags(chat, &shown.names, shown.show, folder),
            self.session()
                .map_or(setting, |s| s.chat_row_lines(chat.id, setting)),
            &m,
        )
    }

    /// Pinned drag, pointer moved (tdesktop `updateReorderPinned`): the
    /// first move starts the reorder, later ones swap rows live.
    pub(super) fn pin_drag_move(&mut self, drag: &PinnedChatDrag, y: f32, cx: &mut Context<Self>) {
        let now = quill::clock::Instant::now();
        // The view moved on under the drag (a folder, the archive): its
        // pinned list is off screen, so the drag goes, unsaved.
        if !self.pinned_list_shown(drag.archived) {
            return;
        }
        if let Some(pin) = self.chat_list.pin.held_mut()
            && pin.archived == drag.archived
            && pin.reorder.dragged() == drag.chat_id.0
        {
            pin.reorder.drag_to(y, now);
        } else {
            let Some(session) = self.session() else {
                return;
            };
            let ids = session.pinned_chat_ids(drag.archived);
            let shown = &self.chat_list.folder_tags;
            let heights = ids
                .iter()
                .filter_map(|id| {
                    let chat = session.chats.get(id)?;
                    Some((*id, f32::from(self.listed_row_height(chat, shown))))
                })
                .collect();
            let press = self.chat_list.pin.take_press(drag.chat_id.0).unwrap_or(y);
            let stage =
                quill::pin_reorder::PinReorder::begin(ids, heights, drag.chat_id.0, press, now)
                    .map_or(crate::ui::chat_list_state::PinStage::Idle, |mut reorder| {
                        reorder.drag_to(y, now);
                        crate::ui::chat_list_state::PinStage::Dragging(
                            crate::ui::chat_list_state::PinDrag {
                                archived: drag.archived,
                                reorder,
                                next_press: None,
                            },
                        )
                    });
            self.chat_list.begin_pin_drag(stage);
            // A pinned reorder is not a long press: no peek shows over it.
            self.message_ui.menu.close_peek();
        }
        self.notify_sidebar(cx);
    }

    /// A pinned drag whose release never came (the pointer moves with no
    /// button down): it ends where it is, and nothing is saved.
    pub(super) fn cancel_pin_drag(&mut self, cx: &mut Context<Self>) {
        if self.chat_list.pin.held().is_some() {
            self.chat_list.pin.end_drag();
            self.notify_sidebar(cx);
        }
    }

    /// Pinned drag released (tdesktop `finishReorderOnRelease` +
    /// `savePinnedOrder`): the dragged row slides into its slot and the
    /// full order goes out as `setPinnedChats`.
    pub(super) fn finish_pin_drag(&mut self, cx: &mut Context<Self>) {
        let Some((archived, dragged)) = self.chat_list.pin.release(quill::clock::Instant::now())
        else {
            return;
        };
        // Another device may have pinned or unpinned chats while the row was
        // held: what is pinned now keeps its place, the dragged order only
        // decides the order of the chats both lists have.
        let now_pinned = match self.session() {
            Some(session) => session.pinned_chat_ids(archived),
            None => dragged.clone(),
        };
        let ids = quill::pin_reorder::merge_order(&dragged, &now_pinned);
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.set_pinned_chat_order(archived, ids) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_PIN_REORDER,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.reorder_pinned_chats(archived, &ids);
        }
        cx.notify();
    }

    /// Slice CL2: "Mark all as read" for a chat list — `readChatList`
    /// (schema 1.8.67, line 13684). The badges clear via the server
    /// updates; nothing is faked locally.
    pub(super) fn mark_all_chats_as_read(&mut self, archived: bool, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.mark_all_chats_as_read(archived) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_MARK_ALL_READ,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            // Demo: clear the badges directly so the fixture shows the
            // result (no server sends updates in a screenshot demo).
            session.mark_chats_read_locally(|chat| {
                if archived {
                    chat.in_archive()
                } else {
                    chat.in_main_list()
                }
            });
            session.touch_unread();
        }
        cx.notify();
    }

    /// Slice CL2: Saved Messages entry — opens the private chat with
    /// yourself (schema 1.8.67, line 9590: "Call createPrivateChat
    /// with getOption(\"my_id\") and open the chat"). An already-listed
    /// self chat opens directly; otherwise `createPrivateChat` is sent
    /// and its answer opens the chat.
    pub(super) fn open_saved_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let self_chat = self.session().and_then(|s| {
            let my_id = s.my_user_id?;
            s.chats
                .values()
                .find(|c| matches!(c.kind, ChatKind::Private { user_id } if user_id.0 == my_id))
                .map(|c| c.id)
        });
        if let Some(chat_id) = self_chat {
            self.select_listed_chat(chat_id, window, cx);
            return;
        }
        if self.live.is_some() {
            // Flush the open chat's composer before switching away — the
            // answer arrives asynchronously, so the driver can't do it.
            self.flush_leaving_draft(cx);
        }
        if let Some(live) = self.live.as_mut() {
            match live.driver.create_private_chat_with_self() {
                Ok(Some(_)) => {}
                Ok(None) if live.driver.session.my_user_id.is_none() => {
                    self.set_note(StatusNote::silent(tr(
                        keys::Q_CHATLIST_ACCOUNT_INFO_NOT_LOADED_YET,
                    )));
                }
                Ok(None) => {}
                Err(err) => self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_SAVED_MESSAGES,
                    &err,
                ))),
            }
        } else {
            self.set_note(StatusNote::silent(tr(
                keys::Q_CHATLIST_NO_SAVED_MESSAGES_CHAT_IN,
            )));
        }
        cx.notify();
    }

    pub(super) fn toggle_archive(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        let archived = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .is_some_and(|chat| chat.in_archive());
        if let Some(live) = self.live.as_mut() {
            let result = if archived {
                live.driver.unarchive_chat(chat_id)
            } else {
                live.driver.archive_chat(chat_id)
            };
            self.set_note(match result {
                Ok(_) if archived => StatusNote::silent(tr(keys::Q_CHATLIST_UNARCHIVING)),
                Ok(_) => StatusNote::silent(tr(keys::Q_CHATLIST_ARCHIVING)),
                Err(_) => StatusNote::error(tr(keys::Q_CHATLIST_COULD_NOT_CHANGE_ARCHIVE)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            self.apply_demo_archive(chat_id, !archived);
            self.set_note(if archived {
                StatusNote::info(tr(keys::ARCHIVED_REMOVED))
            } else {
                StatusNote::info(tr(keys::ARCHIVED_ADDED))
            });
            cx.notify();
        }
    }

    // ------------------------------------------------------------------
    // Parity slice: folder management (create / edit / delete / reorder /
    // tags / per-chat membership).
    // ------------------------------------------------------------------
}

mod drop_on_row;
mod drop_on_row_tests;
pub(in crate::ui) mod drop_topic;
mod folder_slide;
mod forward_drop_tests;
mod media_drag_tests;
pub(in crate::ui) mod pictures;
mod pin_drag_tests;
pub(in crate::ui) use drop_on_row::DropOnRow;
pub(in crate::ui) use drop_topic::DropTopic;
mod header_fit;
mod header_glass;
mod keep_top;
pub(in crate::ui) use keep_top::ListTop;
mod listed;
mod view;
pub(in crate::ui) use view::ChatListView;
mod select_bar;
mod sidebar;
mod step_open;
mod toggle_chat_pin;
