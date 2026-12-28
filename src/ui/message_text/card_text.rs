//! A link preview card's texts, cut to the lines Telegram Desktop gives them
//! (`WebPage::countCurrentSize`): five between the site name (one), the
//! title (two) and the description (the rest), ending in an ellipsis.
//!
//! The description's share depends on how the title wraps, so each text
//! is measured and cut at the width the card gives it, with the same
//! shaping that draws it. It is drawn by [`SelectableRichText`], and a
//! selection that goes on past a cut text copies the hidden rest too.
#![deny(clippy::indexing_slicing)]

use super::super::selectable_text::{CARD_PIECE, Clipped, SelectableRichText, message_order};
use super::*;
use crate::ui::history::bubble_width::{PREVIEW_LINES, PREVIEW_TITLE_LINES};
use gpui_kit::Size;
use gpui_kit::base::input::bidi_paragraph::BidiParagraph;
use std::cell::Cell;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation as _;

const ELLIPSIS: &str = "\u{2026}";

/// How many lines a text of the card may take.
#[derive(Clone, PartialEq)]
pub(super) enum LineBudget {
    Fixed(usize),
    /// The description's: what `linesMax` leaves after the site name
    /// (`site` lines) and the title, wrapped at the description's width.
    Rest {
        site: usize,
        /// Empty without a title.
        title: SharedString,
        title_size: Pixels,
    },
}

/// One text of a link preview card, selectable like the message's own.
/// `part` is its place in the card: site name, title, description, URL.
pub(super) fn card_text(
    msg_key: (i64, u64),
    part: u64,
    above: bool,
    text: String,
    budget: LineBudget,
) -> AnyElement {
    let piece = if above { part } else { CARD_PIECE + part };
    div()
        .debug_selector(move || format!("link-preview-text-{}-{part}", msg_key.1))
        .min_w_0()
        .child(CardText {
            id: format!("link-preview-text-{}-{part}", msg_key.1).into(),
            msg_key,
            order: message_order(msg_key.1, piece, false),
            text: text.into(),
            budget,
            reveal: crate::ui::text_reveal::current(),
            shaper: None,
            drawn: None,
        })
        .into_any_element()
}

struct CardText {
    id: SharedString,
    msg_key: (i64, u64),
    order: u64,
    text: SharedString,
    budget: LineBudget,
    reveal: Option<crate::ui::text_reveal::RevealPaint>,
    /// Set by `request_layout`.
    shaper: Option<Shaper>,
    drawn: Option<AnyElement>,
}

/// A text as it is drawn: all of it, or a prefix and an ellipsis.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fit {
    visible: SharedString,
    /// Bytes of the source `visible` starts with.
    kept: usize,
    cut: bool,
}

/// A text wrapped once: its rows, and where the last row asked for ends.
struct Wrapped {
    width: Pixels,
    rows: usize,
    row_end: usize,
}

