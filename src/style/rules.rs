//! The rules between a style's values. They correct in one direction: the
//! container grows, text and pictures are never cut or shrunk.

use super::bubble::{BEFORE_TAIL, IN_HIGH_ROW, MENU_ICON};
use super::resolve::Changes;
use super::rows::LEAST_LINE;
use super::rows::NATURAL_LINE;
use super::{BubbleTail, Corner, RowLines, Shape};
use crate::lang::{Key, keys};

/// The strip of folder tags with the space over it. The limits hold it; it can
/// only fall short by rounding.
const TAGS: f32 = 24.;

const TEXT_SIZES: &[&str] = &[
    "chat_row.name.text.size",
    "chat_row.preview.text.size",
    "chat_row.time.text.size",
];
/// How far a corner's curve cuts into the box, for each pixel of it.
const IN_CORNER: f32 = 0.293;
/// What the room for two lines of a row's text is made of.
const TEXT_PARTS: &[&str] = &[
    "chat_row.text.line_height",
    "chat_row.text.gap",
    "chat_row.name.text.size",
    "chat_row.name.emoji.size",
    "chat_row.preview.text.size",
    "chat_row.time.text.size",
    "chat_row.counter.height",
    "chat_row.mention.size",
    "chat_row.preview.top",
    "chat_row.name.top",
    "chat_row.lines",
];
/// The same with a third line.
const EXTRA_LINE_PARTS: &[&str] = &[
    "chat_row.height",
    "chat_row.text.line_height",
    "chat_row.text.gap",
    "chat_row.name.text.size",
    "chat_row.name.emoji.size",
    "chat_row.preview.text.size",
    "chat_row.time.text.size",
    "chat_row.counter.height",
    "chat_row.mention.size",
    "chat_row.lines",
];

impl Shape {
    pub(super) fn apply_rules(&mut self, changes: &mut Changes<'_>) {
        // Rows that go with the chat rows follow a smaller photo unless the
        // file says otherwise.
        if !changes.is_written("archive_row.photo") {
            self.archive_row_photo = self.archive_row_photo.min(self.chat_row_photo);
        }

        if !changes.is_written("sidebar.bottom_padding") {
            self.sidebar_bottom_padding = self.sidebar_vertical_padding;
        }

        // Text is never cut: a line is at least as high as 16 is for 14, and
        // the counter as its number.
        let least_line = self.chat_sizes().least_line();
        if let Some(line) = &mut self.chat_row_line_height {
            changes.grow(
                "chat_row.text.line_height",
                line,
                least_line,
                TEXT_SIZES,
                keys::Q_STYLE_WHY_LINE,
            );
        }
        changes.grow(
            "chat_row.counter.height",
            &mut self.chat_row_counter_height,
            self.chat_row_counter_size * LEAST_LINE,
            &["chat_row.counter.text.size"],
            keys::Q_STYLE_WHY_COUNTER,
        );

        let sizes = self.chat_sizes();
        if self.chat_row_lines == RowLines::Fixed {
            let under_name = self.least_second_top(&sizes);
            changes.grow(
                "chat_row.preview.top",
                &mut self.chat_row_preview_top,
                under_name,
                TEXT_PARTS,
                keys::Q_STYLE_WHY_SECOND_LINE,
            );
        }
        let text = self.text_room(&sizes);
        let photo = self.chat_row_photo.max(self.archive_row_photo);
        changes.grow(
            "chat_row.height",
            &mut self.chat_row_height,
            photo,
            &["chat_row.photo", "archive_row.photo"],
            keys::Q_STYLE_WHY_PICTURE,
        );
        changes.grow(
            "chat_row.height",
            &mut self.chat_row_height,
            text,
            TEXT_PARTS,
            keys::Q_STYLE_WHY_TWO_LINES,
        );
        let third = self.extra_line_room(&sizes);
        changes.grow(
            "chat_row.extra_line",
            &mut self.chat_row_extra_line,
            third,
            EXTRA_LINE_PARTS,
            keys::Q_STYLE_WHY_THIRD_LINE,
        );
        changes.grow(
            "chat_row.tags",
            &mut self.chat_row_tags,
            TAGS,
            &[],
            keys::Q_STYLE_WHY_TAGS,
        );
        changes.grow(
            "topic_row.height",
            &mut self.topic_row_height,
            self.topic_row_photo,
            &["topic_row.photo"],
            keys::Q_STYLE_WHY_PICTURE,
        );
        changes.grow(
            "topic_row.height",
            &mut self.topic_row_height,
            text,
            TEXT_PARTS,
            keys::Q_STYLE_WHY_TWO_LINES,
        );

        self.apply_message_rules(changes);
        self.apply_menu_rules(changes);

        changes.grow(
            "title_bar.height",
            &mut self.title_bar_height,
            self.controls.icon_button(),
            &["controls.size"],
            keys::Q_STYLE_WHY_TITLE_BAR,
        );
        self.apply_bar_rules(changes);
        self.apply_control_rules(changes);
    }

