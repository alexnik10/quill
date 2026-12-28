//! The narrow chat list: a column of the chats' pictures. Dragging the
//! list's edge below half its smallest width gets it, dragging out leaves
//! it (Telegram Desktop's collapsed dialogs column).
//!
//! [`ListColumn`] holds the choice (kept with the window state) and the
//! short glide between the two widths. What is on screen follows the
//! choice only while the list shows plain chat rows: search, Contacts,
//! Calls, Newsfeed, multi-select and a community's chats need the full
//! width, and have it while they are up.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::app::{PaneMode, QuillApp};
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::motion::{MotionCurve, REVEAL_DURATION, ScalarMotion};
use crate::ui::shell_layout::{ListDock, ListStrip};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use quill::settings::{MIN_SIDEBAR_WIDTH, WindowState};
use quill::style::Shape;

/// How the chat list is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui) enum ListForm {
    #[default]
    Full,
    /// Only the chats' pictures, with their marks.
    Pictures,
}

/// The chat list's chosen form and the glide between the two widths:
/// 0 is the pictures' width, 1 the dragged one.
#[derive(Debug)]
pub(in crate::ui) struct ListColumn {
    form: ListForm,
    open: ScalarMotion,
    /// `open` as sampled for the frame on screen.
    shown: f32,
}

impl ListColumn {
    pub(in crate::ui) fn new(form: ListForm) -> Self {
        Self {
            form,
            open: ScalarMotion::settled(open_at(form)),
            shown: open_at(form),
        }
    }

    /// The form the window was left in.
    pub(in crate::ui) fn restored(stored: Option<WindowState>) -> Self {
        Self::new(match stored {
            Some(state) if state.sidebar_narrow => ListForm::Pictures,
            _ => ListForm::Full,
        })
    }

    pub(in crate::ui) fn form(&self) -> ListForm {
        self.form
    }
}

fn open_at(form: ListForm) -> f32 {
    match form {
        ListForm::Full => 1.,
        ListForm::Pictures => 0.,
    }
}

/// Dragged narrower than this, the list is the pictures' column.
pub(in crate::ui) const PICTURES_BELOW: f32 = MIN_SIDEBAR_WIDTH / 2.;

/// The pictures' column, from the style's numbers: a row's picture and the
/// space at its sides, and never less than a header button.
pub(in crate::ui) fn pictures_width(m: &Shape) -> f32 {
    let row = m.chat_row_photo + 2. * (m.chat_row_side_padding + m.chat_list_side_padding);
    let button = m.controls.icon_button() + 2. * m.sidebar_side_padding;
    // The card's or the column's edge line.
    row.max(button) + 2.
}

impl QuillApp {
    /// Whether the list shows plain chat rows, which have a narrow form.
    pub(in crate::ui) fn list_can_be_pictures(&self) -> bool {
        self.pane_mode() == PaneMode::Ready
            && self.windows.scope.is_none()
            && self.chat_list.tab == SidebarTab::Chats
            && !self.newsfeed.is_open()
            && !self.search_is_open()
            && self.chat_list.selected.is_empty()
            && !matches!(self.chat_list.view.filter(), ChatListFilter::Community(_))
    }

    fn pictures_wanted(&self) -> bool {
        self.frame.list_column.form == ListForm::Pictures && self.list_can_be_pictures()
    }

    /// The list is on screen as pictures: chosen, possible, and in a column
    /// beside the chat (one column and the drawer keep the full list).
    pub(in crate::ui) fn list_is_pictures(&self) -> bool {
        if !self.pictures_wanted() {
            return false;
        }
        let layout = self.shell_layout();
        !layout.one_column && layout.list_dock == ListDock::Beside
    }

    /// What the layout needs to size the column this frame.
    pub(in crate::ui) fn list_strip(&self) -> Option<ListStrip> {
        let open = self.frame.list_column.shown;
        (open < 1.).then(|| ListStrip {
            width: pictures_width(&self.shape()),
            open,
        })
    }

    /// Once per frame, before the layout: the width follows what the list
    /// is to show.
    pub(in crate::ui) fn settle_list_column(&mut self, cx: &mut Context<Self>) {
        let target = if self.pictures_wanted() { 0. } else { 1. };
        let animate = crate::ui::motion::ui_motion_enabled(cx);
        let now = cx.background_executor().now();
        let column = &mut self.frame.list_column;
        column.open.go(
            target,
            REVEAL_DURATION,
            MotionCurve::EaseOutCubic,
            animate,
            now,
        );
        let sample = column.open.sample(animate, now);
        column.shown = sample.value;
        if sample.active {
            self.request_animation_tick(60, cx);
        }
    }

