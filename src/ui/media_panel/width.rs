//! How wide the panel is, and how many cells its rows have: 404, or what the
//! chat leaves it. In a narrower chat it was cut at the window's edge.
#![deny(clippy::indexing_slicing)]

use super::{EMOJI_CELL, EMOJI_COLS, PANEL_WIDTH, STICKER_CELL, STICKER_COLS};
use crate::ui::app::QuillApp;
use crate::ui::shell_layout::chat_pane_width;

/// What the panel keeps from the chat's edges.
const BESIDE: f32 = 8.;
/// The least panel, for windows no one can make.
const LEAST: f32 = 240.;

/// The width of a panel in a chat `room` wide.
fn panel_width(room: f32) -> f32 {
    (room - 2. * BESIDE).clamp(LEAST, PANEL_WIDTH)
}

/// As many cells as a panel `width` wide has room for beside what the widest
/// panel has around its `most`.
fn cells(width: f32, cell: f32, most: usize) -> usize {
    let around = PANEL_WIDTH - most as f32 * cell;
    (((width - around) / cell) as usize).clamp(1, most)
}

impl QuillApp {
    pub(in crate::ui) fn media_panel_width(&self) -> f32 {
        // The story viewer, the title box and the send box hold the panel
        // anywhere in their window.
        let window = f32::from(self.slices.window.width.get());
        let room = if self.windows.scope.is_none() && self.media_panel_over_composer() {
            chat_pane_width(self.shell_input(), &self.shell_layout())
        } else {
            window
        };
        match room > 0. {
            true => panel_width(room),
            false => PANEL_WIDTH,
        }
    }

    pub(super) fn emoji_cells(&self) -> usize {
        cells(self.media_panel_width(), EMOJI_CELL, EMOJI_COLS)
    }

    pub(super) fn sticker_cells(&self) -> usize {
        cells(self.media_panel_width(), STICKER_CELL, STICKER_COLS)
    }
}

#[cfg(test)]
mod tests {
    use super::{EMOJI_CELL, EMOJI_COLS, PANEL_WIDTH, STICKER_CELL, STICKER_COLS};
    use super::{cells, panel_width};

    #[test]
    fn a_wide_chat_has_the_panel_it_always_had() {
        assert_eq!(panel_width(420.), PANEL_WIDTH);
        assert_eq!(panel_width(1200.), PANEL_WIDTH);
        assert_eq!(cells(PANEL_WIDTH, EMOJI_CELL, EMOJI_COLS), 9);
        assert_eq!(cells(PANEL_WIDTH, STICKER_CELL, STICKER_COLS), 5);
    }

    #[test]
    fn a_narrow_chat_has_fewer_cells_in_a_row() {
        let width = panel_width(380.);
        assert_eq!(width, 364.);
        assert_eq!(cells(width, EMOJI_CELL, EMOJI_COLS), 8);
        assert_eq!(cells(width, STICKER_CELL, STICKER_COLS), 4);
    }
}
