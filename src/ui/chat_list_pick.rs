//! What the keys and the pointer selected in one list (the chat list, or
//! its search results), as one value.
//!
//! tdesktop paints the keyboard's row with the hover fill and takes it back
//! on the next mouse move (`mouseMoveEvent` → `selectByMouse`). The pointer's
//! row is remembered under the keys' row, so a mouse move hands the
//! selection back to the row the pointer rests on even though no new hover
//! event fires for it.

/// Pointer travel (in logical pixels) required before a mouse move clears
/// keyboard selection, ignoring small trackpad tremors.
pub(super) const MOUSE_JITTER_PX: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Pick<R> {
    #[default]
    None,
    /// The pointer rests on `R`.
    Pointer(R),
    /// The keys selected `row`; `pointer` is the row under the pointer, if any.
    Keys {
        row: R,
        pointer: Option<R>,
        /// Cursor position when keyboard selection was set (or first seen
        /// afterward); moves within `MOUSE_JITTER_PX` of this point are ignored.
        anchor: Option<(f32, f32)>,
    },
}

impl<R: Copy + PartialEq> Pick<R> {
    /// The row the keys selected, painted until the mouse moves.
    pub(super) fn keys(self) -> Option<R> {
        match self {
            Self::Keys { row, .. } => Some(row),
            _ => None,
        }
    }

    /// The row under the pointer.
    pub(super) fn pointer(self) -> Option<R> {
        match self {
            Self::None => None,
            Self::Pointer(row) => Some(row),
            Self::Keys { pointer, .. } => pointer,
        }
    }

    /// The row Enter opens and the arrows move from: the keys', else the
    /// pointer's.
    pub(super) fn current(self) -> Option<R> {
        self.keys().or(self.pointer())
    }

    /// The keys select `row`, anchoring the mouse-jitter guard at `anchor`.
    pub(super) fn select_by_keys(&mut self, row: R, anchor: Option<(f32, f32)>) {
        *self = Self::Keys {
            row,
            pointer: self.pointer(),
            anchor,
        };
    }

    /// Replace the keyboard-selected row (e.g. clamping after a row disappears)
    /// while preserving any existing pointer and jitter anchor.
    pub(super) fn replace_keys_row(&mut self, row: R) {
        let (pointer, anchor) = match *self {
            Self::Keys {
                pointer, anchor, ..
            } => (pointer, anchor),
            _ => (self.pointer(), None),
        };
        *self = Self::Keys {
            row,
            pointer,
            anchor,
        };
    }

    /// The keys' selection is dropped; the pointer's stays.
    pub(super) fn drop_keys(&mut self) {
        *self = match self.pointer() {
            Some(row) => Self::Pointer(row),
            None => Self::None,
        };
    }

    /// The pointer entered or left `row`.
    pub(super) fn hover(&mut self, row: R, hovered: bool) {
        let pointer = if hovered {
            Some(row)
        } else if self.pointer() == Some(row) {
            None
        } else {
            return;
        };
        *self = match (*self, pointer) {
            (
                Self::Keys {
                    row: keys, anchor, ..
                },
                pointer,
            ) => Self::Keys {
                row: keys,
                pointer,
                anchor,
            },
            (_, Some(row)) => Self::Pointer(row),
            (_, None) => Self::None,
        };
    }

    /// The pointer moved to `pos` over the list: once it travels further than
    /// [`MOUSE_JITTER_PX`] from the anchor, it takes the selection back.
    /// Returns whether the keys' selection was dropped.
    pub(super) fn mouse_moved_at(&mut self, pos: (f32, f32)) -> bool {
        match self {
            Self::Keys { anchor, .. } => match *anchor {
                None => {
                    *anchor = Some(pos);
                    false
                }
                Some((ax, ay)) => {
                    let dx = pos.0 - ax;
                    let dy = pos.1 - ay;
                    if dx * dx + dy * dy > MOUSE_JITTER_PX * MOUSE_JITTER_PX {
                        self.drop_keys();
                        true
                    } else {
                        false
                    }
                }
            },
            Self::None | Self::Pointer(_) => false,
        }
    }

    /// Nothing is selected (a row was opened, or the list was replaced).
    pub(super) fn clear(&mut self) {
        *self = Self::None;
    }
}

#[cfg(test)]
mod tests {
    use super::{MOUSE_JITTER_PX, Pick};

    #[test]
    fn the_keys_cover_the_pointer_and_a_mouse_move_gives_it_back() {
        let mut pick = Pick::default();
        pick.hover(3, true);
        assert_eq!(pick.current(), Some(3));
        pick.select_by_keys(5, Some((10., 10.)));
        assert_eq!(pick.current(), Some(5), "Enter opens the keys' row");
        assert_eq!(pick.pointer(), Some(3));
        assert!(pick.mouse_moved_at((40., 10.)));
        assert_eq!(pick.current(), Some(3), "the pointer's row, no new hover");
        assert!(
            !pick.mouse_moved_at((50., 10.)),
            "nothing left to take back"
        );
    }

    #[test]
    fn mouse_jitter_within_threshold_preserves_keyboard_selection() {
        let mut pick = Pick::default();
        pick.hover(3, true);
        pick.select_by_keys(5, Some((100., 100.)));
        assert!(!pick.mouse_moved_at((100. + MOUSE_JITTER_PX, 100.)));
        assert_eq!(pick.keys(), Some(5));
        assert!(!pick.mouse_moved_at((102.5, 102.5)));
        assert_eq!(pick.keys(), Some(5));
        // Non-finite pointer deltas fail closed and preserve keyboard selection.
        assert!(!pick.mouse_moved_at((f32::NAN, 100.)));
        assert_eq!(pick.keys(), Some(5));
        // Diagonal move exceeding 4px drops keyboard highlight and restores pointer.
        assert!(pick.mouse_moved_at((103.0, 103.0)));
        assert_eq!(pick.keys(), None);
        assert_eq!(pick.current(), Some(3));
    }

    #[test]
    fn unanchored_keys_latch_first_pointer_position_then_guard_jitter() {
        let mut pick = Pick::default();
        pick.select_by_keys(5, None);
        assert!(!pick.mouse_moved_at((50., 50.)));
        assert_eq!(pick.keys(), Some(5));
        assert!(!pick.mouse_moved_at((53., 52.)));
        assert_eq!(pick.keys(), Some(5));
        assert!(pick.mouse_moved_at((55., 50.)));
        assert_eq!(pick.keys(), None);
    }

    #[test]
    fn leaving_a_row_forgets_only_that_row() {
        let mut pick = Pick::default();
        pick.hover(1, true);
        pick.hover(2, true);
        pick.hover(1, false);
        assert_eq!(pick.pointer(), Some(2), "a late leave of the old row");
        pick.hover(2, false);
        assert_eq!(pick, Pick::None);
        pick.select_by_keys(4, Some((0., 0.)));
        pick.hover(9, true);
        pick.hover(9, false);
        assert_eq!(pick.keys(), Some(4));
        assert_eq!(pick.pointer(), None);
    }

    #[test]
    fn dropping_the_keys_keeps_the_pointer() {
        let mut pick = Pick::default();
        pick.select_by_keys(4, Some((0., 0.)));
        pick.drop_keys();
        assert_eq!(pick, Pick::None);
        pick.hover(7, true);
        pick.select_by_keys(8, Some((0., 0.)));
        pick.drop_keys();
        assert_eq!(pick, Pick::Pointer(7));
        pick.clear();
        assert_eq!(pick, Pick::None);
    }
}
