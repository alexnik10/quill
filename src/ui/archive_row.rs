//! The "Archived chats" row of the chat list, as in Telegram Desktop
//! (`Data::Folder` fixed on top of the main list): the archive avatar, the
//! names of the newest archived chats as the preview, a muted unread badge,
//! a slim collapsed bar, and the context menu with Collapse / Move to main
//! menu. State and rules live in `quill::chatlist_archive`.
#![deny(clippy::indexing_slicing)]

use super::app::{ChatListFilter, QuillApp};
use super::chat_list::pictures::{ListForm, PictureMarks, named, picture_cell};
use super::chat_list_keys::ListRow;
use super::chat_row::{RowTextStyle, row_body, row_lines};
use super::context_menu_keys::context_menu_item;
use super::pressable::PressableDiv;
use super::*;
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::line_room::LineRoom;
use crate::ui::menu_surface::MenuSurface;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chat_row_a11y::format_archive_row_label;
use quill::chatlist_archive::{ArchiveRowSummary, COLLAPSED_BAR_HEIGHT};
use quill::lang::{keys, tr};
use quill::style::{RowText, Shape};

/// `lng_archived_name`.
fn title() -> &'static str {
    tr(keys::ARCHIVED_NAME)
}

/// Muted unread counter (`PaintUnreadBadge` with `muted = true`).
fn muted_badge(text: String, m: &Shape, cx: &App) -> AnyElement {
    div()
        .id("archive-unread")
        .flex_none()
        .h(px(m.chat_row_counter_height))
        .min_w(px(m.chat_row_counter_height))
        .px(px(m.chat_row_counter_side_padding))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().muted_foreground.opacity(0.55))
        .text_color(text_on_fill())
        .row_text(m.counter_text())
        .child(text)
        .into_any_element()
}

/// The archive userpic (`dialogsArchiveUserpic` on a grey disc).
fn archive_avatar(size: f32) -> AnyElement {
    div()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .bg(bg_badge_muted())
        .flex()
        .items_center()
        .justify_center()
        .child(
            Icon::new(IconName::Archive)
                .size(px(size * 0.5))
                .text_color(text_on_fill()),
        )
        .into_any_element()
}

