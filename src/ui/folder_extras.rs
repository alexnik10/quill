//! Folder follow-ups: the right-click menu of a folder tab, the shared
//! folder's "N new chats" bar and its join dialog, the Premium limit boxes
//! and the tag colour picker (tdesktop `window/window_filters_menu.cpp`,
//! `ui/chat/more_chats_bar.cpp`, `boxes/premium_limits_box.cpp`,
//! `boxes/filters/edit_filter_box.cpp`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_theme::{accent, peer_name_color, text_menu};
use super::context_menu_keys::context_menu_item;
use super::folder_share::{chat_title, finish_dialog};
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::menu_surface::MenuSurface;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::folder_limits::{
    FolderLimitKind, TAG_COLOR_COUNT, limit_box_text, new_chats_bar_text, tag_choice_allowed,
    tag_picker_visible, tag_shown_choice,
};
use quill::lang::{keys, tr, tr_with, trn};
use std::collections::HashSet;

/// Which tab a folder context menu targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FolderTabTarget {
    All,
    Folder(i32),
    Newsfeed,
}

/// The right-click menu of a folder tab: which tab and where the click landed.
#[derive(Clone, Copy, Debug)]
pub(super) struct FolderTabMenu {
    pub target: FolderTabTarget,
    pub position: Point<Pixels>,
}

/// Where the join of a shared folder's new chats stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JoinStage {
    /// The user is ticking chats.
    Choosing,
    /// `processChatFolderNewChats` is out. Its answer closes the box (the
    /// offer is gone), or sends it back to `Choosing` with the ticks
    /// kept (the request failed and the offer stands).
    Joining { request: quill::ids::RequestId },
}

/// The join dialog of a shared folder's new chats.
pub(super) struct FolderNewChatsDialog {
    pub folder_id: i32,
    pub selected: HashSet<i64>,
    pub stage: JoinStage,
}

