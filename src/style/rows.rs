//! The sizes of a list row's parts, worked out from the values: what every
//! kind of row in the chat list draws, and the room its text needs.

use super::value::{SAME, whole_pixels_up};
use super::{RowLines, Shape};

/// A line's natural height for each pixel of its text (the golden ratio).
pub(super) const NATURAL_LINE: f32 = 1.618;
/// The least height of a line for each pixel of its text.
pub(super) const LEAST_LINE: f32 = 8. / 7.;
/// The ring that parts a mark from the picture it is on.
const RING: f32 = 2.;

/// How a line of a row's text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowText {
    pub size: f32,
    pub weight: f32,
}

const fn text(size: f32, weight: f32) -> RowText {
    RowText { size, weight }
}

/// What one kind of list row is drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowSizes {
    pub height: f32,
    pub photo: f32,
    pub side_padding: f32,
    pub gap: f32,
    /// Between the lines of text.
    pub text_gap: f32,
    /// Height of each line of text; `None` is the font's own.
    pub line: Option<f32>,
    pub name: RowText,
    pub preview: RowText,
    pub time: RowText,
    /// The online dot with its ring.
    pub online: f32,
    /// The emoji behind a name; 0 where the row has none of its own size.
    pub emoji: f32,
}

/// Contacts as the built-in styles draw them, larger than chats.
const CONTACT: RowSizes = RowSizes {
    height: 56.,
    photo: 42.,
    side_padding: 8.,
    gap: 12.,
    text_gap: 2.,
    line: None,
    name: text(16., 500.),
    preview: text(14., 400.),
    time: text(12., 400.),
    online: 12.,
    emoji: 0.,
};

/// The chats inside Saved Messages as the built-in styles draw them.
const SAVED: RowSizes = RowSizes {
    height: 64.,
    photo: 46.,
    side_padding: 8.,
    gap: 12.,
    text_gap: 2.,
    line: None,
    name: text(14., 600.),
    preview: text(14., 400.),
    time: text(12., 400.),
    online: 13.,
    emoji: 0.,
};

impl RowSizes {
    /// The least height of a written line that cuts none of the row's text.
    pub(super) fn least_line(&self) -> f32 {
        let largest = self.name.size.max(self.preview.size).max(self.time.size);
        largest * LEAST_LINE
    }

    fn line_height(&self, text: RowText) -> f32 {
        self.line
            .unwrap_or_else(|| (text.size * NATURAL_LINE * 10.).ceil() / 10.)
    }

    /// Height of the name's line, which has its emoji and the time beside it.
    pub fn name_line(&self) -> f32 {
        self.line_height(self.name)
            .max(self.line_height(self.time))
            .max(self.emoji)
    }

    /// Height of each line under the name.
    pub fn preview_line(&self) -> f32 {
        self.line_height(self.preview)
    }
}

impl Shape {
    /// A chat's row.
    pub fn chat_sizes(&self) -> RowSizes {
        RowSizes {
            height: self.chat_row_height,
            photo: self.chat_row_photo,
            side_padding: self.chat_row_side_padding,
            gap: self.chat_row_gap,
            text_gap: self.chat_row_text_gap,
            line: self.chat_row_line_height,
            name: text(self.chat_row_name_size, self.chat_row_name_weight),
            preview: text(self.chat_row_preview_size, self.chat_row_preview_weight),
            time: text(self.chat_row_time_size, self.chat_row_time_weight),
            online: self.chat_row_online_size + 2. * RING,
            emoji: self.chat_row_name_emoji,
        }
    }

    /// A row of Contacts, without the space around it.
    pub fn contact_sizes(&self) -> RowSizes {
        self.follow_chats(CONTACT)
    }

    /// A chat's row inside Saved Messages.
    pub fn saved_sizes(&self) -> RowSizes {
        self.follow_chats(SAVED)
    }

    /// The text of a search result; its names are lighter than chats'.
    pub fn result_sizes(&self) -> RowSizes {
        let own = RowSizes {
            name: text(self.chat_row_name_size, 500.),
            ..self.chat_sizes()
        };
        self.follow_chats(own)
    }

