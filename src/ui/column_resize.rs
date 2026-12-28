//! The drag edges of the chat list and forum topic columns: drag to resize,
//! double-click to reset. The widths are kept with the window state.

use super::app::QuillApp;
use super::chat_list::pictures::{ListForm, PICTURES_BELOW, pictures_width};
use super::shell_layout::{ForumPane, max_forum_width};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::settings::{
    DEFAULT_FORUM_WIDTH, DEFAULT_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH, MIN_FORUM_WIDTH,
    MIN_SIDEBAR_WIDTH,
};

/// Which column's right edge: also the drag payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColumnEdge {
    ChatList,
    Topics,
}

impl Render for ColumnEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // The drag has no preview; the column itself follows the pointer.
        div()
    }
}

impl QuillApp {
    pub(super) fn column_resize_handle(
        &self,
        edge: ColumnEdge,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, hit) = match edge {
            ColumnEdge::ChatList => ("sidebar-resize-handle", "sidebar-resize-hit"),
            ColumnEdge::Topics => ("forum-resize-handle", "forum-resize-hit"),
        };
        div().id(id).relative().w_0().h_full().flex_none().child(
            div()
                .id(hit)
                .debug_selector(move || hit.into())
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(-3.))
                .w(px(6.))
                .cursor_col_resize()
                .map(|this| {
                    crate::ui::chrome::frames::resize_handle(this, &self.chrome(), cx.theme())
                })
                .on_drag(edge, |edge, _, _, cx| cx.new(|_| *edge))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        match edge {
                            ColumnEdge::ChatList => this.reset_sidebar_width(window, cx),
                            ColumnEdge::Topics => {
                                this.set_forum_width(px(DEFAULT_FORUM_WIDTH), window, cx)
                            }
                        }
                    }
                })),
        )
    }

    /// The pointer drags `edge`, `x` from the left of the column row.
    pub(super) fn drag_column_edge(
        &mut self,
        edge: ColumnEdge,
        x: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rail = self.folder_rail_width();
        match edge {
            ColumnEdge::ChatList => {
                let before = rail + self.shell_layout().gutter();
                self.drag_sidebar_edge(x - px(before), window, cx);
            }
            ColumnEdge::Topics => {
                let layout = self.shell_layout();
                let before = layout.list_column(rail) + layout.gutter();
                self.set_forum_width(x - px(before), window, cx);
            }
        }
    }

    /// The chat list's edge dragged to `width`: below half the smallest
    /// width the list is the pictures' column, above it the list again.
    fn drag_sidebar_edge(&mut self, width: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        // Search and the like hold the column at a full width meanwhile
        // (`list_can_be_pictures`): the choice is taken all the same, and
        // shows when they are done (tdesktop `chatsForceDisplayWide`).
        // Never under the column's own width, which a style file can widen.
        if width < px(PICTURES_BELOW.max(pictures_width(&self.shape()))) {
            self.set_list_form(ListForm::Pictures, window, cx);
            return;
        }
        self.set_list_form(ListForm::Full, window, cx);
        self.set_sidebar_width(width, window, cx);
    }

    /// A double click on the edge: the list at its default width.
    fn reset_sidebar_width(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_list_form(ListForm::Full, window, cx);
        self.set_sidebar_width(px(DEFAULT_SIDEBAR_WIDTH), window, cx);
    }

    pub(super) fn set_sidebar_width(
        &mut self,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The conversation keeps its minimum beside the list.
        let max = self.max_list_width().min(px(MAX_SIDEBAR_WIDTH));
        let width = width.min(max).max(px(MIN_SIDEBAR_WIDTH));
        if width != self.frame.sidebar_width {
            self.frame.sidebar_width = width;
            self.schedule_window_state_save(window, cx);
            cx.notify();
        }
    }

    fn set_forum_width(&mut self, width: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let layout = self.shell_layout();
        let ForumPane::Column { .. } = layout.forum else {
            return;
        };
        // The conversation keeps its minimum beside the list as it stands.
        let max = max_forum_width(
            f32::from(self.frame.main_width),
            layout.list_column(self.folder_rail_width()),
            layout.gutter(),
        );
        let width = width.min(px(max)).max(px(MIN_FORUM_WIDTH));
        if width != self.frame.forum_width {
            // A list shown narrower than it was dragged to keeps that
            // width, or it would take the room the topics give up.
            let strip = self.shell_input().strip.is_some();
            if let Some(list) = layout.list.filter(|_| layout.docked > 0. && !strip) {
                self.frame.sidebar_width = px(list);
            }
            self.frame.forum_width = width;
            self.schedule_window_state_save(window, cx);
            cx.notify();
        }
    }

    /// The topic column's width in a chat window: the main window's chosen
    /// one, within this window. It has no chat list and no drag edge.
    pub(super) fn chat_window_forum_width(&self, window: &Window) -> f32 {
        let room = f32::from(window.viewport_size().width);
        f32::from(self.frame.forum_width).min(room.max(MIN_FORUM_WIDTH))
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "column_resize_tests.rs"]
pub(in crate::ui) mod tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "column_resize_search_tests.rs"]
mod search_tests;