impl FolderNewChatsDialog {
    /// The ticked chats the folder still offers, in id order: the offer
    /// changes while the box is open (a chat joined elsewhere, the owner
    /// removed one), and only what is still offered can be joined.
    pub fn still_offered(&self, offered: &[i64]) -> Vec<i64> {
        let mut ids: Vec<i64> = offered
            .iter()
            .copied()
            .filter(|id| self.selected.contains(id))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

/// A tag chip: the folder name in capitals, tinted with the folder colour
/// (tdesktop `Ui::ChatsFilterTag`).
pub(super) fn tag_chip(text: String, color_id: i32) -> Div {
    let color = peer_name_color(color_id);
    div()
        .flex_none()
        .h(px(16.))
        .px(px(5.))
        .rounded_sm()
        .bg(color.opacity(0.16))
        .text_color(color)
        .text_size(px(10.))
        .line_height(px(16.))
        .font_semibold()
        .child(text)
}

impl QuillApp {
    fn is_premium(&self) -> bool {
        self.session().is_some_and(|s| s.my_is_premium())
    }

    // ------------------------------------------------------------------
    // Folder tab menu
    // ------------------------------------------------------------------

    pub(super) fn open_folder_tab_menu(
        &mut self,
        target: FolderTabTarget,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.message_ui
            .menu
            .open_folder_tab(FolderTabMenu { target, position });
        cx.notify();
    }

    /// Whether any chat of the folder (or any chat at all for `None`) is
    /// unread: the menu shows "Mark as read" only then (tdesktop
    /// `MarkAsReadMenu::AddChatListAction`).
    fn folder_has_unread(&self, folder_id: Option<i32>) -> bool {
        self.session().is_some_and(|s| {
            s.chats.values().any(|c| {
                c.is_unread()
                    && match folder_id {
                        Some(id) => c.folder_positions.contains_key(&id),
                        None => c.in_main_list(),
                    }
            })
        })
    }

    /// "Mark as read" for one folder (`readChatList`), or the main list.
    pub(super) fn mark_folder_read(&mut self, folder_id: Option<i32>, cx: &mut Context<Self>) {
        let Some(folder_id) = folder_id else {
            self.mark_all_chats_as_read(false, cx);
            return;
        };
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.mark_folder_as_read(folder_id) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_FOLDER_READ,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.mark_chats_read_locally(|chat| chat.folder_positions.contains_key(&folder_id));
        }
        cx.notify();
    }

    /// The menu itself, in tdesktop's order: Edit folder, Mark as read,
    /// Remove (plus Share folder, which Quill keeps beside Edit). The All
    /// tab offers Mark all as read and the folder settings.
    pub(super) fn folder_tab_menu_overlay(
        &self,
        menu: FolderTabMenu,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = |id: &'static str,
                    icon: IconName,
                    label: &'static str,
                    attention: bool,
                    on_click: Box<dyn Fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>)>,
                    cx: &mut Context<QuillApp>| {
            let color = if attention {
                Hsla::from(danger_dark())
            } else {
                Hsla::from(text_menu())
            };
            context_menu_item(id, icon, label, color, true, &self.frame.menu.items, cx)
                .test_support()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.message_ui.menu.close_menu();
                    on_click(this, window, cx);
                    cx.notify();
                }))
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        match menu.target {
            FolderTabTarget::Folder(folder_id) => {
                let unread = self.folder_has_unread(Some(folder_id));
                rows.push(item(
                    "folder-menu-edit",
                    IconName::Pencil,
                    tr(keys::FILTERS_EDIT),
                    false,
                    Box::new(move |this, window, cx| this.open_folder_edit(folder_id, window, cx)),
                    cx,
                ));
                rows.push(item(
                    "folder-menu-share",
                    IconName::Link,
                    tr(keys::FILTERS_LINK),
                    false,
                    Box::new(move |this, window, cx| this.open_folder_share(folder_id, window, cx)),
                    cx,
                ));
                if unread {
                    rows.push(item(
                        "folder-menu-read",
                        IconName::CircleCheck,
                        tr(keys::CONTEXT_MARK_READ),
                        false,
                        Box::new(move |this, _, cx| this.mark_folder_read(Some(folder_id), cx)),
                        cx,
                    ));
                }
                rows.push(item(
                    "folder-menu-remove",
                    IconName::Trash,
                    tr(keys::FILTERS_REMOVE_YES),
                    true,
                    Box::new(move |this, _, cx| this.open_folder_delete(folder_id, cx)),
                    cx,
                ));
            }
            FolderTabTarget::All => {
                let unread = self.folder_has_unread(None);
                if unread {
                    rows.push(item(
                        "folder-menu-read-all",
                        IconName::CircleCheck,
                        tr(keys::Q_CHATLIST_MARK_ALL_AS_READ),
                        false,
                        Box::new(|this, _, cx| this.mark_folder_read(None, cx)),
                        cx,
                    ));
                }
                rows.push(item(
                    "folder-menu-setup",
                    IconName::Settings,
                    tr(keys::FILTERS_SETUP_MENU),
                    false,
                    Box::new(|this, _, cx| this.open_folder_manage(cx)),
                    cx,
                ));
            }
            FolderTabTarget::Newsfeed => {
                rows.push(item(
                    "folder-menu-hide-newsfeed",
                    IconName::EyeOff,
                    tr(keys::Q_NEWSFEED_HIDE),
                    false,
                    Box::new(|this, _, cx| this.hide_newsfeed(cx)),
                    cx,
                ));
            }
        }
        let panel = div()
            .id("folder-tab-menu-panel")
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::REGION_MENU)
            .occlude()
            .flex()
            .flex_col()
            .min_w(px(200.))
            .menu_panel(self.menu_look(), cx)
            .children(rows);
        DismissLayer::menu(
            "folder-tab-menu-overlay",
            cx.listener(|this, _, _, cx| {
                this.message_ui.menu.close_menu();
                cx.notify();
            }),
        )
        .layer(|layer| layer.track_focus(&self.frame.menu.focus))
        .anchored(menu.position, panel, self.look(), cx)
        .focus_trap("folder-tab-menu-focus", &self.frame.menu.focus)
    }

    // ------------------------------------------------------------------
    // "N new chats" bar of a shared folder
    // ------------------------------------------------------------------

    /// Ask for the open shared folder's new chats (the driver keeps to the
    /// update period). Called when a folder opens and from the poll loop.
    pub(super) fn poll_folder_new_chats(&mut self) {
        let (Some(folder_id), Some(live)) = (self.chat_list.view.folder(), self.live.as_mut())
        else {
            return;
        };
        let _ = live.driver.fetch_folder_new_chats(folder_id);
    }

    /// The bar above the list of a shared folder with new chats.
    pub(super) fn folder_new_chats_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let folder_id = self.chat_list.view.folder()?;
        let new_chats = &self.session()?.chat_list.folder_new_chats;
        if new_chats.get(&folder_id).is_none_or(Vec::is_empty) {
            return None;
        }
        self.folder_new_chats_bar_body(cx)
    }

    /// `folder_new_chats_bar` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn folder_new_chats_bar_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let folder_id = self.chat_list.view.folder()?;
        let count = self
            .session()?
            .chat_list
            .folder_new_chats
            .get(&folder_id)
            .map_or(0, Vec::len);
        if count == 0 {
            return None;
        }
        let (title, subtitle) = new_chats_bar_text(count);
        Some(
            div()
                .id("folder-new-chats-bar")
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap_2()
                .pl_3()
                .pr_1()
                .py_1()
                .bg(cx.theme().accent.opacity(0.10))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .id("folder-new-chats-open")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .role(Role::Button)
                        .aria_label(format!("{title}. {subtitle}"))
                        .tab_index(0)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_folder_new_chats(folder_id, cx);
                        }))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .truncate()
                                .text_color(Hsla::from(accent()))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(cx.theme().muted_foreground)
                                .child(subtitle),
                        ),
                )
                .child(
                    Button::new("folder-new-chats-dismiss")
                        .icon(IconName::X)
                        .small()
                        .ghost()
                        .tooltip(tr(keys::Q_CHATLIST_HIDE))
                        .accessibility_label(tr(keys::Q_CHATLIST_HIDE_NEW_CHATS))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dismiss_folder_new_chats(folder_id, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    /// The bar's ✕: tell Telegram the offer is hidden (empty list).
    fn dismiss_folder_new_chats(&mut self, folder_id: i32, cx: &mut Context<Self>) {
        match self.live.as_mut() {
            Some(live) => {
                if let Err(err) = live.driver.process_folder_new_chats(folder_id, &[]) {
                    self.set_note(StatusNote::error(user_error_for(
                        keys::Q_NOTES_FAILED_HIDE_NEW_CHATS,
                        &err,
                    )));
                }
            }
            None => {
                if let Some(session) = self.demo_session.as_mut() {
                    session.chat_list.folder_new_chats.remove(&folder_id);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn open_folder_new_chats(&mut self, folder_id: i32, cx: &mut Context<Self>) {
        let ids: Vec<i64> = self
            .session()
            .and_then(|s| s.chat_list.folder_new_chats.get(&folder_id).cloned())
            .unwrap_or_default();
        self.folders.new_chats_dialog = Some(FolderNewChatsDialog {
            folder_id,
            selected: ids.into_iter().collect(),
            stage: JoinStage::Choosing,
        });
        self.open_box(DialogKind::FolderNewChats);
        cx.notify();
    }

    pub(super) fn close_folder_new_chats(&mut self, cx: &mut Context<Self>) {
        self.folders.new_chats_dialog = None;
        cx.notify();
    }

    fn confirm_folder_new_chats(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.folders.new_chats_dialog.as_ref() else {
            return;
        };
        if matches!(dialog.stage, JoinStage::Joining { .. }) {
            return;
        }
        let offered: Vec<i64> = self
            .session()
            .and_then(|s| s.chat_list.folder_new_chats.get(&dialog.folder_id).cloned())
            .unwrap_or_default();
        let ids = dialog.still_offered(&offered);
        let folder_id = dialog.folder_id;
        if ids.is_empty() && !dialog.selected.is_empty() {
            // Everything ticked has left the offer: nothing to join.
            self.close_folder_new_chats(cx);
            return;
        }
        match self.live.as_mut() {
            Some(live) => match live.driver.process_folder_new_chats(folder_id, &ids) {
                Ok(Some(request)) => {
                    if let Some(dialog) = self.folders.new_chats_dialog.as_mut() {
                        dialog.stage = JoinStage::Joining { request };
                    }
                    self.set_note(match ids.len() {
                        0 => StatusNote::silent(tr(keys::Q_CHATLIST_NEW_CHATS_HIDDEN)),
                        1 => StatusNote::silent(tr(keys::Q_CHATLIST_JOINING_1_CHAT)),
                        n => StatusNote::silent(trn(keys::Q_CHATLIST_JOINING_CHATS, n)),
                    });
                }
                // Nothing to wait on (no connection path took it).
                Ok(None) => self.set_note(StatusNote::error(tr(
                    keys::Q_NOTES_FAILED_PROCESS_NEW_CHATS,
                ))),
                // Nothing went out: the box stays for another try.
                Err(err) => self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_PROCESS_NEW_CHATS,
                    &err,
                ))),
            },
            None => {
                if let Some(session) = self.demo_session.as_mut() {
                    session.chat_list.folder_new_chats.remove(&folder_id);
                }
                self.folders.new_chats_dialog = None;
            }
        }
        cx.notify();
    }

    /// Each window's frame, while the box is shown there: the join it sent
    /// was answered. The offer gone means it went through and the box
    /// closes; the offer standing means it failed (its note is up), and
    /// the box is for choosing again, the ticks kept.
    pub(in crate::ui) fn folder_new_chats_upkeep(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.folders.new_chats_dialog.as_ref() else {
            return;
        };
        let JoinStage::Joining { request } = dialog.stage else {
            return;
        };
        let Some(session) = self.session() else {
            return;
        };
        if session.requests.get(request).is_some() {
            return;
        }
        let offered = session
            .chat_list
            .folder_new_chats
            .contains_key(&dialog.folder_id);
        if offered {
            if let Some(dialog) = self.folders.new_chats_dialog.as_mut() {
                dialog.stage = JoinStage::Choosing;
            }
        } else {
            self.close_folder_new_chats(cx);
            self.close_kit_dialog_if_done(DialogKind::FolderNewChats, window, cx);
        }
        cx.notify();
    }

    pub(super) fn build_folder_new_chats_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::FolderNewChats, |this, _, cx| {
                this.close_folder_new_chats(cx);
            });
        app.update(cx, |this, cx| {
            let Some(state) = this.folders.new_chats_dialog.as_ref() else {
                return dialog
                    .overlay(true)
                    .title(crate::ui::shell::dialog_title(tr(
                        keys::FILTERS_BY_LINK_MORE,
                    )))
                    .on_close(on_close.clone());
            };
            let muted = cx.theme().muted_foreground;
            let folder_id = state.folder_id;
            let folder_name = this
                .session()
                .and_then(|s| s.chat_list.chat_folders.iter().find(|f| f.id == folder_id))
                .map(|f| f.name.clone())
                .unwrap_or_default();
            let chats: Vec<i64> = this
                .session()
                .and_then(|s| s.chat_list.folder_new_chats.get(&folder_id).cloned())
                .unwrap_or_default();
            let all_selected =
                !chats.is_empty() && chats.iter().all(|id| state.selected.contains(id));
            let selected = state.still_offered(&chats).len();
            let joining = matches!(state.stage, JoinStage::Joining { .. });
            let select_ids = chats.clone();
            let mut body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().text_sm().child(tr_with(
                    keys::FILTERS_BY_LINK_MORE_SURE,
                    &[("folder", &folder_name.to_string())],
                )));
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(trn(keys::FILTERS_BY_LINK_JOIN, chats.len())),
                    )
                    .child(
                        Button::new("folder-new-chats-select-all")
                            .label(if all_selected {
                                tr(keys::FILTERS_BY_LINK_DESELECT)
                            } else {
                                tr(keys::FILTERS_BY_LINK_SELECT)
                            })
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(dialog) = this.folders.new_chats_dialog.as_mut() {
                                    if select_ids.iter().all(|id| dialog.selected.contains(id)) {
                                        dialog.selected.clear();
                                    } else {
                                        dialog.selected = select_ids.iter().copied().collect();
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            );
            let mut list = div()
                .id("folder-new-chats-list")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(240.))
                .overflow_y_scroll()
                .with_scrollbar();
            for chat_id in chats {
                let checked = state.selected.contains(&chat_id);
                list = list.child(
                    Checkbox::new(("folder-new-chat", chat_id as u64))
                        .checked(checked)
                        .label(chat_title(this.session(), chat_id))
                        .on_click(cx.listener(move |this, &on, _, cx| {
                            if let Some(dialog) = this.folders.new_chats_dialog.as_mut() {
                                if on {
                                    dialog.selected.insert(chat_id);
                                } else {
                                    dialog.selected.remove(&chat_id);
                                }
                            }
                            cx.notify();
                        })),
                );
            }
            body = body.child(list).child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::FILTERS_BY_LINK_ABOUT)),
            );
            let footer = div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("folder-new-chats-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_folder_new_chats(cx);
                            this.close_kit_dialog_if_done(DialogKind::FolderNewChats, window, cx);
                        })),
                )
                .child(
                    Button::new("folder-new-chats-join")
                        .label(trn(keys::FILTERS_BY_LINK_AND_JOIN_BUTTON, selected))
                        .loading(joining)
                        .disabled(selected == 0 || joining)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm_folder_new_chats(cx);
                            this.close_kit_dialog_if_done(DialogKind::FolderNewChats, window, cx);
                        })),
                )
                .into_any_element();
            finish_dialog(
                dialog,
                tr(keys::FILTERS_BY_LINK_MORE).into(),
                body.into_any_element(),
                Some(footer),
                on_close,
            )
        })
    }

    // ------------------------------------------------------------------
    // Limit boxes
    // ------------------------------------------------------------------

    /// Open the limit box for `kind` and ask Telegram for its Premium
    /// value when we do not know it yet.
    pub(super) fn show_folder_limit(&mut self, kind: FolderLimitKind, cx: &mut Context<Self>) {
        self.folders.limit_box = Some(kind);
        self.open_box(DialogKind::FolderLimit);
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.fetch_premium_limit(kind);
        }
        cx.notify();
    }

    /// Poll-loop half: a request that failed on a limit opens its box, in
    /// the window of the box that sent the request. That box's own answer
    /// ends its wait; no other box is touched.
    pub(super) fn drain_folder_limit(&mut self, cx: &mut Context<Self>) -> bool {
        let hit = match self.live.as_mut() {
            Some(live) => live.driver.session.chat_list.take_folder_limit_hit(),
            None => self
                .demo_session
                .as_mut()
                .and_then(|s| s.chat_list.take_folder_limit_hit()),
        };
        let Some((kind, request)) = hit else {
            return false;
        };
        // The limit box goes where the box whose request hit the limit
        // is, not to the main window this poll runs in.
        let waiting = self.folder_box_of_request(request);
        let asker = self.windows.window_of_box(waiting);
        self.as_asked_by(asker, |this| this.show_folder_limit(kind, cx));
        true
    }

    /// The folder box that sent `request` (the one waiting on its answer).
    /// A request no open box owns (it was closed meanwhile) goes to the
    /// editor's window, as the limit box is the editor's follow-up.
    fn folder_box_of_request(&self, request: Option<quill::ids::RequestId>) -> DialogKind {
        use crate::ui::dialogs::{FolderLoad, InviteStage, LinkOp};
        let owns = |wanted: Option<quill::ids::RequestId>| request.is_some() && request == wanted;
        let invite = self.folders.invite.as_ref().and_then(|d| match d.stage {
            InviteStage::Adding { request, .. } => Some(request),
            _ => None,
        });
        let share = self.folders.share.as_ref().and_then(|d| match d.view.op() {
            LinkOp::Saving(request) => Some(*request),
            LinkOp::Idle | LinkOp::Failed(_) => None,
        });
        let editor = self.folders.editor.as_ref().and_then(|d| match d.load {
            FolderLoad::Saving(request) => Some(request),
            _ => None,
        });
        if owns(invite) {
            DialogKind::FolderInvite
        } else if owns(share) {
            DialogKind::FolderShare
        } else if owns(editor) {
            DialogKind::FolderEditor
        } else if self.folders.invite.is_some() {
            DialogKind::FolderInvite
        } else if self.folders.share.is_some() {
            DialogKind::FolderShare
        } else {
            DialogKind::FolderEditor
        }
    }

    pub(super) fn build_folder_limit_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::FolderLimit, |this, _, cx| {
                this.folders.limit_box = None;
                cx.notify();
            });
        app.update(cx, |this, cx| {
            let Some(kind) = this.folders.limit_box else {
                return dialog
                    .overlay(true)
                    .title(crate::ui::shell::dialog_title(tr(
                        keys::FILTERS_LIMIT_TITLE,
                    )))
                    .on_close(on_close.clone());
            };
            let premium = this.is_premium();
            let (current, premium_value) = this
                .session()
                .map(|s| {
                    (
                        s.chat_list.folder_limits.current(kind, premium),
                        s.chat_list.folder_limits.premium_value(kind),
                    )
                })
                .unwrap_or((0, 0));
            let (title, message) = limit_box_text(kind, current, premium_value, premium);
            let muted = cx.theme().muted_foreground;
            let mut body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(div().id("folder-limit-text").text_sm().child(message));
            // Free versus Premium, as the bar of tdesktop's limit box.
            if kind != FolderLimitKind::Tags {
                let pill = |label: &'static str, value: i32, active: bool, cx: &App| {
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_1p5()
                        .rounded_md()
                        .bg(if active {
                            cx.theme().accent.opacity(0.18)
                        } else {
                            cx.theme().muted
                        })
                        .text_sm()
                        .child(div().text_color(muted).child(label))
                        .child(div().font_semibold().child(value.to_string()))
                };
                let free = this
                    .session()
                    .map_or(current, |s| s.chat_list.folder_limits.default_value(kind));
                let plus = premium_value;
                body = body.child(
                    div()
                        .flex()
                        .gap_2()
                        .child(pill(tr(keys::Q_CHATLIST_FREE), free, !premium, cx))
                        .child(pill(tr(keys::Q_CHATLIST_PREMIUM), plus, premium, cx)),
                );
            }
            let mut footer = div().flex().justify_end().gap_2().child(
                Button::new("folder-limit-close")
                    .label(if premium {
                        "OK"
                    } else {
                        tr(keys::Q_CHATLIST_NOT_NOW)
                    })
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.folders.limit_box = None;
                        cx.notify();
                        this.close_kit_dialog_if_done(DialogKind::FolderLimit, window, cx);
                    })),
            );
            if !premium {
                footer = footer.child(
                    Button::new("folder-limit-premium")
                        .label(if kind == FolderLimitKind::Tags {
                            tr(keys::Q_CHATLIST_GET_PREMIUM)
                        } else {
                            tr(keys::Q_CHATLIST_INCREASE_LIMIT)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.folders.limit_box = None;
                            match kind.premium_ref() {
                                Some(start_ref) => this.open_premium_from(&start_ref, cx),
                                None => this.open_premium_to_buy(
                                    quill::premium_hub::BusinessFeature::ChatFolderTags,
                                    cx,
                                ),
                            }
                            this.close_kit_dialog_if_done(DialogKind::FolderLimit, window, cx);
                        })),
                );
            }
            finish_dialog(
                dialog,
                title,
                body.into_any_element(),
                Some(footer.into_any_element()),
                on_close,
            )
        })
    }

    // ------------------------------------------------------------------
    // Tag colour picker
    // ------------------------------------------------------------------

    /// A click on a tag colour (`-1` = No tag). Colours need Premium with
    /// folder tags on: a free account gets the tags preview (tdesktop
    /// `ShowPremiumPreviewToBuy(FilterTags)`), a Premium one with tags
    /// off the notice.
    fn choose_folder_tag_color(&mut self, color_id: i32, cx: &mut Context<Self>) {
        let (premium, tags_enabled) = (
            self.is_premium(),
            self.session()
                .is_some_and(|s| s.chat_list.are_folder_tags_enabled),
        );
        if !premium {
            self.open_premium_to_buy(quill::premium_hub::BusinessFeature::ChatFolderTags, cx);
            return;
        }
        if !tag_choice_allowed(premium, tags_enabled) {
            self.show_folder_limit(FolderLimitKind::Tags, cx);
            return;
        }
        if let Some(dialog) = self.folders.editor.as_mut() {
            dialog.editor.color_id = color_id;
        }
        cx.notify();
    }

    /// "Folder color in chat list": seven colours and No tag, with a
    /// preview of the tag. Hidden for a Premium account whose folder tags
    /// are off (nothing to show), like tdesktop.
    pub(super) fn folder_tag_picker(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.folders.editor.as_ref()?;
        let premium = self.is_premium();
        let tags_enabled = self
            .session()
            .is_some_and(|s| s.chat_list.are_folder_tags_enabled);
        if !tag_picker_visible(premium, tags_enabled) {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let chosen = tag_shown_choice(dialog.editor.color_id, premium);
        let preview_name = {
            let name = dialog.editor.name.trim().to_string();
            if name.is_empty() {
                dialog.name_input.read(cx).value().trim().to_string()
            } else {
                name
            }
        };
        let preview = if chosen < 0 {
            div()
                .text_xs()
                .text_color(muted)
                .child(tr(keys::FILTERS_TAG_COLOR_NO))
                .into_any_element()
        } else {
            tag_chip(
                if preview_name.is_empty() {
                    "FOLDER".to_string()
                } else {
                    preview_name.to_uppercase()
                },
                chosen,
            )
            .into_any_element()
        };
        let mut row = div().id("folder-tag-colors").flex().items_center().gap_2();
        for color_id in (0..TAG_COLOR_COUNT).chain(std::iter::once(-1)) {
            let selected = chosen == color_id;
            let fill = if color_id < 0 {
                muted.opacity(0.35)
            } else {
                peer_name_color(color_id)
            };
            row = row.child(
                div()
                    .id(("folder-tag-color", (color_id + 1) as usize))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(26.))
                    .rounded_full()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if selected {
                        Hsla::from(accent())
                    } else {
                        transparent_black()
                    })
                    .role(Role::RadioButton)
                    .aria_selected(selected)
                    .aria_label(if color_id < 0 {
                        tr(keys::FILTERS_TAG_COLOR_NO).to_string()
                    } else {
                        tr_with(
                            keys::Q_CHATLIST_TAG_COLOR,
                            &[("color_id_1", &(color_id + 1).to_string())],
                        )
                    })
                    .tab_index(0)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_folder_tag_color(color_id, cx);
                    }))
                    .child(
                        div()
                            .size(px(18.))
                            .rounded_full()
                            .bg(fill)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(color_id < 0, |this| {
                                this.child(
                                    Icon::new(if premium { IconName::X } else { IconName::Lock })
                                        .size(px(11.))
                                        .text_color(muted),
                                )
                            }),
                    ),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(muted)
                                .child(tr(keys::FILTERS_TAG_COLOR_SUBTITLE)),
                        )
                        .child(preview),
                )
                .child(row)
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::FILTERS_TAG_COLOR_ABOUT)),
                )
                .into_any_element(),
        )
    }
}

crate::ui::shell::register_dialogs! {
    /// A folder limit box / the folder tag Premium notice.
    FolderLimit => DialogSpec::new(
        1300,
        |app| app.folders.limit_box.is_some(),
        QuillApp::build_folder_limit_dialog,
    )
    .close(|app, _, cx| {
            app.folders.limit_box = None;
            cx.notify();
        }),

    /// The shared folder's "N new chats" join dialog.
    FolderNewChats => DialogSpec::new(
        2200,
        |app| app.folders.new_chats_dialog.is_some(),
        QuillApp::build_folder_new_chats_dialog,
    )
    .close(|app, _, cx| app.close_folder_new_chats(cx)),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "folder_extras_tests.rs"]
mod tests;
