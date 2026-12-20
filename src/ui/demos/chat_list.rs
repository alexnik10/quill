//! Screenshot demos: chat list.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::chat_list::apply_ready_chat_list_3;
use crate::ui::conversation::apply_ready_typing;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use crate::ui::status_note::StatusNote;
use crate::ui::*;
use gpui_kit::*;
use quill::ids::{ChatId, UserId};
use quill::telegram::envelope::{ChatFolderInfo, ChatKind, ParsedUser};
use std::sync::atomic::Ordering;

register_demos![
    // Slice CL3: chat list with the @ mention badge, the ♥ reaction
    // badge, multi-select mode (two chats checked + the select bar),
    // and the row menu open showing Report / Block user (injected,
    // no live Telegram).
    DemoSpec::chats(
        "ready-chat-list-3",
        "screenshot demo — chat list: mentions · reactions · multi-select"
    )
    .setup(QuillApp::demo_ready_chat_list3),
    // Slice CL2: sidebar search with an empty result (injected, no
    // live Telegram).
    DemoSpec::chats(
        "ready-chat-list-search",
        "screenshot demo — chat list: search empty state"
    )
    .setup(QuillApp::demo_ready_chat_list_search),
    // Peer `chatActionTyping` in the open-chat header and sidebar row.
    DemoSpec::chats(
        "ready-typing",
        "screenshot demo — peer typing (injected updateChatAction)"
    )
    .setup(QuillApp::demo_ready_typing),
];