/// `text` within `max` rows. `wrap` lays a text out and says where row
/// `max` ends; `rows` counts the rows a text takes drawn. What is cut ends
/// at a character boundary, without the blanks before the ellipsis. The
/// search starts where the last allowed row of the whole text ends, so it
/// tries few prefixes.
fn fit<C>(
    cx: &mut C,
    text: &str,
    max: usize,
    wrap: impl FnOnce(&mut C, &str) -> Wrapped,
    mut rows: impl FnMut(&mut C, &str) -> usize,
) -> Fit {
    let content = text.trim_end();
    let whole = || Fit {
        visible: content.to_string().into(),
        kept: content.len(),
        cut: false,
    };
    if content.is_empty() {
        return whole();
    }
    let full = wrap(cx, content);
    if full.rows <= max {
        return whole();
    }
    // Where a prefix may end, by characters kept; 0 keeps none.
    let ends: Vec<usize> = content
        .grapheme_indices(true)
        .map(|(at, _)| at)
        .chain(std::iter::once(content.len()))
        .collect();
    let cut_at = |count: usize| {
        let end = ends.get(count).copied().unwrap_or(content.len());
        let kept = content.get(..end).unwrap_or_default().trim_end();
        Fit {
            visible: format!("{kept}{ELLIPSIS}").into(),
            kept: kept.len(),
            cut: true,
        }
    };
    let mut fits = |count: usize| count == 0 || rows(cx, &cut_at(count).visible) <= max;
    let last = ends.len() - 1;
    let guess = ends.partition_point(|&end| end <= full.row_end);
    let guess = guess.saturating_sub(1).min(last);
    // Doubling steps away from the guess until the answer is between `low`
    // (fits) and `high` (does not), then halving. The whole text does not fit.
    let (mut low, mut high, mut step) = (guess, guess, 1);
    if fits(guess) {
        high = last;
        while low < last {
            let next = (low + step).min(last);
            if next == last || !fits(next) {
                high = next;
                break;
            }
            low = next;
            step *= 2;
        }
    } else {
        loop {
            low = high.saturating_sub(step);
            if fits(low) {
                break;
            }
            high = low;
            step *= 2;
        }
    }
    while high > low + 1 {
        let mid = low + (high - low) / 2;
        if fits(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    cut_at(low)
}

/// `text` wrapped at `wrap` in `style`, as `SelectableRichText` draws it,
/// with the end of its `row`th row. Trial layouts stay out of the shared
/// paragraph cache: only what is drawn belongs there.
fn wrapped(
    text: &str,
    style: &TextStyle,
    wrap: Option<Pixels>,
    row: usize,
    window: &mut Window,
) -> Wrapped {
    let font_size = style.font_size.to_pixels(window.rem_size());
    let text: SharedString = text.to_string().into();
    let runs = [style.to_run(text.len())];
    let none = Wrapped {
        width: px(0.),
        rows: 1,
        row_end: text.len(),
    };
    // Right-to-left text is wrapped by the bidirectional layout.
    if quill::text::has_rtl_text(&text) {
        let line_height = line_height(style, window);
        if let Some(paragraph) =
            BidiParagraph::layout(&text, &runs, font_size, line_height, wrap, window)
        {
            return Wrapped {
                width: paragraph.width(),
                rows: (paragraph.size().height / line_height).round().max(1.) as usize,
                row_end: paragraph
                    .row_range(row.saturating_sub(1))
                    .map_or(text.len(), |range| range.end),
            };
        }
    }
    let Ok(lines) = window
        .text_system()
        .shape_text(text.clone(), font_size, &runs, wrap, None)
    else {
        return none;
    };
    let mut shaped = Wrapped { rows: 0, ..none };
    let mut start = 0;
    for line in &lines {
        shaped.width = shaped.width.max(line.width());
        let boundaries = line.wrap_boundaries();
        // The `row`th row, when this hard line holds it.
        if let Some(within) = row.checked_sub(shaped.rows + 1)
            && within <= boundaries.len()
        {
            let at = boundaries.get(within).and_then(|boundary| {
                let run = line.runs().get(boundary.run_ix)?;
                Some(run.glyphs.get(boundary.glyph_ix)?.index)
            });
            shaped.row_end = start + at.unwrap_or(line.len());
        }
        shaped.rows += boundaries.len() + 1;
        start += line.len() + 1;
    }
    shaped.rows = shaped.rows.max(1);
    shaped
}

fn line_height(style: &TextStyle, window: &Window) -> Pixels {
    let font_size = style.font_size.to_pixels(window.rem_size());
    window.pixel_snap(
        style
            .line_height
            .to_pixels(font_size.into(), window.rem_size()),
    )
}

/// The rows `budget` allows a text of `style` at `wrap`.
fn max_rows(
    budget: &LineBudget,
    style: &TextStyle,
    wrap: Option<Pixels>,
    window: &mut Window,
) -> usize {
    match budget {
        LineBudget::Fixed(rows) => *rows,
        LineBudget::Rest {
            site,
            title,
            title_size,
        } => {
            let title_rows = if title.is_empty() {
                0
            } else {
                let title_style = TextStyle {
                    font_size: (*title_size).into(),
                    font_weight: FontWeight::MEDIUM,
                    ..style.clone()
                };
                wrapped(title, &title_style, wrap, 1, window)
                    .rows
                    .min(PREVIEW_TITLE_LINES)
            };
            PREVIEW_LINES.saturating_sub(site + title_rows)
        }
    }
}

/// A text cut and measured at one width.
#[derive(Clone)]
struct Shown {
    fit: Fit,
    size: Size<Pixels>,
}

/// Everything [`Shown`] depends on.
#[derive(PartialEq)]
struct ShownFor {
    text: SharedString,
    budget: LineBudget,
    wrap: Option<Pixels>,
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
}

/// The widths a card's text keeps its cut for: more than one layout asks.
const KEPT_WIDTHS: usize = 8;

/// A card text's cuts, kept with its element: layout asks at several
/// widths, several times a frame.
type Cuts = Rc<Cell<Vec<(ShownFor, Shown)>>>;

#[derive(Clone)]
struct Shaper {
    text: SharedString,
    budget: LineBudget,
    style: TextStyle,
    cuts: Cuts,
}

impl Shaper {
    fn shown(&self, wrap: Option<Pixels>, window: &mut Window) -> Shown {
        let style = &self.style;
        let wanted = ShownFor {
            text: self.text.clone(),
            budget: self.budget.clone(),
            wrap,
            font: style.font(),
            font_size: style.font_size.to_pixels(window.rem_size()),
            line_height: line_height(style, window),
        };
        let mut cuts = self.cuts.take();
        let shown = match cuts.iter().find(|(key, _)| *key == wanted) {
            Some((_, shown)) => shown.clone(),
            None => {
                let shown = self.cut(wrap, wanted.line_height, window);
                if cuts.len() >= KEPT_WIDTHS {
                    cuts.remove(0);
                }
                cuts.push((wanted, shown.clone()));
                shown
            }
        };
        self.cuts.set(cuts);
        shown
    }

    fn cut(&self, wrap: Option<Pixels>, line_height: Pixels, window: &mut Window) -> Shown {
        let style = &self.style;
        let max = max_rows(&self.budget, style, wrap, window);
        // The whole text's width and rows, from `fit`'s one layout of it.
        let mut full = (px(0.), 1);
        let fit = fit(
            window,
            &self.text,
            max,
            |window, content| {
                let shaped = wrapped(content, style, wrap, max, window);
                full = (shaped.width, shaped.rows);
                shaped
            },
            |window, prefix| wrapped(prefix, style, wrap, 1, window).rows,
        );
        let (full_width, full_rows) = full;
        let (width, rows) = if !fit.cut {
            (full_width, full_rows)
        } else {
            let drawn = wrapped(&fit.visible, style, wrap, 1, window);
            // Unconstrained, the card is as wide as the whole text asks
            // (`Ui::Text::String::maxWidth`), cut or not.
            let width = if wrap.is_none() {
                full_width
            } else {
                drawn.width
            };
            (width, drawn.rows)
        };
        Shown {
            fit,
            size: size(width.ceil(), line_height * rows as f32),
        }
    }
}

impl Element for CardText {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone().into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let cuts = match global_id {
            Some(global_id) => window.with_element_state(global_id, |retained: Option<Cuts>, _| {
                let cuts = retained.unwrap_or_default();
                (cuts.clone(), cuts)
            }),
            None => Cuts::default(),
        };
        let shaper = Shaper {
            text: self.text.clone(),
            budget: self.budget.clone(),
            style: window.text_style(),
            cuts,
        };
        self.shaper = Some(shaper.clone());
        let mut layout_style = Style::default();
        layout_style.min_size.width = px(0.).into();
        let id =
            window.request_measured_layout(layout_style, move |known, available, window, _| {
                let wrap = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    _ => None,
                });
                shaper.shown(wrap, window).size
            });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let Some(shaper) = &self.shaper else {
            return;
        };
        let Fit { visible, kept, cut } = shaper.shown(Some(bounds.size.width), window).fit;
        let selectable =
            SelectableRichText::new(self.id.clone(), visible.clone(), StyledText::new(visible))
                .bidi(Vec::new(), Vec::new())
                .selection_color(accent().opacity(0.35).into())
                .message(self.msg_key)
                .document_order(self.order)
                .beside_message_text()
                .revealing(self.reveal.clone())
                .clipped(Clipped {
                    source: self.text.clone(),
                    kept,
                    elided: cut,
                });
        let name = self.id.clone();
        let mut drawn = div()
            .w(bounds.size.width)
            // As tall as the text comes out, whatever was reserved for it.
            .debug_selector(move || format!("drawn-{name}"))
            .child(selectable)
            .into_any_element();
        drawn.prepaint_as_root(
            bounds.origin,
            size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            ),
            window,
            cx,
        );
        self.drawn = Some(drawn);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(drawn) = self.drawn.as_mut() {
            drawn.paint(window, cx);
        }
    }
}

