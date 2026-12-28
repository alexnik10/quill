//! Rows that stand for chats that are not there: while the list loads, and
//! in the tour of the app.
#![deny(clippy::indexing_slicing)]

use super::*;
use gpui_kit::component::skeleton::Skeleton;

/// kit Phase 9: a loading placeholder row for the chat list — a kit
/// `Skeleton` avatar circle plus two skeleton text lines, in the shape and
/// sizes of the two-line chat row it stands for.
pub(in crate::ui) fn chat_list_skeleton_row(
    index: usize,
    m: &quill::style::Shape,
) -> impl IntoElement {
    div()
        .id(("chat-list-skeleton", index))
        .flex()
        .items_center()
        .gap(px(m.chat_row_gap))
        .px(px(m.chat_row_side_padding))
        .h(px(m.chat_row_height))
        .child(Skeleton::new().size(px(m.chat_row_photo)).rounded_full())
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .flex_1()
                .child(Skeleton::new().w(px(110.)).h(px(12.)).rounded_sm())
                .child(
                    Skeleton::new()
                        .w(px(190.))
                        .h(px(10.))
                        .rounded_sm()
                        .secondary(),
                ),
        )
}

/// [`chat_list_skeleton_row`] in the narrow list: the picture alone.
pub(in crate::ui) fn picture_skeleton_row(index: usize, m: &quill::style::Shape) -> AnyElement {
    div()
        .id(("chat-list-skeleton", index))
        .flex()
        .items_center()
        .justify_center()
        .h(px(m.chat_row_height))
        .child(Skeleton::new().size(px(m.chat_row_photo)).rounded_full())
        .into_any_element()
}

pub(in crate::ui) fn static_chat_row(
    title: &'static str,
    preview: &'static str,
    selected: bool,
    cx: &mut Context<QuillApp>,
) -> impl IntoElement {
    div()
        .id(title)
        .w_full()
        .px_2()
        .py_2()
        .rounded_md()
        .role(Role::Button)
        .aria_label(title)
        .aria_selected(selected)
        .bg(if selected {
            cx.theme().primary.opacity(0.25)
        } else {
            cx.theme().sidebar
        })
        .child(div().text_sm().font_medium().child(title))
        .child(
            div()
                .text_xs()
                .text_color(if selected {
                    selected_secondary_fg(cx.theme().foreground)
                } else {
                    cx.theme().muted_foreground
                })
                .child(preview),
        )
}