impl QuillApp {
    fn demo_ready_chat_list3(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // Slice CL3: select mode (chats 11 + 12 checked, select bar),
        // the @ mention badge on chat 11, the ♥ reaction badge on chat
        // 12, and the row menu open on chat 11 showing Report / Block
        // user / Select. The menu sits below the rows so both badges
        // and the select bar stay visible (capture at
        // QUILL_DEMO_WINDOW_SIZE=1200x1250 on a 1400x1400 display).
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            apply_ready_chat_list_3(session, &self.demo_ui.sink, &self.demo_ui.seq);
        }
        if let Ok(variant) = std::env::var("QUILL_DEMO_DELETE_CHAT_DIALOG") {
            self.apply_demo_matrix_env(cx);
            self.demo_delete_chat_dialog(&variant, cx);
            return;
        }
        self.chat_list.selected.insert(11);
        self.chat_list.selected.insert(12);
        let menu = self
            .demo_chat_menu_variant()
            .unwrap_or_else(|| ChatMenuState::at(ChatId(11), Point::new(px(120.), px(770.))));
        self.message_ui.menu.open_row(menu);
        self.set_note(StatusNote::silent(
            "screenshot demo — mentions · reactions · multi-select · report · block",
        ));
    }

    fn demo_delete_chat_dialog(&mut self, variant: &str, cx: &mut Context<Self>) {
        if let Some(session) = self.demo_session.as_mut() {
            if session.chat_list.chat_folders.is_empty() {
                for (id, name) in [(7, "Work"), (8, "Family")] {
                    session.chat_list.chat_folders.push(ChatFolderInfo {
                        id,
                        name: name.to_string(),
                        icon_name: String::new(),
                        color_id: -1,
                        is_shareable: false,
                        has_my_invite_links: false,
                    });
                }
            }
            if matches!(variant, "private" | "private-checked") {
                session.users.insert(
                    11,
                    ParsedUser {
                        id: 11,
                        first_name: "Alice".into(),
                        last_name: "Park".into(),
                        ..Default::default()
                    },
                );
            }
            if variant == "saved" {
                session.my_user_id = Some(11);
            }
            if let Some(chat) = session.chats.get_mut(&11) {
                chat.folder_positions.insert(7, 1);
                match variant {
                    "private" | "private-checked" => {
                        chat.kind = ChatKind::Private {
                            user_id: UserId(11),
                        };
                        chat.title = "Alice Park".into();
                        chat.can_be_deleted_only_for_self = true;
                        chat.can_be_deleted_for_all_users = true;
                    }
                    "basic-group-owner" => {
                        chat.kind = ChatKind::BasicGroup { basic_group_id: 11 };
                        chat.title = "Design Review".into();
                        chat.can_be_deleted_only_for_self = true;
                        chat.can_be_deleted_for_all_users = true;
                    }
                    "channel-owner-checked" => {
                        chat.kind = ChatKind::Supergroup {
                            supergroup_id: 11,
                            is_channel: true,
                        };
                        chat.title = "Release Notes".into();
                        chat.can_be_deleted_only_for_self = false;
                        chat.can_be_deleted_for_all_users = true;
                    }
                    "secret-ready" | "secret-ready-checked" => {
                        chat.kind = ChatKind::Secret {
                            secret_chat_id: 11,
                            user_id: UserId(11),
                        };
                        chat.secret_state = Some(quill::telegram::envelope::SecretChatState::Ready);
                        chat.title = "Alice Park".into();
                        chat.can_be_deleted_only_for_self = false;
                        chat.can_be_deleted_for_all_users = true;
                    }
                    "secret-closed" => {
                        chat.kind = ChatKind::Secret {
                            secret_chat_id: 11,
                            user_id: UserId(11),
                        };
                        chat.secret_state =
                            Some(quill::telegram::envelope::SecretChatState::Closed);
                        chat.title = "Alice Park".into();
                        chat.can_be_deleted_only_for_self = true;
                        chat.can_be_deleted_for_all_users = false;
                    }
                    "saved" => {
                        chat.kind = ChatKind::Private {
                            user_id: UserId(11),
                        };
                        chat.title = "Saved Messages".into();
                        chat.can_be_deleted_only_for_self = true;
                        chat.can_be_deleted_for_all_users = true;
                    }
                    _ => {}
                }
            }
        }
        self.message_ui.menu.close_menu();
        if variant == "channel-owner-checked" {
            self.open_leave_chat_confirm(ChatId(11), cx);
        } else {
            self.open_delete_chat_confirm(ChatId(11), cx);
        }
        if matches!(
            variant,
            "private-checked" | "channel-owner-checked" | "secret-ready-checked"
        ) {
            self.set_group_confirm_revoke(true, cx);
        }
        self.set_note(StatusNote::silent(
            "screenshot demo — delete chat confirmation",
        ));
    }

    /// The row menu for a capture of one chat kind or submenu, chosen by
    /// `QUILL_DEMO_CHAT_MENU_SUBMENU` (`mute`, `folders`),
    /// `QUILL_DEMO_CHAT_MENU_KIND` (`group`, `channel`) and
    /// `QUILL_DEMO_CHAT_MENU_CHAT` (`12`, the muted chat). The account gets
    /// two folders and the menu sits right of the list so no row is hidden.
    /// `None` when none is set: the demo keeps its default menu.
    fn demo_chat_menu_variant(&mut self) -> Option<ChatMenuState> {
        use crate::ui::menu_states::ChatMenuSubmenu;
        let submenu = std::env::var("QUILL_DEMO_CHAT_MENU_SUBMENU").ok();
        let kind = std::env::var("QUILL_DEMO_CHAT_MENU_KIND").ok();
        let target = std::env::var("QUILL_DEMO_CHAT_MENU_CHAT").ok();
        if submenu.is_none() && kind.is_none() && target.is_none() {
            return None;
        }
        let chat_id = if target.as_deref() == Some("12") {
            12
        } else {
            11
        };
        if let Some(session) = self.demo_session.as_mut() {
            for (id, name) in [(7, "Work"), (8, "Family")] {
                session
                    .chat_list
                    .chat_folders
                    .push(quill::telegram::envelope::ChatFolderInfo {
                        id,
                        name: name.to_string(),
                        icon_name: String::new(),
                        color_id: -1,
                        is_shareable: false,
                        has_my_invite_links: false,
                    });
            }
            if let Some(chat) = session.chats.get_mut(&chat_id) {
                match kind.as_deref() {
                    Some("group") => {
                        chat.kind =
                            quill::telegram::envelope::ChatKind::BasicGroup { basic_group_id: 11 };
                    }
                    Some("channel") => {
                        chat.kind = quill::telegram::envelope::ChatKind::Supergroup {
                            supergroup_id: 11,
                            is_channel: true,
                        };
                    }
                    _ => {}
                }
                chat.can_be_deleted_only_for_self = true;
                chat.folder_positions.insert(7, 1);
            }
        }
        let mut menu = ChatMenuState::at(ChatId(chat_id), Point::new(px(320.), px(120.)));
        menu.submenu = match submenu.as_deref() {
            Some("mute") => Some(ChatMenuSubmenu::Mute),
            Some("folders") => Some(ChatMenuSubmenu::Folders),
            _ => None,
        };
        Some(menu)
    }

    fn demo_ready_chat_list_search(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        // Slice CL2: sidebar search showing the empty-result state.
        if let Some(session) = self.demo_session.as_mut() {
            session.open_search();
            let search = &mut session.search.search;
            search.begin_query("xyzzy-no-such-chat");
            search.accept_chats(Vec::new(), false);
            search.accept_messages(Vec::new(), false);
            search.accept_public_chats(Vec::new(), false);
        }
        self.set_note(StatusNote::silent("screenshot demo — search empty state"));
    }

    fn demo_ready_typing(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            apply_ready_typing(session, &self.demo_ui.sink, &self.demo_ui.seq);
        }
        self.set_note(StatusNote::silent("screenshot demo — typing…"));
    }
}
