//! Searching the people of a group: the Members box, the "add
//! administrator" picker and the Administrators page search as you type
//! (tdesktop `peerListSetSearchMode`), and a row opens what tdesktop's
//! opens (`ParticipantsBoxController::rowClicked`).
#![deny(clippy::indexing_slicing)]

use super::admin_state::{AdminSearch, BoxesUnderProfile, SearchPause, TypingSearch};
use super::app::QuillApp;
use super::dialogs::{AdminDialogKind, GroupSettingsView, MemberTab};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use quill::group_manage::person_matches;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::moderation::{MemberAction, member_menu_actions};
use quill::state::{MemberListFilter, SupergroupMembersFetch};
use quill::telegram::envelope::{ChatKind, MessageSender, ParsedChatMember};
use std::time::Duration;

/// Typing searches once it pauses this long.
const SEARCH_DELAY: Duration = Duration::from_millis(400);

/// Which member search box was typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchBox {
    Members,
    Promote,
    Admins,
}

impl QuillApp {
    /// Hear `input` and search once typing pauses.
    pub(super) fn typing_search(
        input: &Entity<TextareaState>,
        which: SearchBox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TypingSearch {
        let typed = cx.subscribe_in(
            input,
            window,
            move |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.in_window_of(window, cx, |this, _, cx| {
                        this.member_search_typed(which, cx)
                    });
                }
            },
        );
        TypingSearch {
            _typed: typed,
            pause: SearchPause::Idle,
        }
    }

    fn search_pause(&mut self, which: SearchBox) -> Option<&mut SearchPause> {
        match which {
            SearchBox::Members => self
                .admin
                .member_dialog
                .as_mut()
                .map(|dialog| &mut dialog.typing.pause),
            SearchBox::Promote => match &mut self.admin.admin_dialog.as_mut()?.kind {
                AdminDialogKind::Promote { typing, .. } => Some(&mut typing.pause),
                _ => None,
            },
            SearchBox::Admins => self
                .admin
                .admin_search
                .as_mut()
                .map(|search| &mut search.typing.pause),
        }
    }

    fn member_search_typed(&mut self, which: SearchBox, cx: &mut Context<Self>) {
        let timer = self.spawn_scoped(cx, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            this.update(cx, |this, cx| {
                // A box replaced meanwhile has no pause waiting.
                if !this.search_pause(which).is_some_and(SearchPause::fire) {
                    return;
                }
                match which {
                    SearchBox::Members => this.apply_member_search(cx),
                    SearchBox::Promote => this.search_promote_members(cx),
                    SearchBox::Admins => this.apply_admin_search(cx),
                }
            })
            .ok();
        });
        // Replacing the box's timer stops the one of the earlier edit.
        if let Some(pause) = self.search_pause(which) {
            pause.arm(timer);
        }
    }

    /// Search the Members box for what its field holds. The server takes no
    /// text for administrators, and a basic group's members are all held
    /// already: those lists are narrowed here.
    pub(super) fn apply_member_search(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.admin.member_dialog.as_mut() else {
            return;
        };
        let query = dialog.search_input.read(cx).value().trim().to_string();
        if query == dialog.searched {
            return;
        }
        if dialog.is_basic_group || dialog.tab == MemberTab::Administrators {
            dialog.searched = query;
            cx.notify();
        } else {
            self.refresh_member_dialog(cx);
        }
    }

    /// The member's name and username match `query`; unknown users match
    /// only an empty one.
    pub(super) fn user_matches(&self, user_id: i64, query: &str) -> bool {
        query.trim().is_empty()
            || self
                .session()
                .and_then(|session| session.user(user_id))
                .is_some_and(|user| person_matches(&user.display_name(), &user.username, query))
    }

    pub(super) fn chat_is_basic_group(&self, chat_id: ChatId) -> bool {
        self.session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .is_some_and(|chat| matches!(chat.kind, ChatKind::BasicGroup { .. }))
    }

    /// The Administrators page of the chat whose page is open has its
    /// search box.
    pub(in crate::ui) fn admin_search_upkeep(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self
            .admin
            .group_settings_dialog
            .as_ref()
            .filter(|dialog| dialog.view == GroupSettingsView::Administrators)
            .map(|dialog| dialog.chat_id)
        else {
            return;
        };
        if self
            .admin
            .admin_search
            .as_ref()
            .is_some_and(|search| search.chat == chat)
        {
            self.ask_admin_search_again(chat);
            return;
        }
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::Q_PEOPLE_SEARCH_MEMBERS))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        let typing = Self::typing_search(&input, SearchBox::Admins, window, cx);
        self.admin.admin_search = Some(AdminSearch {
            chat,
            input,
            typing,
            searched: String::new(),
        });
        cx.notify();
    }

    /// The page's members search reads a list it shares with the Add
    /// administrator box, and a membership change makes it `Stale`: with no
    /// box over the page, ask again when the list is not this text's. A
    /// refused send stays `NotSent`, with Retry.
    fn ask_admin_search_again(&mut self, chat: ChatId) {
        if self.admin.admin_dialog.is_some() || self.admin.member_dialog.is_some() {
            return;
        }
        let Some(query) = self
            .admin
            .admin_search
            .as_ref()
            .map(|search| search.searched.clone())
            .filter(|query| !query.is_empty())
        else {
            return;
        };
        let basic = self.chat_is_basic_group(chat);
        let Some(session) = self.session() else {
            return;
        };
        if basic {
            if session.groups.basic_members_are_stale(chat.0)
                && let Some(live) = self.live.as_mut()
            {
                let _ = live.driver.fetch_basic_group_members(chat);
            }
            return;
        }
        let key = (chat.0, MemberListFilter::Search);
        let other_text = session.groups.member_query(key) != query;
        let again = match session.groups.member_fetch(key) {
            Some(SupergroupMembersFetch::NotSent(_)) => false,
            None | Some(SupergroupMembersFetch::Stale { .. }) => true,
            Some(_) => other_text,
        };
        if again {
            self.search_members_to_appoint(chat, &query);
        }
    }

    /// Search the Administrators page: the loaded administrators are
    /// narrowed here, and a supergroup or channel is also asked for members
    /// to appoint (tdesktop `channelParticipantsSearch` in the admins box).
    pub(super) fn apply_admin_search(&mut self, cx: &mut Context<Self>) {
        let Some(search) = self.admin.admin_search.as_mut() else {
            return;
        };
        let query = search.input.read(cx).value().trim().to_string();
        let chat = search.chat;
        search.searched.clone_from(&query);
        cx.notify();
        if !query.is_empty() {
            self.search_members_to_appoint(chat, &query);
        }
    }

    /// Ask for the members matching `query`; a send that fails leaves the
    /// list its Retry.
    pub(super) fn search_members_to_appoint(&mut self, chat: ChatId, query: &str) {
        if self.chat_is_basic_group(chat) {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .refresh_supergroup_members(chat, MemberListFilter::Search, query);
        }
    }

    /// A click on a member's row: the rights of an administrator the viewer
    /// may edit, the restrictions of a member the viewer may restrict,
    /// else the profile.
    pub(super) fn open_member_row(
        &mut self,
        chat_id: ChatId,
        member: &ParsedChatMember,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let MessageSender::User { user_id } = member.member_id else {
            return;
        };
        let actions = self
            .member_menu_context(chat_id, member)
            .map(|ctx| member_menu_actions(&ctx))
            .unwrap_or_default();
        if actions.contains(&MemberAction::EditAdminRights) {
            self.open_rights_editor(chat_id, user_id, cx);
        } else if actions.contains(&MemberAction::Restrict) {
            self.open_restrict_dialog(chat_id, user_id, false, window, cx);
        } else {
            self.open_member_profile(user_id, window, cx);
        }
    }

    /// The person's profile, over the boxes: closing it gives them back.
    pub(super) fn open_member_profile(
        &mut self,
        user_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.session().and_then(|session| session.open_chat_id());
        self.open_avatar_profile(MessageSender::User { user_id }, window, cx);
        // In a chat window the profile opens in the main one and covers
        // nothing here.
        if self.profile_modal_active() {
            // box-host: hides the boxes here under the profile; nothing opens.
            self.admin.boxes_under_profile = Some(BoxesUnderProfile { selected });
        }
        cx.notify();
    }
}