/// `ComposeFolderListEntryText`: newest archived chats' names, those with
/// unread messages in semibold and the full text colour, the rest muted,
/// then "and N more chats".
fn names_line(summary: &ArchiveRowSummary, text_style: RowText, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let strong = cx.theme().foreground;
    // One text run so an overlong list ends in an ellipsis; unread names
    // are highlighted ranges.
    let (text, unread) = summary.text_and_unread();
    let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = unread
        .into_iter()
        .map(|range| {
            (
                range,
                HighlightStyle {
                    color: Some(strong),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
            )
        })
        .collect();
    div()
        .min_w_0()
        .flex_1()
        .truncate()
        .row_text(text_style)
        .text_color(muted)
        .child(super::bidi_line::one_line(text, highlights, Vec::new()))
        .into_any_element()
}

impl QuillApp {
    /// Show the archive: the Archived category is Quill's opened-folder
    /// view (tdesktop `openFolder`).
    pub(super) fn open_archive_folder(&mut self, cx: &mut Context<Self>) {
        self.set_chat_list_view(ChatListFilter::Archived, None);
        self.chat_list.tab = SidebarTab::Chats;
        cx.notify();
    }

    /// Context-menu action: collapse / expand the row
    /// (`setArchiveCollapsed`).
    pub(super) fn toggle_archive_collapsed(&mut self, cx: &mut Context<Self>) {
        let collapsed = !self.appearance.archive_collapsed;
        self.set_appearance(cx, |a| a.archive_collapsed = collapsed);
    }

    /// Context-menu action: move the archive between the chat list and the
    /// main menu (`setArchiveInMainMenu`).
    pub(super) fn toggle_archive_in_main_menu(&mut self, cx: &mut Context<Self>) {
        let moved = !self.appearance.archive_in_main_menu;
        self.set_appearance(cx, |a| a.archive_in_main_menu = moved);
        if moved {
            // Quill's menu is a dropdown (no right click on its entries),
            // so the toast names the way back instead.
            self.set_note(StatusNote::silent(tr(
                keys::Q_CHATLIST_ARCHIVE_MOVED_TO_THE_MAIN,
            )));
        }
        // Leaving the folder view when the row it came from is gone would
        // strand nobody: the Archived tab stays available.
    }

    /// The full "Archived chats" row.
    pub(super) fn archive_row_element(
        &mut self,
        height: Pixels,
        selecting: bool,
        pos_in_set: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = self
            .session()
            .and_then(|s| s.archive_row_summary())
            .unwrap_or_default();
        let badge = summary.badge();
        let m = self.shape();
        let sizes = m.chat_sizes();
        let form = self.chat_list.folder_tags.form;
        div()
            .id("archive-row")
            .a11y_tag(quill::agent::ui_driver::redact::ARCHIVE)
            .w_full()
            .px(px(m.chat_row_side_padding))
            .h(height)
            .flex()
            .flex_col()
            .justify_center()
            .rounded(self.list_row_corners(cx))
            .cursor_pointer()
            .pressable(cx.theme())
            .map(|row| super::chat_list_a11y::chat_list_aux_row_role(row, selecting))
            .aria_label(format_archive_row_label(
                summary.unread_chats,
                Some(&summary.text()),
            ))
            // Clear on glass cards, as every chat row is.
            .bg(self.list_row_fill(cx))
            .on_click(cx.listener(|this, _, _, cx| this.open_archive_folder(cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.message_ui.menu.open_archive(event.position);
                    cx.notify();
                }),
            )
            .when(form == ListForm::Pictures, |row| {
                let marks = PictureMarks {
                    counter: badge.clone().map(|text| muted_badge(text, &m, cx)),
                    ..Default::default()
                };
                named(row, title().into()).child(picture_cell(
                    archive_avatar(m.archive_row_photo),
                    marks,
                    cx.theme().sidebar,
                    m.archive_row_photo,
                ))
            })
            .when(form == ListForm::Full, |this| {
                this.child(
                    row_body(&m, &sizes, height)
                        .child(archive_avatar(m.archive_row_photo))
                        .child(row_lines(
                            &m,
                            &sizes,
                            [
                                div()
                                    .row_text(sizes.name)
                                    .min_w_0()
                                    .truncate()
                                    .line_room(sizes.name.size, sizes.line)
                                    .child(title()),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(names_line(&summary, sizes.preview, cx))
                                    .when_some(badge, |this, text| {
                                        this.child(muted_badge(text, &m, cx))
                                    }),
                            ],
                        )),
                )
            })
            .map(|row| self.chat_list_nav_row(row, ListRow::Archive, false, pos_in_set, cx))
            .into_any_element()
    }

    /// The collapsed archive: a slim bar with the title and the badge
    /// (`PaintCollapsedRow`, `st::dialogsImportantBarHeight`).
    pub(super) fn archive_bar_element(
        &mut self,
        selecting: bool,
        pos_in_set: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let summary = self.session().and_then(|s| s.archive_row_summary());
        let m = self.shape();
        let unread_chats = summary.as_ref().map_or(0, |s| s.unread_chats);
        let badge = summary.and_then(|s| s.badge());
        let pictures = self.chat_list.folder_tags.form == ListForm::Pictures;
        div()
            .id("archive-bar")
            .a11y_tag(quill::agent::ui_driver::redact::ARCHIVE)
            .w_full()
            .px(px(m.archive_bar_side_padding()))
            .h(px(COLLAPSED_BAR_HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .pressable(cx.theme())
            .map(|row| super::chat_list_a11y::chat_list_aux_row_role(row, selecting))
            .aria_label(format_archive_row_label(unread_chats, None))
            // Clear on glass cards, as every chat row is.
            .bg(self.list_row_fill(cx))
            .on_click(cx.listener(|this, _, _, cx| this.open_archive_folder(cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.message_ui.menu.open_archive(event.position);
                    cx.notify();
                }),
            )
            .map(|bar| {
                if !pictures {
                    return bar
                        .child(div().row_text(m.chat_sizes().name).child(title()))
                        .when_some(badge, |this, text| this.child(muted_badge(text, &m, cx)));
                }
                // The slim bar: the archive's mark and its counter.
                named(bar, title().into())
                    .justify_center()
                    .gap_1()
                    .child(Icon::new(IconName::Archive).size(px(14.)))
                    .when_some(badge, |this, text| this.child(muted_badge(text, &m, cx)))
            })
            .map(|row| self.chat_list_nav_row(row, ListRow::Archive, false, pos_in_set, cx))
            .into_any_element()
    }

    /// Right-click menu of the archive row, in tdesktop's order
    /// (`Filler::fillArchiveActions`): Collapse / Expand (unless the
    /// archive lives in the main menu), Move to main menu / chat list,
    /// Mark all as read, then Archive settings.
    pub(super) fn archive_menu_overlay(
        &self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapsed = self.appearance.archive_collapsed;
        let in_menu = self.appearance.archive_in_main_menu;
        let any_unread = self
            .session()
            .and_then(|s| s.archive_row_summary())
            .is_some_and(|summary| summary.unread_chats > 0);
        let item = |id: &'static str,
                    icon: IconName,
                    label: &'static str,
                    on_click: Box<dyn Fn(&mut QuillApp, &mut Context<QuillApp>)>,
                    cx: &mut Context<QuillApp>| {
            context_menu_item(
                id,
                icon,
                label,
                text_menu().into(),
                true,
                &self.frame.menu.items,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.message_ui.menu.close_menu();
                on_click(this, cx);
                cx.notify();
            }))
            .into_any_element()
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        if !in_menu {
            rows.push(item(
                "archive-menu-collapse",
                IconName::ChevronsUpDown,
                if collapsed {
                    tr(keys::CONTEXT_ARCHIVE_EXPAND)
                } else {
                    tr(keys::CONTEXT_ARCHIVE_COLLAPSE)
                },
                Box::new(|this, cx| this.toggle_archive_collapsed(cx)),
                cx,
            ));
        }
        rows.push(item(
            "archive-menu-main-menu",
            IconName::Menu,
            if in_menu {
                tr(keys::CONTEXT_ARCHIVE_TO_LIST)
            } else {
                tr(keys::CONTEXT_ARCHIVE_TO_MENU)
            },
            Box::new(|this, cx| this.toggle_archive_in_main_menu(cx)),
            cx,
        ));
        if any_unread {
            rows.push(item(
                "archive-menu-read",
                IconName::CircleCheck,
                tr(keys::Q_CHATLIST_MARK_ALL_AS_READ),
                Box::new(|this, cx| this.mark_all_chats_as_read(true, cx)),
                cx,
            ));
        }
        rows.push(item(
            "archive-menu-how",
            IconName::Info,
            tr(keys::CONTEXT_ARCHIVE_HOW_DOES_IT_WORK),
            Box::new(|this, cx| this.open_archive_hint(cx)),
            cx,
        ));
        rows.push(item(
            "archive-menu-settings",
            IconName::Settings,
            tr(keys::SETTINGS_ARCHIVE_TITLE),
            Box::new(|this, cx| this.open_archive_settings(cx)),
            cx,
        ));
        let panel = div()
            .id("archive-menu-panel")
            .role(gpui_kit::Role::Group)
            // Cut with the "Archived chats" row: the archive tag sits
            // inside the menu's, so it is read first.
            .a11y_tag(quill::agent::ui_driver::redact::ARCHIVE)
            .occlude()
            .flex()
            .flex_col()
            .min_w(px(200.))
            .menu_panel(self.menu_look(), cx)
            .children(rows);
        DismissLayer::menu(
            "archive-menu-overlay",
            cx.listener(|this, _, _, cx| {
                this.message_ui.menu.close_menu();
                cx.notify();
            }),
        )
        .layer(|layer| layer.track_focus(&self.frame.menu.focus))
        .anchored(
            position,
            div()
                .id("archive-menu-region")
                .role(gpui_kit::Role::Group)
                .a11y_tag(quill::agent::ui_driver::redact::REGION_MENU)
                .child(panel),
            self.look(),
            cx,
        )
        .focus_trap("archive-menu-focus", &self.frame.menu.focus)
    }
}
