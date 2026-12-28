//! Room for the letters of a line of text that is cut to its box: a font with
//! deep letters (Open Sans among them) needs more than a tight line has. The
//! box grows above and below and takes the same back from around it, so the
//! text and everything beside it stay where they are.
#![deny(clippy::indexing_slicing)]

use gpui_kit::*;

/// How high a line is that has room for the letters of any common font, for
/// each pixel of the text. Open Sans asks for 1.362.
const DEEP_LINE: f32 = 1.4;

/// What a box of `size` text on a line `line` high grows by at each end, in
/// whole pixels, so that nothing moves by a part of one.
fn room(size: f32, line: f32) -> f32 {
    ((size * DEEP_LINE - line) / 2.).max(0.).ceil()
}

pub(in crate::ui) trait LineRoom: Styled {
    /// For a box that cuts `size` text on a written line height; a line with
    /// the font's natural height (`None`) has room enough.
    fn line_room(self, size: f32, line: Option<f32>) -> Self {
        let Some(room) = line.map(|line| room(size, line)).filter(|room| *room > 0.) else {
            return self;
        };
        self.py(px(room)).my(px(-room))
    }
}

impl<E: Styled> LineRoom for E {}

#[cfg(test)]
mod tests {
    use super::room;

    #[test]
    fn a_tight_line_gets_the_room_open_sans_needs() {
        // Ascent and descent of the shipped files, in parts of the text size.
        const OPEN_SANS: f32 = (2189. + 600.) / 2048.;
        for (size, line) in [(14., 16.), (14., 18.), (10., 12.), (12., 16.), (18., 20.6)] {
            let high = line + 2. * room(size, line);
            assert!(high >= size * OPEN_SANS, "{size} on {line}: {high}");
        }
        assert_eq!(room(14., 22.7), 0., "a natural line stays as it is");
        assert_eq!(room(12., 18.), 0.);
    }
}