    /// `own` sizes, with those of the chats' rows wherever the style changes
    /// them from its base's: the built-in styles keep rows of other sizes, a
    /// style file has one set of values for all of them.
    fn follow_chats(&self, own: RowSizes) -> RowSizes {
        let (chat, base) = (self.chat_sizes(), self.base().chat_sizes());
        let pick = |own: f32, part: fn(&RowSizes) -> f32| {
            let set = part(&chat);
            if set == part(&base) { own } else { set }
        };
        let mut sizes = RowSizes {
            height: pick(own.height, |row| row.height),
            photo: pick(own.photo, |row| row.photo),
            side_padding: pick(own.side_padding, |row| row.side_padding),
            gap: pick(own.gap, |row| row.gap),
            text_gap: pick(own.text_gap, |row| row.text_gap),
            line: if chat.line == base.line {
                own.line
            } else {
                chat.line
            },
            name: RowText {
                size: pick(own.name.size, |row| row.name.size),
                weight: pick(own.name.weight, |row| row.name.weight),
            },
            preview: RowText {
                size: pick(own.preview.size, |row| row.preview.size),
                weight: pick(own.preview.weight, |row| row.preview.weight),
            },
            time: RowText {
                size: pick(own.time.size, |row| row.time.size),
                weight: pick(own.time.weight, |row| row.time.weight),
            },
            online: pick(own.online, |row| row.online),
            emoji: own.emoji,
        };
        // The rules hold a chat's row; one that mixes both sets grows here:
        // first the line, with a text larger than the chats', then the row.
        let whole = |room: f32| whole_pixels_up(room, self.scale.unwrap_or(1.));
        let least = sizes.least_line();
        sizes.line = sizes.line.map(|line| {
            if line + SAME < least {
                whole(least)
            } else {
                line
            }
        });
        let room = self.text_room(&sizes).max(sizes.photo);
        if room > sizes.height {
            sizes.height = whole(room);
        }
        sizes
    }

    /// Height of a line with the counter and the @ beside it.
    fn counted_line(&self, row: &RowSizes) -> f32 {
        row.preview_line()
            .max(self.chat_row_counter_height)
            .max(self.chat_row_mention_size)
    }

    /// How far the counter reaches over and under its line.
    fn counter_over_line(&self, row: &RowSizes) -> f32 {
        (self.counted_line(row) - row.preview_line()) / 2.
    }

    /// The highest place for a fixed second line: right under the name.
    pub(super) fn least_second_top(&self, row: &RowSizes) -> f32 {
        self.chat_row_name_top + row.name_line() + self.counter_over_line(row)
    }

    /// Where the lines of a row with fixed places begin.
    pub fn line_top(&self, row: &RowSizes, line: usize) -> f32 {
        match line {
            0 => self.chat_row_name_top,
            line => {
                let second = self.chat_row_preview_top.max(self.least_second_top(row));
                second + (line - 1) as f32 * self.chat_row_extra_line
            }
        }
    }

    /// The least height of a row with two lines of text.
    pub(super) fn text_room(&self, row: &RowSizes) -> f32 {
        match self.chat_row_lines {
            RowLines::Centred => row.name_line() + row.text_gap + self.counted_line(row),
            RowLines::Fixed => {
                self.line_top(row, 1) + row.preview_line() + self.counter_over_line(row)
            }
        }
    }

    /// What a third line needs beyond the row's height.
    pub(super) fn extra_line_room(&self, row: &RowSizes) -> f32 {
        let line = row.preview_line();
        match self.chat_row_lines {
            // Three lines and two gaps in the row with a third line.
            RowLines::Centred => self.text_room(row) + row.text_gap + line - self.chat_row_height,
            RowLines::Fixed => line + self.counter_over_line(row),
        }
    }

    /// Left and right in the slim bar of the archive, which is a little
    /// further in than the rows until the style moves those.
    pub fn archive_bar_side_padding(&self) -> f32 {
        let row = self.chat_row_side_padding;
        if row == self.base().chat_row_side_padding {
            12.
        } else {
            row
        }
    }

    /// The number in a counter.
    pub fn counter_text(&self) -> RowText {
        text(self.chat_row_counter_size, self.chat_row_counter_weight)
    }

    /// The dot of a chat marked as unread.
    pub fn unread_dot(&self) -> f32 {
        (self.chat_row_counter_height * 0.6).round()
    }

    /// The voice chat mark with its ring.
    pub fn call_mark(&self) -> f32 {
        self.chat_row_call_size + 2. * RING
    }
}