    /// Chooses a form; the window state keeps it.
    pub(in crate::ui) fn set_list_form(
        &mut self,
        form: ListForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.frame.list_column.form == form {
            return;
        }
        self.frame.list_column.form = form;
        if form == ListForm::Pictures {
            // What needs the full width meanwhile gets the smallest one,
            // however fast the edge was dragged.
            self.frame.sidebar_width = px(MIN_SIDEBAR_WIDTH);
        }
        self.schedule_window_state_save(window, cx);
        cx.notify();
    }

    /// The header over the pictures: the main menu, search and, with the
    /// folders on top, a menu of them.
    pub(in crate::ui) fn pictures_header(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("chat-list-pictures-header")
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .w_full()
            .child(self.main_navigation_menu(cx))
            .child(
                Button::new("chat-list-pictures-search")
                    .icon(IconName::Search)
                    .ghost()
                    .with_size(self.control_size())
                    .tooltip(tr(keys::Q_CHAT_SEARCH))
                    .accessibility_label(tr(keys::Q_CHAT_SEARCH))
                    .debug_selector(|| "chat-list-pictures-search".into())
                    .on_click(cx.listener(|this, _, window, cx| this.open_search_ui(window, cx))),
            )
            .when(!self.folder_rail_active(), |this| {
                this.child(self.pictures_folder_menu(cx))
            })
            .into_any_element()
    }
}

/// A row that holds one picture in the middle of the column.
fn cell() -> Div {
    div()
        .flex()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
}

/// The marks of one picture. Each gets its own round spot in the row's
/// fill, so it reads on any photo.
#[derive(Default)]
pub(in crate::ui) struct PictureMarks {
    /// The unread counter, over the top right corner.
    pub(in crate::ui) counter: Option<AnyElement>,
    /// The mention and then the reaction, over the bottom left; the online
    /// dot and the call mark have the bottom right.
    pub(in crate::ui) low: Vec<AnyElement>,
    /// A pinned chat's pin, over the top left, in this colour.
    pub(in crate::ui) pin: Option<Hsla>,
}

/// How large the marks of a picture `photo` wide are, against their size on
/// the usual one: smaller on a smaller picture, as far as they stay
/// readable.
pub(in crate::ui) fn mark_scale(photo: f32) -> f32 {
    (photo / crate::ui::chat_row::CHAT_ROW_AVATAR).clamp(0.72, 1.)
}

/// How far the spots at the bottom left reach past the picture.
const LOW_OVERHANG: f32 = 6.;

/// Whether two spots `spot` wide fit under a picture `photo` wide beside
/// what has its bottom right corner, `taken` wide.
pub(in crate::ui) fn two_spots_fit(photo: f32, spot: f32, taken: f32) -> bool {
    2. * spot + 1. <= photo + LOW_OVERHANG * mark_scale(photo) - taken
}

/// A picture with its `marks`, `fill` being the row's.
pub(in crate::ui) fn picture_cell(
    face: impl IntoElement,
    marks: PictureMarks,
    fill: Hsla,
    photo: f32,
) -> Div {
    let k = mark_scale(photo);
    let chip = move || div().rounded_full().bg(fill).p(px(1.));
    cell().child(
        div()
            .relative()
            .flex_none()
            .child(face)
            .when_some(marks.counter, |this, counter| {
                this.child(
                    chip()
                        .absolute()
                        .top(px(-3. * k))
                        .right(px(-6. * k))
                        .child(counter),
                )
            })
            .when(!marks.low.is_empty(), |this| {
                this.child(
                    div()
                        .absolute()
                        .bottom(px(-3. * k))
                        .left(px(-LOW_OVERHANG * k))
                        .flex()
                        .gap(px(1.))
                        .children(
                            marks.low.into_iter().map(|mark| {
                                chip().flex().items_center().justify_center().child(mark)
                            }),
                        ),
                )
            })
            .when_some(marks.pin, |this, color| {
                this.child(
                    chip()
                        .absolute()
                        .top(px(-3. * k))
                        .left(px(-4. * k))
                        .debug_selector(|| "row-pin-mark".into())
                        .child(Icon::new(IconName::Pin).size(px(14. * k)).text_color(color)),
                )
            }),
    )
}

/// The tooltip that names a picture.
pub(in crate::ui) fn named<E: StatefulInteractiveElement>(row: E, name: SharedString) -> E {
    row.tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "pictures_tests.rs"]
mod tests;