/// The lines `text` wraps to at `width`, at most `max`; none when empty.
fn wrapped_lines(
    cx: &App,
    text: &str,
    size: Pixels,
    weight: FontWeight,
    width: i32,
    max: usize,
) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut face = font(cx.theme().font_family.clone());
    face.weight = weight;
    let mut wrapper = cx.text_system().line_wrapper(face, size);
    let mut lines = 0;
    for line in text.split('\n') {
        if lines >= max {
            break;
        }
        let fragments = [LineFragment::text(line)];
        lines += 1 + wrapper
            .wrap_line(
                &fragments,
                px(width.max(1) as f32),
                IndentAdjustment::NoIndent,
            )
            .take(max)
            .count();
    }
    lines.min(max)
}

/// The box of a link preview's picture, as `WebPage::countCurrentSize`
/// sizes it: the large photo across the card's inside
/// (`bubble_width::preview_photo_frame`), the small thumbnail as tall as
/// the copy beside it up to five lines and at most square
/// (`bubble_width::article_thumb`).
pub(super) fn preview_frame(
    preview: &quill::telegram::envelope::LinkPreview,
    photo: &quill::telegram::envelope::PhotoContent,
    font: Pixels,
    small: Pixels,
    room: crate::ui::history::bubble_width::BubbleRoom,
    cx: &App,
) -> ThumbFrame {
    use crate::ui::history::bubble_width::{
        CopyLines, article_thumb, preview_inner_max, preview_photo_frame,
    };
    let dims = photo
        .largest_size()
        .or_else(|| photo.thumb_size())
        .map_or((0, 0), |size| (size.width, size.height));
    if preview.show_large_media {
        let (w, h) = preview_photo_frame(dims, room);
        return ThumbFrame::Fill {
            min_width: px(w as f32),
            ratio: w as f32 / h.max(1) as f32,
        };
    }
    let heights = (
        f32::from(font) * room.line(),
        f32::from(small) * room.line(),
    );
    let site = usize::from(!preview.site_name.is_empty());
    let title = preview.title.replace('\n', " ");
    let description = preview.description.trim_end();
    let (w, h) = article_thumb(dims, heights, preview_inner_max(room), |width| {
        let title = wrapped_lines(
            cx,
            &title,
            font,
            FontWeight::MEDIUM,
            width,
            PREVIEW_TITLE_LINES,
        );
        let rest = PREVIEW_LINES.saturating_sub(site + title);
        CopyLines {
            site,
            title,
            description: wrapped_lines(cx, description, small, FontWeight::NORMAL, width, rest),
        }
    });
    ThumbFrame::Fixed(px(w as f32), px(h as f32))
}

