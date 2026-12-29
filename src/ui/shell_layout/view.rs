//! `QuillApp` side of the main window's columns: the inputs read from
//! state, the shell row built from [`ShellLayout`], and the chat header's
//! back button for one-column windows.

use super::{
    Columns, DOWNLOADS_PANEL_WIDTH, ForumPane, INFO_PANEL_WIDTH, PanelPane,
    SHARED_MEDIA_PANEL_WIDTH, ShellInput, ShellLayout, chat_pane_width, max_list_width,
    shell_layout,
};
use crate::ui::app::{PaneMode, QuillApp};
use crate::ui::column_resize::ColumnEdge;
use crate::ui::panel_reveal::PanelSet;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::auth::AuthView;
use quill::lang::{keys, tr};
use quill::state::ForumColumn;

impl QuillApp {
    /// The main window's columns this frame.
    pub(in crate::ui) fn shell_layout(&self) -> ShellLayout {
        shell_layout(self.shell_input())
    }

    /// Left and right space outside the conversation pane this frame. The
    /// sign-in, passcode and onboarding screens have no columns, so none.
    pub(in crate::ui) fn chat_insets(&self) -> (Pixels, Pixels) {
        if self.pane_mode() != PaneMode::Ready {
            return (px(0.), px(0.));
        }
        let (left, right) = self.shell_layout().chat_insets(self.folder_rail_width());
        (px(left), px(right))
    }

    /// The one input every column decision reads, forum peek included.
    pub(in crate::ui) fn shell_input(&self) -> ShellInput {
        let width = f32::from(self.frame.main_width);
        let session = self.session();
        let metrics = self.shape();
        ShellInput {
            width,
            rail: self.folder_rail_width(),
            list_width: f32::from(self.frame.sidebar_width),
            strip: self.list_strip(),
            forum_width: f32::from(self.frame.forum_width),
            chat_open: session.is_some_and(|s| s.open_chat_id().is_some())
                || self.newsfeed.is_open(),
            forum: session.map_or(ForumColumn::Hidden, |s| {
                s.forum_column(width, self.forum_peeking())
            }),
            topic_open: session.is_some_and(|s| s.open_forum_topic().is_some()),
            panels: side_panels_width(self.drawn_panels()),
            docked: if self.pane_mode() == PaneMode::Ready {
                self.frame.sidebar.docked(self.frame.sidebar.now())
            } else {
                1.
            },
            panels_shown: self.frame.panels.shown(self.frame.panels.now()),
            columns: Columns::of(&metrics),
        }
    }

