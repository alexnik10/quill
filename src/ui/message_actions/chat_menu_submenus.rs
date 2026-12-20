//! The chat-row menu entries tdesktop builds in `window_peer_menu.cpp`
//! beyond a plain action: the Mute submenu (`PeerMenuAddMuteSubmenuAction`,
//! `FillMuteMenu`), Add to folder (`Filler::addToggleFolder`,
//! `FillChooseFilterMenu`) and the delete or leave entry that fits the
//! chat kind (`addDeleteChat`, `addLeaveChat`).

use super::*;
use crate::ui::context_menu_keys::ContextMenuItems;
use crate::ui::menu_aim::MenuAimRow as _;
use crate::ui::menu_states::{ChatMenuState, ChatMenuSubmenu};
use crate::ui::menu_surface::MenuRowCorners as _;
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use quill::chatlist_menu::{ExitEntry, exit_entry, mute_offered};
use quill::lang::{keys, tr, tr_with};
use quill::state::ChatSummary;
use quill::telegram::envelope::{
    ChannelMemberStatus, MUTE_FOR_1_HOUR, MUTE_FOR_2_DAYS, MUTE_FOR_8_HOURS, MUTE_FOREVER,
};

pub(super) use crate::ui::menu_surface::MENU_WIDTH;

/// Sort order of the Mute row (and Unmute, which takes its place), shared by
/// the row's key and its submenu-parent mark so the two cannot drift.
const MUTE_ROW_ORDER: u8 = 30;
/// Sort order of the Add to folder row.
const FOLDERS_ROW_ORDER: u8 = 45;

/// One menu row: icon, label, optional trailing marker. Danger rows read
/// in the attention colour. `key` places it among the menu's keyboard items
/// (`row_key` of its order; `submenu_key` for a submenu row).
pub(super) fn menu_row<I: Into<ElementId>>(
    id: I,
    icon: Option<IconName>,
    label: String,
    danger: bool,
    hover: Hsla,
    key: u32,
    items: &ContextMenuItems,
    cx: &App,
) -> impl ParentElement + IntoElement + StatefulInteractiveElement + Styled + use<I> {
    div()
        .id(id)
        .test_support()
        .relative()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_1p5()
        .menu_row_corners(items, cx)
        .cursor_pointer()
        .text_sm()
        .text_color(if danger { danger_bright() } else { text_menu() })
        .menu_hover(hover, items, cx)
        .menu_key_target(key, items, cx)
        .role(gpui_kit::Role::MenuItem)
        .aria_label(label.clone())
        .child(match icon {
            Some(icon) => Icon::new(icon).size(px(16.)).into_any_element(),
            None => div().size(px(16.)).into_any_element(),
        })
        .child(div().flex_1().child(label))
}

impl QuillApp {
    pub(in crate::ui) fn open_chat_submenu(
        &mut self,
        which: ChatMenuSubmenu,
        cx: &mut Context<Self>,
    ) {
        // The collapsed community row's menu has the same Mute submenu.
        if self.open_community_submenu(which, cx) {
            return;
        }
        if let Some(menu) = self.message_ui.menu.row_mut()
            && menu.submenu != Some(which)
        {
            menu.submenu = Some(which);
            cx.notify();
        }
    }

    /// Closes the open submenu only; the menu stays.
    pub(in crate::ui) fn close_chat_submenu(&mut self, cx: &mut Context<Self>) {
        if self.close_community_submenu(cx) {
            return;
        }
        if let Some(menu) = self.message_ui.menu.row_mut()
            && menu.submenu.take().is_some()
        {
            cx.notify();
        }
    }

    fn close_chat_menu(&mut self, cx: &mut Context<Self>) {
        self.message_ui.menu.close_menu();
        cx.notify();
    }

    /// "Select tone" and "Mute for..." go through the per-chat notification
    /// panel, which owns the sound list and the custom duration.
    fn open_chat_notification_panel(
        &mut self,
        chat_id: ChatId,
        custom: bool,
        cx: &mut Context<Self>,
    ) {
        self.message_ui.menu.close_menu();
        self.open_mute_menu_for(chat_id, custom, cx);
    }