    fn apply_message_rules(&mut self, changes: &mut Changes<'_>) {
        // `auto` is a height too: it becomes a number where it is too low.
        let (mut line, least) = (self.message_line(), self.least_message_line());
        if line < least {
            changes.grow(
                "message.text.line_height",
                &mut line,
                least,
                &["message.text.size", "message.time.text.size"],
                keys::Q_STYLE_WHY_LINE_AND_TIME,
            );
            self.message_line_height = Some(line);
        }
        for (corner, from) in [
            (self.bubble_corner, "bubble.corner"),
            (self.bubble_small_corner, "bubble.small_corner"),
        ] {
            const WHY: Key = keys::Q_STYLE_WHY_CORNERS;
            // Text at `IN_CORNER` of a corner is inside its curve. A `round`
            // one grows with the padding above the text, so that padding is
            // solved for.
            let above = match corner {
                Corner::Auto => continue,
                Corner::Pixels(corner) => corner * IN_CORNER,
                Corner::Round => self.round_corner(0.) * IN_CORNER / (1. - IN_CORNER),
            };
            changes.grow(
                "bubble.vertical_padding",
                &mut self.bubble_vertical_padding,
                above,
                &[from],
                WHY,
            );
            let beside = match corner {
                Corner::Round => self.round_corner(self.bubble_vertical_padding) * IN_CORNER,
                _ => above,
            };
            changes.grow(
                "bubble.side_padding",
                &mut self.bubble_side_padding,
                beside,
                &[from],
                WHY,
            );
        }
        if self.bubble_tail == BubbleTail::LastInRun {
            changes.grow(
                "message.side_margin",
                &mut self.message_side_margin,
                self.bubble_tail_width + BEFORE_TAIL,
                &["bubble.tail.width", "bubble.tail"],
                keys::Q_STYLE_WHY_TAIL,
            );
        }
        changes.grow(
            "reply.padding",
            &mut self.reply_padding.left,
            self.reply_line_width + 2.,
            &["reply.line.width"],
            keys::Q_STYLE_WHY_BESIDE_LINE,
        );
    }

    fn apply_menu_rules(&mut self, changes: &mut Changes<'_>) {
        if let Some(height) = &mut self.menu_row_height {
            changes.grow(
                "menu.row.height",
                height,
                self.menu_row_text_size * NATURAL_LINE + 2. * IN_HIGH_ROW,
                &["menu.row.text.size"],
                keys::Q_STYLE_WHY_MENU_TEXT,
            );
        }
        changes.grow(
            "menu.row.icon.left",
            &mut self.menu_row_icon_left,
            self.menu_side_padding,
            &["menu.side_padding"],
            keys::Q_STYLE_WHY_MENU_ICON,
        );
        let text = self.menu_row_icon_left + MENU_ICON + 4.;
        changes.grow(
            "menu.row.text.left",
            &mut self.menu_row_text_left,
            text,
            &["menu.row.icon.left", "menu.side_padding"],
            keys::Q_STYLE_WHY_BESIDE_ICON,
        );
    }
}
