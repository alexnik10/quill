//! The place of a text in its message, and the line breaks a copy of it takes.

use gpui_kit::base::TextSelectionHandle;
use gpui_kit::{App, Bounds, Pixels, SharedString};
use std::ops::Range;

/// The low bits of a text's document order, under its message id: the piece
/// of the message it is, and whether it is the caption.
pub(super) const ORDER_BITS: u32 = 12;

/// The document order of the `piece`th text of the message `message`.
pub(in crate::ui) fn message_order(message: u64, piece: u64, is_caption: bool) -> u64 {
    let piece = piece.min((1 << (ORDER_BITS - 1)) - 1);
    message
        .saturating_mul(1 << ORDER_BITS)
        .saturating_add(piece * 2 + u64::from(is_caption))
}

/// Where the texts that are not the message's own stand in its order, so no
/// two share a place (a shared place lets an unselected text drop a selected
/// one's part of the copy). The message's own texts count up from 0.
pub(in crate::ui) const CARD_PIECE: u64 = 1_500;
/// The pieces a link preview card takes; a card above the text takes the
/// first of the message's.
pub(in crate::ui) const CARD_PIECES: u64 = 4;
pub(in crate::ui) const FACT_CHECK_PIECE: u64 = 1_800;

/// Whether the text at `order` belongs to a fact check.
pub(in crate::ui) fn is_fact_check(order: u64) -> bool {
    order % (1 << ORDER_BITS) >= FACT_CHECK_PIECE * 2
}

/// A text drawn cut to fit: its first `kept` bytes of `source`, and an
/// ellipsis when `elided`.
#[derive(Clone)]
pub(in crate::ui) struct Clipped {
    pub(in crate::ui) source: SharedString,
    pub(in crate::ui) kept: usize,
    pub(in crate::ui) elided: bool,
}

impl Clipped {
    /// Makes a copy of `ranges` of this text, drawn in `bounds`, read the
    /// source. The selection goes past the text when select all made it or
    /// its lower end is under the text's rows.
    pub(super) fn install(
        self,
        handle: &TextSelectionHandle,
        ranges: Vec<Option<Range<usize>>>,
        bounds: Bounds<Pixels>,
        cx: &mut App,
    ) {
        let past = handle.snapshot(cx).is_some_and(|selection| {
            selection.is_select_all()
                || selection.window_points().is_some_and(|points| {
                    points.anchor().y.max(points.cursor().y) >= bounds.bottom()
                })
        });
        handle.copy_with(move |_| self.copied(&ranges, past), cx);
    }

    /// The copy of `ranges` of the drawn text. A selection that goes `past`
    /// the text runs to the source's end, one that only reaches the
    /// ellipsis copies what is shown (Telegram Desktop,
    /// `WebPage::textState`: the hidden length is added below the text).
    pub(super) fn copied(&self, ranges: &[Option<Range<usize>>], past: bool) -> String {
        ranges
            .iter()
            .flatten()
            .filter(|range| !range.is_empty())
            .filter_map(|range| {
                let end = if self.elided && past && range.end > self.kept {
                    self.source.len()
                } else {
                    range.end.min(self.kept)
                };
                self.source.get(range.start.min(self.kept)..end)
            })
            .collect()
    }
}

/// The line breaks a copy of one piece of a message takes. The parts of a
/// selection are joined with a break, so a piece gives up its own where a
/// quote or code block follows or precedes it.
#[derive(Clone, Copy, Default, PartialEq)]
pub(in crate::ui) struct CopyBreaks {
    pub(in crate::ui) strip_leading: bool,
    pub(in crate::ui) strip_trailing: bool,
    /// Blank lines after this piece that no other piece will copy.
    pub(in crate::ui) after: usize,
}

impl CopyBreaks {
    /// The copy of `ranges` of `text`: as the message has it (`map`), with
    /// the piece's own line breaks.
    pub(super) fn copied(
        self,
        map: Option<&quill::display_text::SourceMap>,
        text: &str,
        ranges: &[Option<Range<usize>>],
    ) -> String {
        let mut copied: String = ranges
            .iter()
            .flatten()
            .filter_map(|range| match map {
                Some(map) => map.source_of(text, range.clone()),
                None => text.get(range.clone()).map(str::to_string),
            })
            .collect();
        let held = || ranges.iter().flatten().filter(|range| !range.is_empty());
        self.apply(
            &mut copied,
            held().any(|range| range.start == 0),
            held().any(|range| range.end == text.len()),
        );
        copied
    }

    fn apply(self, copied: &mut String, from_start: bool, to_end: bool) {
        if self.strip_leading && from_start && copied.starts_with('\n') {
            copied.remove(0);
        }
        if to_end {
            if self.strip_trailing && copied.ends_with('\n') {
                copied.pop();
            }
            copied.extend(std::iter::repeat_n('\n', self.after));
        }
    }
}