    /// The Mute row (order 30): a direct "Unmute" while muted, otherwise a
    /// "Mute notifications" row that opens the duration submenu. `None`
    /// where tdesktop offers no mute (Saved Messages, forums).
    pub(super) fn chat_menu_mute_row(
        &self,
        menu: ChatMenuState,
        chat: &ChatSummary,
        hover: Hsla,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let saved = self
            .session()
            .is_some_and(|session| session.is_saved_messages(menu.chat_id));
        if !mute_offered(saved, chat.is_forum_chat()) {
            return None;
        }
        let chat_id = menu.chat_id;
        // tdesktop's `isMuted` counts the scope default too.
        let muted = self
            .session()
            .is_some_and(|session| session.effective_muted(chat));
        if muted {
            return Some(
                menu_row(
                    "chat-menu-mute",
                    Some(IconName::Bell),
                    tr(keys::MUTE_MENU_UNMUTE).to_string(),
                    false,
                    hover,
                    row_key(MUTE_ROW_ORDER),
                    &self.frame.menu.items,
                    cx,
                )
                .menu_aim_row(row_key(MUTE_ROW_ORDER), cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_chat_mute(chat_id, 0, cx);
                    this.close_chat_menu(cx);
                }))
                .into_any_element(),
            );
        }
        self.frame
            .menu
            .items
            .mark_submenu_parent(MUTE_ROW_ORDER, ChatMenuSubmenu::Mute);
        let open = menu.submenu == Some(ChatMenuSubmenu::Mute);
        let parent = menu_row(
            "chat-menu-mute",
            Some(IconName::BellOff),
            tr(keys::Q_CHAT_MUTE_NOTIFICATIONS).to_string(),
            false,
            hover,
            row_key(MUTE_ROW_ORDER),
            &self.frame.menu.items,
            cx,
        )
        .child(Icon::new(IconName::ChevronRight).size(px(14.)))
        .menu_aim_row(row_key(MUTE_ROW_ORDER), cx)
        .on_click(cx.listener(|this, _, _, cx| {
            this.open_chat_submenu(ChatMenuSubmenu::Mute, cx);
        }));
        // The row stays lit while its submenu is open (tdesktop
        // `Menu::setChildShownAction`).
        let parent = if open { parent.bg(hover) } else { parent };
        // The submenu rows join the keyboard items only while it is open, so
        // they are built after their parent row and sort right after it.
        if !open {
            return Some(parent.into_any_element());
        }
        let items = &self.frame.menu.items;
        let settings = &chat.notification_settings;
        let sound_off = !settings.use_default_sound && settings.sound_id == 0;
        let sub_item = |index: usize, id: &'static str, icon: IconName, label: String| {
            menu_row(
                id,
                Some(icon),
                label,
                false,
                hover,
                submenu_key(30, index),
                items,
                cx,
            )
        };
        let mut rows: Vec<AnyElement> = vec![
            sub_item(
                0,
                "chat-mute-tone",
                IconName::Music,
                tr(keys::MUTE_MENU_SOUND_SELECT).to_string(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_chat_notification_panel(chat_id, false, cx);
            }))
            .into_any_element(),
            sub_item(
                1,
                "chat-mute-sound",
                if sound_off {
                    IconName::Volume2
                } else {
                    IconName::VolumeX
                },
                if sound_off {
                    tr(keys::MUTE_MENU_SOUND_ON)
                } else {
                    tr(keys::MUTE_MENU_SOUND_OFF)
                }
                .to_string(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let (use_default, sound_id) = quill::mute_menu::sound_toggle_target(sound_off);
                this.apply_chat_sound(chat_id, use_default, sound_id, cx);
                this.close_chat_menu(cx);
            }))
            .into_any_element(),
        ];
        for (index, (id, seconds)) in [
            ("chat-mute-1h", MUTE_FOR_1_HOUR),
            ("chat-mute-8h", MUTE_FOR_8_HOURS),
            ("chat-mute-2d", MUTE_FOR_2_DAYS),
        ]
        .into_iter()
        .enumerate()
        {
            rows.push(
                sub_item(
                    2 + index,
                    id,
                    IconName::BellOff,
                    tr_with(
                        keys::MUTE_MENU_DURATION_ANY,
                        &[(
                            "duration",
                            quill::mute_menu::mute_period_text(seconds).as_str(),
                        )],
                    ),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_chat_mute(chat_id, seconds, cx);
                    this.close_chat_menu(cx);
                }))
                .into_any_element(),
            );
        }
        rows.push(
            sub_item(
                5,
                "chat-mute-custom",
                IconName::Timer,
                tr(keys::MUTE_MENU_DURATION).to_string(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_chat_notification_panel(chat_id, true, cx);
            }))
            .into_any_element(),
        );
        rows.push(
            sub_item(
                6,
                "chat-mute-forever",
                IconName::BellOff,
                tr(keys::MUTE_MENU_DURATION_FOREVER).to_string(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.apply_chat_mute(chat_id, MUTE_FOREVER, cx);
                this.close_chat_menu(cx);
            }))
            .into_any_element(),
        );
        Some(
            parent
                .child(self.aimed_submenu_panel("chat-menu-submenu", rows, cx))
                .into_any_element(),
        )
    }

    /// The "Add to folder" row (order 45) with a submenu that lists every
    /// folder, a check on the ones holding the chat. `None` without folders.
    pub(super) fn chat_menu_folder_row(
        &self,
        menu: ChatMenuState,
        chat: &ChatSummary,
        hover: Hsla,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let folders = &session.chat_list.chat_folders;
        if folders.is_empty() || !chat.supported() {
            return None;
        }
        let chat_id = menu.chat_id;
        self.frame
            .menu
            .items
            .mark_submenu_parent(FOLDERS_ROW_ORDER, ChatMenuSubmenu::Folders);
        let open = menu.submenu == Some(ChatMenuSubmenu::Folders);
        let parent = menu_row(
            "chat-menu-folder",
            Some(IconName::Folder),
            tr(keys::FILTERS_MENU_ADD).to_string(),
            false,
            hover,
            row_key(FOLDERS_ROW_ORDER),
            &self.frame.menu.items,
            cx,
        )
        .child(Icon::new(IconName::ChevronRight).size(px(14.)))
        .menu_aim_row(row_key(FOLDERS_ROW_ORDER), cx)
        .on_click(cx.listener(|this, _, _, cx| {
            this.open_chat_submenu(ChatMenuSubmenu::Folders, cx);
        }));
        let parent = if open { parent.bg(hover) } else { parent };
        if !open {
            return Some(parent.into_any_element());
        }
        let items = &self.frame.menu.items;
        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, folder) in folders.iter().enumerate() {
            let folder_id = folder.id;
            let contains = chat.folder_positions.contains_key(&folder_id);
            rows.push(
                menu_row(
                    format!("chat-menu-folder-{folder_id}"),
                    contains.then_some(IconName::Check),
                    folder.name.clone(),
                    false,
                    hover,
                    submenu_key(45, index),
                    items,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if contains {
                        this.remove_open_chat_from_folder(chat_id, folder_id, cx);
                    } else {
                        this.add_open_chat_to_folder(chat_id, folder_id, cx);
                    }
                    this.close_chat_menu(cx);
                }))
                .into_any_element(),
            );
        }
        Some(
            parent
                .child(self.aimed_submenu_panel("chat-menu-submenu", rows, cx))
                .into_any_element(),
        )
    }

    /// The delete or leave row (order 90): "Delete chat" for a user,
    /// "Delete and leave" for a basic group, "Leave group" / "Leave
    /// channel" for a supergroup or channel the user is still in.
    pub(super) fn chat_menu_exit_row(
        &self,
        chat: &ChatSummary,
        can_delete: bool,
        hover: Hsla,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let still_in = !matches!(
            chat.member_status(),
            Some(ChannelMemberStatus::Left | ChannelMemberStatus::Banned)
        );
        let entry = exit_entry(&chat.kind, still_in)?;
        let chat_id = chat.id;
        let (label, icon, leave) = match entry {
            ExitEntry::DeleteChat if can_delete => {
                (tr(keys::Q_CHAT_DELETE_CHAT), IconName::Trash, false)
            }
            ExitEntry::DeleteAndLeave if can_delete => {
                (tr(keys::PROFILE_CLEAR_AND_EXIT), IconName::Trash, false)
            }
            ExitEntry::Leave { channel } => (
                if channel {
                    tr(keys::PROFILE_LEAVE_CHANNEL)
                } else {
                    tr(keys::PROFILE_LEAVE_GROUP)
                },
                IconName::LogOut,
                true,
            ),
            _ => return None,
        };
        Some(
            menu_row(
                if leave {
                    "chat-menu-leave"
                } else {
                    "chat-menu-delete"
                },
                Some(icon),
                label.to_string(),
                true,
                hover,
                row_key(90),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(90), cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                if leave {
                    this.open_leave_chat_confirm(chat_id, cx);
                } else {
                    this.open_delete_chat_confirm(chat_id, cx);
                }
                this.message_ui.menu.close_menu();
                cx.notify();
            }))
            .into_any_element(),
        )
    }

    /// Keyboard-accessible alternatives to the inline forum row chips
    /// (`forum-jump` and `forum-retry`): expose jumping to the latest unread
    /// topic and retrying a failed topic-list load in the forum row's context
    /// menu without adding inner tab stops to every chat row.
    pub(super) fn push_forum_row_menu_items(
        &self,
        chat_id: ChatId,
        row_hover: Hsla,
        rows: &mut Vec<(u8, AnyElement)>,
        cx: &mut Context<Self>,
    ) {
        let Some(forum) = self.session().and_then(|s| s.chat_row_forum(chat_id)) else {
            return;
        };
        if let Some(topic_id) = forum.jump
            && let Some(topic) = forum.topics.iter().find(|t| t.id == topic_id)
            && let Some(topic_name) = quill::chat_row_a11y::clean_forum_topic_name(&topic.name)
        {
            let already_open = self.open_chat_id() == Some(chat_id)
                && self.session().and_then(|s| s.open_forum_topic()) == Some(topic_id);
            if !already_open {
                let label = tr_with(keys::Q_CHATLIST_OPEN_TOPIC, &[("topic", &topic_name)]);
                rows.push((
                    7,
                    menu_row(
                        "chat-menu-forum-jump",
                        Some(IconName::ArrowRight),
                        label,
                        false,
                        row_hover,
                        row_key(7),
                        &self.frame.menu.items,
                        cx,
                    )
                    .menu_aim_row(row_key(7), cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.message_ui.menu.close_menu();
                        let open =
                            crate::ui::chat_window::ChatOpen::new(chat_id).in_topic(topic_id);
                        if this.select_chat_request(open, window, cx) {
                            this.focus_opened_chat(window, cx);
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
                ));
            }
        }
        if matches!(forum.topics, quill::state::RowTopicsView::Failed) {
            rows.push((
                8,
                menu_row(
                    "chat-menu-forum-retry",
                    Some(IconName::RefreshCw),
                    tr(keys::Q_CHATLIST_RETRY_LOADING_TOPICS).to_string(),
                    false,
                    row_hover,
                    row_key(8),
                    &self.frame.menu.items,
                    cx,
                )
                .menu_aim_row(row_key(8), cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.message_ui.menu.close_menu();
                    this.retry_forum_topics(chat_id, cx);
                }))
                .into_any_element(),
            ));
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "chat_menu_submenus_tests.rs"]
mod tests;
