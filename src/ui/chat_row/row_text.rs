//! The text column of a list row: how each line is set and where it stands
//! (`quill::style::RowSizes`). Chat, archive, community, topic, contact and
//! saved rows share it; search results share the text and the centred column.
#![deny(clippy::indexing_slicing)]

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::style::{RowLines, RowSizes, RowText, Shape};

/// Set text as a part of a row has it.
pub(in crate::ui) trait RowTextStyle: Styled {
    fn row_text(self, text: RowText) -> Self {
        self.text_size(px(text.size))
            .font_weight(FontWeight(text.weight))
    }
}

impl<E: Styled> RowTextStyle for E {}

/// Lines of text over each other, as high as they are.
pub(in crate::ui) fn text_column(row: &RowSizes) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(row.text_gap))
        .when_some(row.line, |lines, line| lines.line_height(px(line)))
        .min_w_0()
        .flex_1()
}

/// The photo and the text of a row beside each other, `height` high where
/// the lines have fixed places.
pub(in crate::ui) fn row_body(m: &Shape, row: &RowSizes, height: Pixels) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(row.gap))
        .map(|body| match m.chat_row_lines {
            RowLines::Centred => body,
            RowLines::Fixed => body.w_full().flex_none().h(height),
        })
}

/// The text column of a [`row_body`]: the name's line and those under it, in
/// the middle or each at its own place.
pub(in crate::ui) fn row_lines(
    m: &Shape,
    row: &RowSizes,
    lines: impl IntoIterator<Item = Div>,
) -> Div {
    match m.chat_row_lines {
        RowLines::Centred => text_column(row).children(lines),
        RowLines::Fixed => div()
            .relative()
            .h_full()
            .min_w_0()
            .flex_1()
            .when_some(row.line, |text, line| text.line_height(px(line)))
            .children(lines.into_iter().enumerate().map(|(index, line)| {
                let height = match index {
                    0 => row.name_line(),
                    _ => row.preview_line(),
                };
                // What is taller than the line (a counter, a label) stays
                // centred on it.
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(m.line_top(row, index)))
                    .h(px(height))
                    .flex()
                    .items_center()
                    .child(line.w_full())
            })),
    }
}
