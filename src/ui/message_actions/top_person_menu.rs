//! The menu of a person in the search's top-people strip. tdesktop builds
//! it with `FillEntryMenu` (dialogs/ui/dialogs_suggestions.cpp): Open in
//! new window, Send Message, Add to folder, View profile, then the two
//! removal entries. The popup frame is shared with the chat-row menu.

use super::chat_menu_submenus::{MENU_WIDTH, menu_row};
use super::*;
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::menu_aim::{MenuAimPanel as _, MenuAimRow as _};
use crate::ui::menu_states::ChatMenuState;
use crate::ui::menu_surface::MenuSurface;
use gpui_kit::assets::IconName as Lucide;
use quill::lang::{keys, tr};
use quill::state::SearchConfirm;

/// Gives a row a selector the UI tests find it by (a no-op outside them).
fn selectable(row: AnyElement, selector: &'static str) -> AnyElement {
    div()
        .debug_selector(move || selector.to_string())
        .child(row)
        .into_any_element()
}

impl QuillApp {
    /// The popup frame of a chat menu: a backdrop that closes it and the
    /// panel at `position`, kept inside the window. The panel is tagged
    /// with `chat_id`'s row as well as a menu, so the UI driver cuts it
    /// (tree and screenshots) wherever it cuts that chat's row.
    pub(super) fn chat_menu_shell(
        &self,
        chat_id: ChatId,
        position: Point<Pixels>,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = div()
            .id("chat-menu-panel")
            .debug_selector(|| "chat-menu-panel".into())
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::REGION_MENU)
            .occlude()
            .flex()
            .flex_col()
            .w(px(MENU_WIDTH))
            .menu_panel(self.menu_look(), cx)
            .children(rows)
            .menu_aim_panel(&self.frame.menu.items);
        DismissLayer::menu(
            "chat-menu-overlay",
            cx.listener(|this, _, _, cx| {
                this.message_ui.menu.close_menu();
                cx.notify();
            }),
        )
        .layer(|layer| layer.track_focus(&self.frame.menu.focus))
        .anchored(
            position,
            div()
                .id("chat-menu-chat")
                .role(gpui_kit::Role::Group)
                .a11y_tag(quill::agent::ui_driver::redact::chat_tag(chat_id.0))
                .child(panel),
            self.look(),
            cx,
        )
        .focus_trap("chat-menu-focus", &self.frame.menu.focus)
    }

    pub(in crate::ui) fn top_person_menu_overlay(
        &self,
        menu: ChatMenuState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chat_id = menu.chat_id;
        let Some(chat) = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .cloned()
        else {
            return div().into_any_element();
        };
        let hover = cx.theme().accent;
        let border = cx.theme().border;
        let gap = self.menu_look().sizes.divider_gap;
        let separator = move || {
            div()
                .h(px(1.))
                .mx_2()
                .my(px(gap))
                .bg(border)
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if self.can_open_chat_window(&chat) {
            rows.push(selectable(
                menu_row(
                    "top-menu-new-window",
                    Some(Lucide::ExternalLink),
                    tr(keys::CONTEXT_NEW_WINDOW).to_string(),
                    false,
                    hover,
                    row_key(5),
                    &self.frame.menu.items,
                    cx,
                )
                .menu_aim_row(row_key(5), cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.message_ui.menu.close_menu();
                    this.open_chat_in_new_window(chat_id, window, cx);
                    // `descriptor.closeCallback`: the search closes.
                    this.close_search_ui(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
                "top-menu-new-window",
            ));
            rows.push(separator());
        }
        rows.push(
            menu_row(
                "top-menu-open",
                Some(Lucide::MessageCircle),
                tr(keys::PROFILE_SEND_MESSAGE).to_string(),
                false,
                hover,
                row_key(10),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(10), cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.message_ui.menu.close_menu();
                this.select_search_chat(chat_id, window, cx);
                this.focus_clicked_chat(chat_id, window, cx);
                cx.notify();
            }))
            .into_any_element(),
        );
        if let Some(row) = self.chat_menu_folder_row(menu, &chat, hover, cx) {
            rows.push(row);
        }
        // Every peer has a profile, Saved Messages included.
        rows.push(selectable(
            menu_row(
                "top-menu-profile",
                Some(Lucide::CircleUser),
                tr(keys::CONTEXT_VIEW_PROFILE).to_string(),
                false,
                hover,
                row_key(50),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(50), cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.message_ui.menu.close_menu();
                this.chat_list.keys.set_search_keyboard(None);
                if let Some(target) = this
                    .session()
                    .and_then(|session| session.chat_info_target(chat_id))
                {
                    this.open_info_panel_target(target, window, cx);
                }
                cx.notify();
            }))
            .into_any_element(),
            "top-menu-profile",
        ));
        rows.push(separator());
        rows.push(selectable(
            menu_row(
                "top-menu-remove",
                Some(Lucide::Trash),
                tr(keys::Q_CHAT_REMOVE_FROM_RECENT_2).to_string(),
                true,
                hover,
                row_key(60),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(60), cx)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.remove_top_chat_with_neighbor_focus(
                    chat_id,
                    matches!(event, ClickEvent::Keyboard(_)),
                    window,
                    cx,
                );
            }))
            .into_any_element(),
            "top-menu-remove",
        ));
        rows.push(selectable(
            menu_row(
                "top-menu-disable",
                Some(Lucide::Ban),
                tr(keys::Q_CHAT_REMOVE_ALL_DISABLE).to_string(),
                true,
                hover,
                row_key(70),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(70), cx)
            .on_click(cx.listener(|this, _, window, cx| {
                this.message_ui.menu.close_menu();
                // Move focus back to the search input before opening the modal
                // dialog so Dialog snapshots it (not the unmounting menu item)
                // as its Escape/Cancel restore target.
                this.search_ui
                    .input
                    .update(cx, |input, cx| input.focus(window, cx));
                this.set_search_prompt(Some(SearchConfirm::DisableTopChats), cx);
            }))
            .into_any_element(),
            "top-menu-disable",
        ));
        self.chat_menu_shell(menu.chat_id, menu.position, rows, cx)
    }

    /// Dispatch search-specific chat menus (`TopPerson`, `RecentSearch`).
    pub(in crate::ui) fn search_menu_overlay(
        &self,
        menu: ChatMenuState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match menu.kind {
            crate::ui::menu_states::ChatMenuKind::TopPerson => {
                Some(self.top_person_menu_overlay(menu, cx))
            }
            crate::ui::menu_states::ChatMenuKind::RecentSearch => {
                Some(self.recent_search_menu_overlay(menu, cx))
            }
            crate::ui::menu_states::ChatMenuKind::Row => None,
        }
    }

    /// Context menu for a highlighted or right-clicked row in the search
    /// "Recent" section (keyboard alternative to the mouse-only `✕` button).
    fn recent_search_menu_overlay(
        &self,
        menu: ChatMenuState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chat_id = menu.chat_id;
        let chat = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .cloned();
        let hover = cx.theme().accent;
        let border = cx.theme().border;
        let gap = self.menu_look().sizes.divider_gap;
        let separator = move || {
            div()
                .h(px(1.))
                .mx_2()
                .my(px(gap))
                .bg(border)
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(chat) = chat.as_ref()
            && self.can_open_chat_window(chat)
        {
            rows.push(selectable(
                menu_row(
                    "recent-menu-new-window",
                    Some(Lucide::ExternalLink),
                    tr(keys::CONTEXT_NEW_WINDOW).to_string(),
                    false,
                    hover,
                    row_key(5),
                    &self.frame.menu.items,
                    cx,
                )
                .menu_aim_row(row_key(5), cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.message_ui.menu.close_menu();
                    this.open_chat_in_new_window(chat_id, window, cx);
                    this.close_search_ui(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
                "recent-menu-new-window",
            ));
            rows.push(separator());
        }
        rows.push(selectable(
            menu_row(
                "recent-menu-open",
                Some(Lucide::MessageCircle),
                tr(keys::PROFILE_SEND_MESSAGE).to_string(),
                false,
                hover,
                row_key(10),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(10), cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.message_ui.menu.close_menu();
                this.select_search_chat(chat_id, window, cx);
                this.focus_clicked_chat(chat_id, window, cx);
                cx.notify();
            }))
            .into_any_element(),
            "recent-menu-open",
        ));
        rows.push(separator());
        rows.push(selectable(
            menu_row(
                "recent-menu-remove",
                Some(Lucide::Trash),
                tr(keys::Q_CHAT_REMOVE_FROM_RECENT_2).to_string(),
                true,
                hover,
                row_key(60),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(60), cx)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.remove_recent_search_with_neighbor_focus(
                    chat_id,
                    matches!(event, ClickEvent::Keyboard(_)),
                    window,
                    cx,
                );
            }))
            .into_any_element(),
            "recent-menu-remove",
        ));
        rows.push(selectable(
            menu_row(
                "recent-menu-clear-all",
                Some(Lucide::Eraser),
                tr(keys::Q_CHAT_CLEAR_ALL).to_string(),
                true,
                hover,
                row_key(70),
                &self.frame.menu.items,
                cx,
            )
            .menu_aim_row(row_key(70), cx)
            .on_click(cx.listener(|this, _, window, cx| {
                this.message_ui.menu.close_menu();
                // Move focus back to the search input before opening the modal
                // dialog so Dialog snapshots it (not the unmounting menu item)
                // as its Escape/Cancel restore target.
                this.search_ui
                    .input
                    .update(cx, |input, cx| input.focus(window, cx));
                this.set_search_prompt(Some(SearchConfirm::ClearRecents), cx);
            }))
            .into_any_element(),
            "recent-menu-clear-all",
        ));
        self.chat_menu_shell(menu.chat_id, menu.position, rows, cx)
    }
}