#[cfg(test)]
mod tests {
    use super::{Fit, Wrapped, fit};
    use gpui_kit::px;

    /// Rows of at most `per_row` characters, one more for each line break.
    fn count(text: &str, per_row: usize) -> usize {
        text.split('\n')
            .map(|line| line.chars().count().div_ceil(per_row).max(1))
            .sum()
    }

    /// [`fit`] over [`count`], and how many prefixes it tried.
    fn cut(text: &str, max: usize) -> (Fit, usize) {
        let mut tried = 0;
        let fit = fit(
            &mut (),
            text,
            max,
            |_, content| {
                // Where the `max`th row ends.
                let mut rows = 0;
                let row_end = content
                    .char_indices()
                    .map(|(at, c)| at + c.len_utf8())
                    .take_while(|&end| {
                        rows = count(content.get(..end).unwrap_or_default(), 10);
                        rows <= max
                    })
                    .last()
                    .unwrap_or(0);
                Wrapped {
                    width: px(0.),
                    rows: count(content, 10),
                    row_end,
                }
            },
            |_, prefix| {
                tried += 1;
                count(prefix, 10)
            },
        );
        (fit, tried)
    }

    #[test]
    fn a_text_within_its_lines_is_whole() {
        let (fit, tried) = cut("one\ntwo\n\n", 2);
        assert_eq!(
            (fit.visible.as_ref(), fit.cut, tried),
            ("one\ntwo", false, 0)
        );
    }

    #[test]
    fn many_short_lines_are_cut_at_the_last_allowed() {
        let text: Vec<String> = (1..=60).map(|i| format!("#tag{i}")).collect();
        let (fit, _) = cut(&text.join("\n"), 3);
        assert_eq!(fit.visible, "#tag1\n#tag2\n#tag3\u{2026}");
        assert_eq!(fit.kept, "#tag1\n#tag2\n#tag3".len());
        assert!(fit.cut);
    }

    #[test]
    fn a_long_paragraph_keeps_room_for_the_ellipsis_in_few_tries() {
        let (fit, tried) = cut(&"a".repeat(5_000), 2);
        assert_eq!(fit.visible, format!("{}\u{2026}", "a".repeat(19)));
        assert_eq!(fit.kept, 19);
        assert!(tried <= 3, "{tried}");
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let family = "\u{1F468}\u{200D}\u{1F469}";
        let (fit, _) = cut(&family.repeat(40), 1);
        assert!(fit.visible.strip_suffix('\u{2026}').is_some());
        assert_eq!(fit.kept % family.len(), 0);
    }
}