    /// Back from the conversation (Escape, the header's back button): the
    /// topic list first in a one-column forum, then back to Newsfeed if opened
    /// from there, else the chat list.
    pub(in crate::ui) fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.newsfeed.is_open() {
            self.close_newsfeed_view(cx);
            return;
        }
        if self.shell_input().back_to_topics() {
            self.deselect_topic_ui(cx);
        } else if self.has_newsfeed_return() {
            self.return_to_newsfeed(window, cx);
        } else {
            self.back_to_chat_list(window, cx);
        }
    }

    /// The chat list's width as laid out (the dragged width, narrowed so
    /// the chat keeps its minimum, or the whole window in one column).
    pub(in crate::ui) fn list_width(&self) -> Pixels {
        self.shell_layout()
            .list
            .map_or(self.frame.sidebar_width, px)
    }

    /// The widest the chat list may be dragged in this window.
    pub(in crate::ui) fn max_list_width(&self) -> Pixels {
        let input = self.shell_input();
        let forum = match shell_layout(input).forum {
            ForumPane::Column { width, .. } if input.forum == ForumColumn::Beside => Some(width),
            _ => None,
        };
        px(max_list_width(
            input.width,
            input.rail,
            forum,
            input.columns.gutter(),
        ))
    }

    /// The panels open in the side column, from state.
    fn open_panels(&self) -> PanelSet {
        PanelSet {
            info: self
                .info_panel_open()
                .then(|| self.session()?.users_state.open_info_panel)
                .flatten(),
            downloads: self.downloads_panel_open(),
            shared_media: self.shared_media_panel_open(),
        }
    }

    /// The info panel that is open (not one sliding out after it closed).
    pub(in crate::ui) fn open_info_target(&self) -> Option<quill::state::InfoPanelTarget> {
        self.open_panels().info
    }

    /// The panels the side column draws this frame: the open ones, or the
    /// ones sliding out after they closed.
    pub(in crate::ui) fn drawn_panels(&self) -> PanelSet {
        self.frame
            .panels
            .drawn(self.open_panels(), self.frame.panels.now())
    }

    /// Once per frame, before the layout: the side column follows the open
    /// panels, and the clock runs while it slides. Filling the window in
    /// the chat's place, it has nowhere to slide.
    fn settle_panels(&mut self, layout: &ShellLayout, cx: &mut Context<Self>) {
        let now = self.frame.panels.now();
        let slides = layout.panels != PanelPane::Fill
            && self.frame.panels.may_slide()
            && crate::ui::motion::ui_motion_enabled(cx);
        self.frame.panels.settle(self.open_panels(), slides, now);
        if self.frame.panels.moving(now) {
            self.request_animation_tick(60, cx);
        }
    }

    /// The row under the title bar: chat list, forum topics, conversation
    /// and side panels, as [`ShellLayout`] places them.
    pub(in crate::ui) fn shell_columns(
        &mut self,
        auth: &AuthView,
        show_phone: bool,
        show_code: bool,
        show_password: bool,
        show_qr: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.frame.main_width = window.viewport_size().width;
        self.note_window_width(window, cx);
        self.keep_shared_media_search_field(window, cx);
        self.settle_list_column(cx);
        let layout = self.shell_layout();
        self.settle_sidebar(&layout, window, cx);
        self.settle_panels(&layout, cx);
        let input = self.shell_input();
        let layout = shell_layout(input);
        self.seed_history_width(chat_pane_width(input, &layout));
        let open = self.session().and_then(|s| s.open_chat_id());
        let list = layout.list.and_then(|list| {
            let column = if self.pane_mode() == PaneMode::Ready {
                self.docked_sidebar(&layout, cx)?
            } else {
                self.sidebar(
                    auth,
                    show_phone,
                    show_code,
                    show_password,
                    show_qr,
                    window,
                    cx,
                )
            };
            Some((list, column))
        });
        let peek = self.sidebar_peek_layer(&layout, cx);
        let can_preview = window.can_preview_files();
        let panels: Vec<AnyElement> = [
            self.info_panel(cx),
            self.downloads_panel(can_preview, cx),
            self.shared_media_panel(can_preview, cx),
        ]
        .into_iter()
        .flatten()
        .collect();
        let is_floating = matches!(
            self.conversation_frame(),
            crate::ui::chrome::frame::ConversationFrame::Floating(_)
        );
        let row = div()
            .id("side-panels")
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::REGION_PANELS)
            .flex()
            .h_full()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .size_full()
                    .when(is_floating, |d| d.tab_group().tab_index(1))
                    .children(panels),
            );
        let gutter = layout.gutter();
        let panels = match layout.panels {
            PanelPane::Hidden => None,
            PanelPane::Column(width) if matches!(layout.columns, Columns::Cards { .. }) => {
                let column = self.panel_card_column(row, width, gutter, cx);
                Some(if layout.panel_column() >= width + gutter {
                    column.into_any_element()
                } else {
                    self.sliding_panels(column, width + gutter, layout.panel_column())
                })
            }
            PanelPane::Column(width) if layout.panel_column() >= width => {
                Some(row.flex_none().w(px(width)).into_any_element())
            }
            PanelPane::Column(width) => {
                Some(self.sliding_panels(row, width, layout.panel_column()))
            }
            PanelPane::Fill => Some(row.flex_1().min_w_0().into_any_element()),
            PanelPane::Over(width) => Some(self.panel_over(row, width, gutter, cx)),
        };
        let forum = match layout.forum {
            ForumPane::Hidden => None,
            pane => Some(self.forum_column_view(open, pane, cx)),
        };
        div()
            .id("quill-shell")
            .relative()
            .flex()
            .flex_1()
            .min_h_0()
            // Outside the peeking column (it blocks the mouse).
            .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| {
                this.sidebar_pointer_moved_away(cx);
            }))
            // A column follows its resize edge while dragged.
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<ColumnEdge>, window, cx| {
                    let x = event.event.position.x - event.bounds.origin.x;
                    this.drag_column_edge(*event.drag(cx), x, window, cx);
                }),
            )
            .when_some(list, |this, (_, column)| {
                this.child(column).when(layout.resize_handle(), |this| {
                    this.child(self.column_resize_handle(ColumnEdge::ChatList, cx))
                })
            })
            .children(forum)
            .when(matches!(layout.forum, ForumPane::Column { .. }), |this| {
                this.child(self.column_resize_handle(ColumnEdge::Topics, cx))
            })
            .when(layout.chat, |this| {
                this.child(self.chat_switch_slot(window, cx))
            })
            .children(panels)
            .children(peek)
            .children(self.forward_drag_banner(&layout, cx))
            .into_any_element()
    }

    /// A docked panel column as a card: `width` wide, its gutter at the
    /// window's right edge, top and bottom.
    fn panel_card_column(
        &self,
        row: Stateful<Div>,
        width: f32,
        gutter: f32,
        cx: &App,
    ) -> Stateful<Div> {
        let chrome = self.chrome();
        div()
            .id("side-panels-card")
            .flex_none()
            .h_full()
            .w(px(width + gutter))
            .pr(px(gutter))
            .py(px(gutter))
            .child(crate::ui::chrome::frames::card(
                row.size_full(),
                &chrome,
                cx.theme(),
                self.card_glass(cx).as_ref(),
            ))
    }

    /// A panel with no room beside a full conversation column: a card
    /// over the chat's right part, sliding in from the window's edge.
    fn panel_over(&self, row: Stateful<Div>, width: f32, gutter: f32, cx: &App) -> AnyElement {
        let chrome = self.chrome();
        let shown = self.frame.panels.shown(self.frame.panels.now());
        let leaving = self
            .frame
            .panels
            .leaving(self.open_panels(), self.frame.panels.now());
        div()
            .id("side-panels-over")
            .debug_selector(|| "side-panels-over".into())
            .absolute()
            .top(px(gutter))
            .bottom(px(gutter))
            .right(px(gutter - (1. - shown) * (width + gutter)))
            .w(px(width))
            .child(crate::ui::chrome::frames::card(
                row.size_full(),
                &chrome,
                cx.theme(),
                self.card_glass(cx).as_ref(),
            ))
            .when(!leaving, |this| this.occlude())
            .into_any_element()
    }

    /// The side column while it slides: `visible` of its width, the panels
    /// at their full `width` inside it with their left edge leading in
    /// from the window's right edge. Sliding out after they closed, they
    /// take no clicks.
    fn sliding_panels(&self, row: Stateful<Div>, width: f32, visible: f32) -> AnyElement {
        let leaving = self
            .frame
            .panels
            .leaving(self.open_panels(), self.frame.panels.now());
        div()
            .id("side-panels-sliding")
            .test_support()
            .relative()
            .flex_none()
            .h_full()
            .w(px(visible))
            .overflow_hidden()
            .child(row.absolute().top_0().bottom_0().left_0().w(px(width)))
            .when(leaving, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .block_mouse_except_scroll(),
                )
            })
            .into_any_element()
    }

    /// Messages dragged over the chat list: the conversation dims under a
    /// "Forward to…" prompt (`MainWidget::showDragForwardInfo`, tdesktop's
    /// `HistoryHider`). Not in one column, where the list is never beside it.
    fn forward_drag_banner(
        &self,
        layout: &ShellLayout,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !layout.chat || !self.forward_banner_shown(cx) {
            return None;
        }
        let (left, right) = layout.chat_insets(self.folder_rail_width());
        let theme = cx.theme();
        Some(
            div()
                .id("forward-drag-banner")
                .test_support()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(left))
                .right(px(right))
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.background.opacity(0.7))
                .child(
                    div()
                        .px_4()
                        .py_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .text_sm()
                        .font_medium()
                        .child(tr(keys::FORWARD_CHOOSE)),
                )
                .into_any_element(),
        )
    }

    /// One column with the chat on screen: the header's way back to the
    /// topics of the open forum, or to the chat list.
    pub(in crate::ui) fn chat_back_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        if self.windows.scope.is_some() || !self.shell_layout().chat_back() {
            return None;
        }
        Some(
            Button::new("chat-back")
                .icon(gpui_kit::assets::IconName::ChevronLeft)
                .ghost()
                .tooltip(tr(keys::Q_CHAT_BACK))
                .accessibility_label(tr(keys::Q_CHAT_BACK))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.step_back(window, cx);
                })),
        )
    }
}

/// Summed preferred width of `panels`, if any.
fn side_panels_width(panels: PanelSet) -> Option<f32> {
    let widths = [
        panels.info.map(|_| INFO_PANEL_WIDTH),
        panels.downloads.then_some(DOWNLOADS_PANEL_WIDTH),
        panels.shared_media.then_some(SHARED_MEDIA_PANEL_WIDTH),
    ];
    widths.into_iter().flatten().reduce(|a, b| a + b)
}
