// Modified by the Quill project (2026) from gpui-base 0.7.3 (Apache-2.0):
// bidirectional text support and formatting spans in the input engine. See
// third_party/gpui-base/QUILL-CHANGES.md.
use super::inline_line::InputLine;
use super::row_wrap::{LONG_LINE, Resume, TextMetrics, is_long_text, wrap_rows};
use gpui::Half;
use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, ContentMask, Font, FontStyle, FontWeight, Pixels, Point, ShapedLine, Size,
    TextAlign, Window, point, px, size,
};
use ropey::Rope;
use smallvec::SmallVec;
use sum_tree::{Bias, Dimensions, SumTree};

use crate::input::{
    Point as TreeSitterPoint, RopeExt, TabSize,
    layout::{LastLayout, WhitespaceIndicators},
    tab_stops::tab_stop_width,
};

/// A byte range drawn in another weight or style than the wrapper's font, such as a bold
/// text decoration. Wrapping measures it as drawn, so it does not run past the wrap width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FontSpan {
    pub(crate) range: Range<usize>,
    pub(crate) weight: Option<FontWeight>,
    pub(crate) style: Option<FontStyle>,
}

/// Quill: one sorted, disjoint list of font changes from the formatting spans'
/// (`formatting`) and the decorations' (`decorations`). Where both cover a byte,
/// each field of the formatting change wins over the decoration's.
fn merge_font_changes(
    formatting: &[(Range<usize>, crate::input::text_spans::FontChange)],
    decorations: &[FontSpan],
) -> crate::input::text_spans::SpanFonts {
    use crate::input::text_spans::FontChange;
    let mut bounds: Vec<usize> = formatting
        .iter()
        .map(|(range, _)| range)
        .chain(decorations.iter().map(|span| &span.range))
        .flat_map(|range| [range.start, range.end])
        .collect();
    bounds.sort_unstable();
    bounds.dedup();
    let mut merged: Vec<(Range<usize>, FontChange)> = Vec::new();
    for piece in bounds.windows(2) {
        let &[start, end] = piece else { continue };
        let format = formatting
            .iter()
            .find(|(range, _)| range.start <= start && end <= range.end)
            .map(|(_, change)| change);
        let decoration = decorations
            .iter()
            .find(|span| span.range.start <= start && end <= span.range.end);
        let change = FontChange {
            weight: format
                .and_then(|change| change.weight)
                .or(decoration.and_then(|span| span.weight)),
            style: format
                .and_then(|change| change.style)
                .or(decoration.and_then(|span| span.style)),
            family: format.and_then(|change| change.family.clone()),
        };
        if change == FontChange::default() {
            continue;
        }
        match merged.last_mut() {
            Some((last, last_change)) if last.end == start && *last_change == change => {
                last.end = end;
            }
            _ => merged.push((start..end, change)),
        }
    }
    merged.into()
}

/// Controls how soft-wrapped continuation lines are indented.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WrappingIndent {
    /// Continuation lines start flush-left at the full editor width.
    None,
    /// Continuation lines keep the same indentation as the first line.
    #[default]
    Same,
}

/// What the layout of a line leaves out. Only the rows of a long line that can
/// reach the viewport are shaped (Quill patch).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OmittedRows {
    rows_before: usize,
    bytes_before: usize,
    rows_after: usize,
    bytes_after: usize,
}

/// The rows of a line to lay out this frame (Quill patch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LineWindow {
    /// Indexes into the wrapped rows of the line.
    pub(crate) rows: Range<usize>,
    /// The bytes of those rows, relative to the line.
    pub(crate) bytes: Range<usize>,
    pub(crate) omitted: OmittedRows,
}

impl LineWindow {
    pub(crate) fn is_whole(&self) -> bool {
        self.omitted == OmittedRows::default()
    }
}

/// A line with soft wrapped lines info.
#[derive(Debug, Clone)]
pub(crate) struct LineItem {
    /// The byte length of the line, without the end `\n`.
    len: usize,
    /// Number of leading characters of the line reserved as indentation for continuation wrapped
    /// lines, when [`WrappingIndent::Same`] is used.
    ///
    /// Zero when [`WrappingIndent::None`] is used or the line is not wrapped.
    pub(crate) indent: u32,
    /// The soft wrapped lines relative byte range (0..len) of this line (Include first line).
    ///
    /// Not contains the line end `\n`.
    pub(crate) wrapped_lines: SmallVec<[Range<usize>; 1]>,
}

impl LineItem {
    /// Get the bytes length of this line.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Get number of soft wrapped lines of this line (include the first line).
    #[inline]
    pub(crate) fn lines_len(&self) -> usize {
        self.wrapped_lines.len()
    }

    /// The rows to lay out when this line starts at display row `first_row` and
    /// the display rows `wanted` matter: all of them unless the line is long, and
    /// then at least one, so the layout always has a row to stand on (Quill patch).
    pub(crate) fn window(&self, first_row: usize, wanted: &Range<usize>) -> LineWindow {
        let total = self.lines_len();
        let whole = LineWindow {
            rows: 0..total,
            bytes: 0..self.len,
            omitted: OmittedRows::default(),
        };
        if self.len < LONG_LINE {
            return whole;
        }
        let start = wanted
            .start
            .saturating_sub(first_row)
            .min(total.saturating_sub(1));
        let end = wanted
            .end
            .saturating_sub(first_row)
            .min(total)
            .max(start + 1);
        let (Some(first), Some(last)) = (
            self.wrapped_lines.get(start),
            self.wrapped_lines.get(end - 1),
        ) else {
            return whole;
        };
        LineWindow {
            rows: start..end,
            bytes: first.start..last.end,
            omitted: OmittedRows {
                rows_before: start,
                bytes_before: first.start,
                rows_after: total - end,
                bytes_after: self.len - last.end,
            },
        }
    }
}

/// Summary of a subtree of [`LineItem`]s, maintained incrementally by the [`SumTree`].
#[derive(Debug, Clone)]
pub(crate) struct LineSummary {
    /// Number of buffer lines.
    buffer_rows: usize,
    /// Number of wrap rows (sum of each line's `lines_len()`).
    wrap_rows: usize,
    /// Sum of byte lengths of the buffer lines (without the trailing `\n`).
    bytes: usize,
    /// Byte length of the longest line in this subtree.
    max_line_len: usize,
    /// Buffer row (relative to this subtree) of the first line achieving `max_line_len`.
    longest_row: usize,
}

impl sum_tree::Summary for LineSummary {
    type Context<'a> = &'a ();

    fn zero(_: &()) -> Self {
        LineSummary {
            buffer_rows: 0,
            wrap_rows: 0,
            bytes: 0,
            max_line_len: 0,
            longest_row: 0,
        }
    }

    fn add_summary(&mut self, other: &Self, _: &()) {
        // Keep the leftmost row that achieves a strictly greater length
        if other.max_line_len > self.max_line_len {
            self.longest_row = self.buffer_rows + other.longest_row;
            self.max_line_len = other.max_line_len;
        }
        self.buffer_rows += other.buffer_rows;
        self.wrap_rows += other.wrap_rows;
        self.bytes += other.bytes;
    }
}

impl sum_tree::Item for LineItem {
    type Summary = LineSummary;

    fn summary(&self, _: &()) -> LineSummary {
        LineSummary {
            buffer_rows: 1,
            wrap_rows: self.lines_len(),
            bytes: self.len(),
            max_line_len: self.len(),
            longest_row: 0,
        }
    }
}

/// Cursor dimension counting buffer rows.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct BufferRows(pub usize);

impl<'a> sum_tree::Dimension<'a, LineSummary> for BufferRows {
    fn zero(_: &()) -> Self {
        BufferRows(0)
    }

    fn add_summary(&mut self, summary: &'a LineSummary, _: &()) {
        self.0 += summary.buffer_rows;
    }
}

/// Cursor dimension counting wrap rows.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct WrapRows(pub usize);

impl<'a> sum_tree::Dimension<'a, LineSummary> for WrapRows {
    fn zero(_: &()) -> Self {
        WrapRows(0)
    }

    fn add_summary(&mut self, summary: &'a LineSummary, _: &()) {
        self.0 += summary.wrap_rows;
    }
}

/// Used to prepare the text with soft wrap to be get lines to displayed in the Editor.
///
/// After use lines to calculate the scroll size of the Editor.
pub(crate) struct TextWrapper {
    text: Rope,
    font: Font,
    font_size: Pixels,
    /// If is none, it means the text is not wrapped
    wrap_width: Option<Pixels>,
    wrapping_indent: WrappingIndent,
    /// Spaces per tab stop, so tabs are measured as they are drawn.
    tab_size: usize,
    /// The lines by split \n
    pub(crate) lines: SumTree<LineItem>,

    inline_metrics: Rc<[(Range<usize>, Pixels)]>,
    /// Font changes of formatting spans (Quill patch, `text_spans.rs`).
    span_fonts: crate::input::text_spans::SpanFonts,
    /// Upstream 0.12's font spans: sorted, disjoint ranges that text decorations
    /// draw in another weight or style than `font` (Quill: wrapped together with
    /// `span_fonts`, see `effective_fonts`).
    font_spans: Rc<[FontSpan]>,
    /// Bumped whenever the lines are wrapped again.
    version: usize,
    _initialized: bool,
}

#[allow(unused)]
impl TextWrapper {
    pub(crate) fn new(font: Font, font_size: Pixels, wrap_width: Option<Pixels>) -> Self {
        Self {
            text: Rope::new(),
            font,
            font_size,
            wrap_width,
            wrapping_indent: WrappingIndent::default(),
            tab_size: TabSize::default().tab_size,
            lines: SumTree::new(&()),
            inline_metrics: Rc::from([]),
            span_fonts: Rc::from([]),
            font_spans: Rc::from([]),
            version: 0,
            _initialized: false,
        }
    }

    /// Whether the text has been shaped once, which happens at the first layout.
    #[inline]
    pub(crate) fn is_prepared(&self) -> bool {
        self._initialized
    }

    #[inline]
    pub(crate) fn set_default_text(&mut self, text: &Rope) {
        self.text = text.clone();
        // Rows wrapped before the first layout (turning soft wrap on, say) were for the old text.
        // Kept, they would outlive it: the first layout of a shorter text replaces only as many
        // rows as the new text has, and its lines are then read past their end.
        if !self._initialized {
            self.lines = SumTree::new(&());
            self.version = self.version.wrapping_add(1);
        }
    }

    /// Get reference to the rope text.
    #[inline]
    pub(crate) fn text(&self) -> &Rope {
        &self.text
    }

    /// Get the total number of lines including wrapped lines.
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.lines.summary().wrap_rows
    }

    /// A number that changes whenever the lines are wrapped again.
    #[inline]
    pub(crate) fn version(&self) -> usize {
        self.version
    }

    /// Get the total number of buffer lines.
    #[inline]
    pub(crate) fn lines_count(&self) -> usize {
        self.lines.summary().buffer_rows
    }

    /// Get the 0-based row index of the longest line (by byte length).
    #[inline]
    pub(crate) fn longest_row(&self) -> usize {
        self.lines.summary().longest_row
    }

    /// Get the line item by buffer row index.
    #[inline]
    pub(crate) fn line(&self, row: usize) -> Option<&LineItem> {
        let mut cursor = self.lines.cursor::<BufferRows>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        cursor.item()
    }

    /// Iterate buffer lines in order.
    #[inline]
    pub(crate) fn iter_lines(&self) -> impl Iterator<Item = &LineItem> {
        self.lines.iter()
    }

    /// First wrap row of buffer line `row`. Returns the total wrap row count if `row` is
    /// out of range.
    pub(crate) fn buffer_line_to_first_wrap_row(&self, row: usize) -> usize {
        let mut cursor = self.lines.cursor::<Dimensions<BufferRows, WrapRows>>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        cursor.start().1.0
    }

    /// Wrap row range of buffer line `row`.
    pub(crate) fn buffer_line_to_wrap_row_range(&self, row: usize) -> Range<usize> {
        let mut cursor = self.lines.cursor::<Dimensions<BufferRows, WrapRows>>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        let start = cursor.start().1.0;
        let len = cursor.item().map(|l| l.lines_len()).unwrap_or(0);
        start..start + len
    }

    /// Buffer line containing wrap row `wrap_row`, clamped to the last line.
    pub(crate) fn wrap_row_to_buffer_line(&self, wrap_row: usize) -> usize {
        let mut cursor = self.lines.cursor::<Dimensions<WrapRows, BufferRows>>(&());
        cursor.seek(&WrapRows(wrap_row), Bias::Right);
        match cursor.item() {
            Some(_) => cursor.start().1.0,
            None => self.lines_count().saturating_sub(1),
        }
    }

    pub(crate) fn wrap_width(&self) -> Option<Pixels> {
        self.wrap_width
    }

    /// Wrap the next whole-text update at `wrap_width`, leaving the current rows as they are.
    /// Ignored when the text is not wrapped.
    pub(crate) fn prepare_wrap_width(&mut self, wrap_width: Pixels) {
        if self.wrap_width.is_some() {
            self.wrap_width = Some(wrap_width);
        }
    }

    pub(crate) fn set_wrap_width(&mut self, wrap_width: Option<Pixels>, cx: &mut App) {
        if wrap_width == self.wrap_width {
            return;
        }

        self.wrap_width = wrap_width;
        self.update_all(&self.text.clone(), cx);
    }

    pub(crate) fn set_wrapping_indent(&mut self, wrapping_indent: WrappingIndent, cx: &mut App) {
        if wrapping_indent == self.wrapping_indent {
            return;
        }

        self.wrapping_indent = wrapping_indent;
        self.update_all(&self.text.clone(), cx);
    }

    /// Returns whether the tab size changed, and so the wrapping.
    pub(crate) fn set_tab_size(&mut self, tab_size: usize, cx: &mut App) -> bool {
        if tab_size == self.tab_size {
            return false;
        }

        self.tab_size = tab_size;
        self.update_all(&self.text.clone(), cx);
        true
    }

    /// The font and size the text was last wrapped with.
    pub(crate) fn text_style(&self) -> (&Font, Pixels) {
        (&self.font, self.font_size)
    }

    pub(crate) fn set_font(&mut self, font: Font, font_size: Pixels, cx: &mut App) {
        if self.font.eq(&font) && self.font_size == font_size {
            return;
        }

        self.font = font;
        self.font_size = font_size;
        self.update_all(&self.text.clone(), cx);
    }

    pub(crate) fn prepare_if_need(&mut self, text: &Rope, cx: &mut App) -> bool {
        if self._initialized {
            return false;
        }
        self._initialized = true;
        // The first layout wraps `text` from scratch, whatever rows were made before it.
        self.lines = SumTree::new(&());
        self.text = text.clone();
        self.update_all(text, cx);
        true
    }

    /// Update the text wrapper and recalculate the wrapped lines.
    ///
    /// If the `text` is the same as the current text, do nothing.
    ///
    /// - `changed_text`: The text [`Rope`] that has changed.
    /// - `range`: The `selected_range` before change.
    /// - `new_text`: The inserted text.
    /// - `force`: Whether to force the update, if false, the update will be skipped if the text is the same.
    /// - `cx`: The application context.
    pub(crate) fn update(
        &mut self,
        changed_text: &Rope,
        range: &Range<usize>,
        new_text: &Rope,
        cx: &mut App,
    ) {
        let system = cx.text_system().clone();
        let shaper = gpui::WindowTextSystem::new(system.clone());
        let tab_stop = tab_stop_width(&shaper, &self.font, self.font_size, self.tab_size);
        let mut metrics = TextMetrics::new(
            self.font.clone(),
            self.font_size,
            tab_stop,
            self.inline_metrics.clone(),
            self.effective_fonts(),
            system,
        );
        let wrapping_indent = self.wrapping_indent;
        let long_text = is_long_text(changed_text.len());
        let mut wrap_line = |line: &str, wrap_width, line_start, resume: Option<&Resume>| {
            let mut widths = metrics.line(line, line_start);
            let atoms = widths.atoms();
            let (widths, indent) = (&mut widths, wrapping_indent);
            wrap_rows(line, wrap_width, indent, &atoms, resume, widths, long_text)
        };
        if is_long_text(self.text.len()) == long_text {
            self._update(changed_text, range, new_text, &mut wrap_line);
        } else {
            // Across the mark every line changes how it measures.
            let all = 0..self.text.len();
            self._update(changed_text, &all, changed_text, &mut wrap_line);
        }
    }

    /// Update for a sorted, disjoint batch of `(pre_edit_range, inserted_len)`
    /// edits (upstream 1.0's multi-cursor path). QUILL: rows are wrapped by
    /// `row_wrap.rs`, so the batch wraps again as one edit spanning from the
    /// first edit's start to the last edit's end.
    pub(crate) fn update_batch(
        &mut self,
        old_text: &Rope,
        changed_text: &Rope,
        edits: &[(Range<usize>, usize)],
        cx: &mut App,
    ) {
        let (Some((first, _)), Some((last, _))) = (edits.first(), edits.last()) else {
            return;
        };
        let start = first.start.min(old_text.len());
        let end = last.end.clamp(start, old_text.len());
        let new_end = (end + changed_text.len())
            .saturating_sub(old_text.len())
            .clamp(start, changed_text.len());
        let new_text = Rope::from(changed_text.slice(start..new_end).to_string());
        self.update(changed_text, &(start..end), &new_text, cx);
    }

    pub(crate) fn adjust_inline_metrics(&mut self, range: &Range<usize>, new_len: usize) {
        if self.inline_metrics.is_empty() {
            return;
        }
        let shift = new_len as isize - range.len() as isize;
        self.inline_metrics = self
            .inline_metrics
            .iter()
            .filter_map(|(token, width)| {
                if token.start < range.end && range.start < token.end {
                    return None;
                }
                let token = if token.start >= range.end {
                    token.start.checked_add_signed(shift)?..token.end.checked_add_signed(shift)?
                } else {
                    token.clone()
                };
                Some((token, *width))
            })
            .collect();
    }

    pub(crate) fn adjust_inline_metrics_batch(&mut self, edits: &[(Range<usize>, usize)]) {
        if self.inline_metrics.is_empty() || edits.is_empty() {
            return;
        }
        if let [(range, new_len)] = edits {
            self.adjust_inline_metrics(range, *new_len);
            return;
        }
        let prefix = crate::input::decorations::prefix_deltas(edits);
        self.inline_metrics = self
            .inline_metrics
            .iter()
            .filter_map(|(token, width)| {
                let ix = edits.partition_point(|(r, _)| r.end <= token.start);
                if let Some((r, _)) = edits.get(ix)
                    && r.start < token.end
                {
                    return None;
                }
                let shift = *prefix.get(ix)?;
                let token =
                    token.start.checked_add_signed(shift)?..token.end.checked_add_signed(shift)?;
                Some((token, *width))
            })
            .collect();
    }

    /// Install the font changes of the formatting spans (Quill patch). `rewrap`
    /// says which rows to wrap again: none (an edit that rewraps its own rows
    /// next), the rows of entries that changed, or every row an old or new
    /// entry touches (after undo or redo moved text and spans together).
    /// Install span fonts without wrapping anything: the edit that changed
    /// them wraps its own rows next (Quill patch).
    pub(crate) fn stage_span_fonts(&mut self, fonts: crate::input::text_spans::SpanFonts) {
        self.span_fonts = fonts;
    }

    pub(crate) fn set_span_fonts(
        &mut self,
        fonts: crate::input::text_spans::SpanFonts,
        rewrap: crate::input::text_spans::SpanRewrap,
        cx: &mut App,
    ) {
        use crate::input::text_spans::SpanRewrap;
        if rewrap == SpanRewrap::None || self.wrap_width.is_none() {
            self.span_fonts = fonts;
            return;
        }
        let affected: Vec<Range<usize>> = if rewrap == SpanRewrap::Touched {
            self.span_fonts
                .iter()
                .chain(fonts.iter())
                .map(|(r, _)| r.clone())
                .collect()
        } else {
            self.span_fonts
                .iter()
                .filter(|entry| !fonts.contains(entry))
                .chain(
                    fonts
                        .iter()
                        .filter(|entry| !self.span_fonts.contains(entry)),
                )
                .map(|(r, _)| r.clone())
                .collect()
        };
        self.span_fonts = fonts;
        self.rewrap_rows_of(&affected, cx);
    }

    /// Wrap again every buffer row an `affected` range touches.
    fn rewrap_rows_of(&mut self, affected: &[Range<usize>], cx: &mut App) {
        if affected.is_empty() {
            return;
        }
        let text = self.text.clone();
        let len = text.len();
        let mut rows: Vec<(usize, usize)> = affected
            .iter()
            .map(|r| {
                (
                    text.offset_to_point(r.start.min(len)).row,
                    text.offset_to_point(r.end.min(len)).row,
                )
            })
            .collect();
        rows.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (a, b) in rows {
            match merged.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        for (first, last) in merged {
            let start = text.line_start_offset(first);
            let end = text.line_end_offset(last);
            self.update(
                &text,
                &(start..end),
                &Rope::from(text.slice(start..end).to_string()),
                cx,
            );
        }
    }

    pub(crate) fn set_inline_metrics(
        &mut self,
        metrics: Rc<[(Range<usize>, Pixels)]>,
        cx: &mut App,
    ) {
        if self.inline_metrics == metrics {
            return;
        }
        // Only rows whose element geometry changed need another wrap pass.
        let mut affected = Vec::new();
        let (mut old, mut new) = (
            self.inline_metrics.iter().peekable(),
            metrics.iter().peekable(),
        );
        while old.peek().is_some() || new.peek().is_some() {
            match (old.peek(), new.peek()) {
                (Some(a), Some(b)) if a == b => {
                    old.next();
                    new.next();
                }
                (Some(a), Some(b)) if a.0.start <= b.0.start => {
                    affected.push(a.0.clone());
                    old.next();
                }
                (Some(_), Some(b)) | (None, Some(b)) => {
                    affected.push(b.0.clone());
                    new.next();
                }
                (Some(a), None) => {
                    affected.push(a.0.clone());
                    old.next();
                }
                (None, None) => break,
            }
        }
        self.inline_metrics = metrics;
        self.rewrap_rows_of(&affected, cx);
    }

    /// Move the font spans over an edit of `range` into `new_len` bytes, the way text
    /// decorations move, so that only spans their owner changes need another wrap.
    pub(crate) fn adjust_font_spans(&mut self, range: &Range<usize>, new_len: usize) {
        if self.font_spans.is_empty() {
            return;
        }
        self.font_spans = self
            .font_spans
            .iter()
            .filter_map(|span| {
                let range =
                    crate::input::decorations::adjust_range_for_edit(&span.range, range, new_len);
                (!range.is_empty()).then(|| FontSpan {
                    range,
                    ..span.clone()
                })
            })
            .collect();
    }

    pub(crate) fn adjust_font_spans_batch(&mut self, edits: &[(Range<usize>, usize)]) {
        if self.font_spans.is_empty() || edits.is_empty() {
            return;
        }
        if edits.len() == 1 {
            self.adjust_font_spans(&edits[0].0, edits[0].1);
            return;
        }
        let prefix = crate::input::decorations::prefix_deltas(edits);
        self.font_spans = self
            .font_spans
            .iter()
            .filter_map(|span| {
                let range =
                    crate::input::decorations::adjust_range_for_edits(&span.range, edits, &prefix);
                (!range.is_empty()).then(|| FontSpan {
                    range,
                    ..span.clone()
                })
            })
            .collect();
    }

    /// Set the ranges drawn in another weight or style than the font, sorted and disjoint,
    /// and wrap again the lines whose spans changed.
    pub(crate) fn set_font_spans(&mut self, spans: Rc<[FontSpan]>, cx: &mut App) {
        if self.font_spans == spans {
            return;
        }
        let old = std::mem::replace(&mut self.font_spans, spans);
        // Before the first layout there are no rows yet; that layout wraps with the spans.
        if !self._initialized || self.wrap_width.is_none() {
            return;
        }
        // The spans in only one of the two lists are the ones that changed.
        let affected: Vec<Range<usize>> = old
            .iter()
            .filter(|span| !self.font_spans.contains(span))
            .chain(self.font_spans.iter().filter(|span| !old.contains(span)))
            .map(|span| span.range.clone())
            .collect();
        self.rewrap_rows_of(&affected, cx);
    }

    /// Quill: the font changes the wrapper measures with, the formatting spans'
    /// over the decorations' where both cover a byte.
    fn effective_fonts(&self) -> crate::input::text_spans::SpanFonts {
        if self.font_spans.is_empty() {
            return self.span_fonts.clone();
        }
        merge_font_changes(&self.span_fonts, &self.font_spans)
    }

    fn _update<F>(
        &mut self,
        changed_text: &Rope,
        range: &Range<usize>,
        new_text: &Rope,
        wrap_line: &mut F,
    ) where
        F: FnMut(&str, Pixels, usize, Option<&Resume>) -> Vec<gpui::Boundary>,
    {
        // Remove the old changed lines.
        let buffer_line_count = self.lines_count();
        let start_row = self.text.offset_to_point(range.start).row;
        let start_row = start_row.min(buffer_line_count.saturating_sub(1));
        let end_row = self.text.offset_to_point(range.end).row;
        let end_row = end_row.min(buffer_line_count.saturating_sub(1));

        // To add the new lines.
        let new_start_row = changed_text.offset_to_point(range.start).row;
        let new_end_row = changed_text
            .offset_to_point(range.start + new_text.len())
            .row;

        let mut new_lines = Vec::with_capacity(new_end_row.saturating_sub(new_start_row) + 1);
        let wrap_width = self.wrap_width;
        let edited_line = (start_row == end_row && new_start_row == new_end_row)
            .then(|| self.line(start_row))
            .flatten();
        let old_line_start = self.text.line_start_offset(start_row);
        let edit =
            range.start.saturating_sub(old_line_start)..range.end.saturating_sub(old_line_start);

        let mut lines = LinesFrom::new(changed_text, new_start_row);
        // line not contains `\n`.
        for _ in new_start_row..=new_end_row {
            let (line_start, line_str) = lines
                .next()
                .unwrap_or((changed_text.len(), Cow::Borrowed("")));
            let mut wrapped_lines = SmallVec::<[Range<usize>; 1]>::new();
            let mut prev_boundary_ix = 0;
            let mut indent_chars = 0;

            // If wrap_width is Pixels::MAX, skip wrapping to disable word wrap
            if let Some(wrap_width) = wrap_width {
                let resume = edited_line.and_then(|item| {
                    Resume::of(
                        &item.wrapped_lines,
                        item.indent as usize,
                        edit.clone(),
                        new_text.len(),
                        line_str.len(),
                    )
                });
                // Here only have wrapped line, if there is no wrap meet, the result is empty.
                for boundary in wrap_line(&line_str, wrap_width, line_start, resume.as_ref()) {
                    wrapped_lines.push(prev_boundary_ix..boundary.ix);
                    prev_boundary_ix = boundary.ix;
                    indent_chars = boundary.next_indent;
                }
            }

            // Reset of the line
            if prev_boundary_ix < line_str.len() || prev_boundary_ix == 0 {
                wrapped_lines.push(prev_boundary_ix..line_str.len());
            }

            new_lines.push(LineItem {
                len: line_str.len(),
                indent: indent_chars,
                wrapped_lines,
            });
        }

        if self.lines.is_empty() {
            self.lines = SumTree::from_iter(new_lines, &());
        } else {
            let mut cursor = self.lines.cursor::<BufferRows>(&());
            let mut new_tree = cursor.slice(&BufferRows(start_row), Bias::Right);
            // Skip the replaced rows
            cursor.seek_forward(&BufferRows(end_row + 1), Bias::Right);
            new_tree.extend(new_lines, &());
            // Untouched rows after the edit
            new_tree.append(cursor.suffix(), &());
            drop(cursor);
            self.lines = new_tree;
        }

        self.text = changed_text.clone();
        self.version = self.version.wrapping_add(1);
    }

    /// Update the text wrapper and recalculate the wrapped lines.
    ///
    /// If the `text` is the same as the current text, do nothing.
    fn update_all(&mut self, text: &Rope, cx: &mut App) {
        self.update(text, &(0..text.len()), &text, cx);
    }

    /// Return display point (with soft wrap) from the given byte offset in the text.
    ///
    /// Panics if the `offset` is out of bounds.
    pub(crate) fn offset_to_display_point(&self, offset: usize) -> WrapDisplayPoint {
        self.offset_to_display_point_with_affinity(offset, false)
    }

    /// Like [`Self::offset_to_display_point`], but honours the caret's line-end affinity.
    ///
    /// A soft wrap boundary is one offset shared by two visual rows. Without affinity it always
    /// resolves to the start of the second row, which is wrong for a caret that is being drawn at
    /// the end of the first one -- vertical movement would then step from the row below the one
    /// the user can see.
    pub(crate) fn offset_to_display_point_with_affinity(
        &self,
        offset: usize,
        line_end_affinity: bool,
    ) -> WrapDisplayPoint {
        let row = self.text.offset_to_point(offset).row;
        let start = self.text.line_start_offset(row);

        // Seek to buffer row
        let mut cursor = self.lines.cursor::<Dimensions<BufferRows, WrapRows>>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        let wrapped_row = cursor.start().1.0;
        let Some(line) = cursor.item() else {
            return WrapDisplayPoint::new(wrapped_row, 0, 0);
        };

        let local_offset = offset.saturating_sub(start);
        for (ix, range) in line.wrapped_lines.iter().enumerate() {
            // With affinity the boundary offset closes the current row instead of opening the
            // next one, so the range is matched inclusively.
            let matches =
                range.contains(&local_offset) || (line_end_affinity && local_offset == range.end);
            if matches {
                return WrapDisplayPoint::new(
                    wrapped_row + ix,
                    ix,
                    local_offset.saturating_sub(range.start),
                );
            }
        }

        // Otherwise return the eof of the line.
        let last_range = line.wrapped_lines.last().unwrap_or(&(0..0));
        let ix = line.lines_len().saturating_sub(1);
        return WrapDisplayPoint::new(wrapped_row + ix, ix, last_range.len());
    }

    /// Return byte offset in the text from the given display point (with soft wrap).
    ///
    /// Panics if the `point.row` is out of bounds.
    pub(crate) fn display_point_to_offset(&self, point: WrapDisplayPoint) -> usize {
        // Seek to wrap row `point.row`
        let mut cursor = self.lines.cursor::<Dimensions<WrapRows, BufferRows>>(&());
        cursor.seek(&WrapRows(point.row), Bias::Right);
        let Some(line) = cursor.item() else {
            return self.text.len();
        };
        let wrapped_row = cursor.start().0.0;
        let row = cursor.start().1.0;

        let line_start = self.text.line_start_offset(row);
        let local_row = point.row.saturating_sub(wrapped_row);
        if let Some(range) = line.wrapped_lines.get(local_row) {
            line_start + (range.start + point.column).min(range.end)
        } else {
            // If not found, return the end of the line.
            line_start + line.len()
        }
    }

    pub(crate) fn display_point_to_point(&self, point: WrapDisplayPoint) -> TreeSitterPoint {
        let offset = self.display_point_to_offset(point);
        self.text.offset_to_point(offset)
    }

    pub(crate) fn point_to_display_point(&self, point: TreeSitterPoint) -> WrapDisplayPoint {
        let offset = self.text.point_to_offset(point);
        self.offset_to_display_point(offset)
    }
}

/// Lines of a rope from a row on, with their start offsets and without their `\n`.
///
/// Walks the rope's chunks once, where looking up every line from the root would descend the
/// tree twice per line. A line within one chunk is borrowed.
struct LinesFrom<'a> {
    chunks: ropey::iter::Chunks<'a>,
    /// Unread text of the current chunk.
    rest: &'a str,
    /// Start of a line continued from earlier chunks.
    pending: Option<String>,
    offset: usize,
    done: bool,
}

impl<'a> LinesFrom<'a> {
    fn new(text: &'a Rope, row: usize) -> Self {
        let offset = text.line_start_offset(row);
        let (mut chunks, chunk_start) = text.chunks_at(offset);
        let rest = chunks
            .next()
            .map_or("", |chunk| &chunk[offset - chunk_start..]);
        Self {
            chunks,
            rest,
            pending: None,
            offset,
            done: false,
        }
    }
}

impl<'a> Iterator for LinesFrom<'a> {
    type Item = (usize, Cow<'a, str>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(newline) = self.rest.find('\n') {
                let piece = &self.rest[..newline];
                self.rest = &self.rest[newline + 1..];
                return Some(self.line(piece));
            }
            match self.chunks.next() {
                Some(chunk) => {
                    if !self.rest.is_empty() {
                        self.pending
                            .get_or_insert_with(String::new)
                            .push_str(self.rest);
                    }
                    self.rest = chunk;
                }
                // The text after the last `\n` is a line too, even when empty.
                None if !self.done => {
                    self.done = true;
                    let piece = std::mem::take(&mut self.rest);
                    return Some(self.line(piece));
                }
                None => return None,
            }
        }
    }
}

impl<'a> LinesFrom<'a> {
    fn line(&mut self, piece: &'a str) -> (usize, Cow<'a, str>) {
        let line = match self.pending.take() {
            Some(mut pending) => {
                pending.push_str(piece);
                Cow::Owned(pending)
            }
            None => Cow::Borrowed(piece),
        };
        let start = self.offset;
        self.offset += line.len() + 1;
        (start, line)
    }
}

/// A display point within the soft-wrapped text.
///
/// This represents a position in the text after soft-wrapping,
/// with an additional `local_row` field tracking the wrap line
/// within the original buffer line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WrapDisplayPoint {
    /// The 0-based soft wrapped row index in the text.
    pub row: usize,
    /// The 0-based row index in local line (include first line).
    ///
    /// This value only valid when return from [`TextWrapper::offset_to_display_point`], otherwise it will be ignored.
    pub local_row: usize,
    /// The 0-based column byte index in the display line (with soft wrap).
    pub column: usize,
}

impl WrapDisplayPoint {
    pub(crate) fn new(row: usize, local_row: usize, column: usize) -> Self {
        Self {
            row,
            local_row,
            column,
        }
    }
}

/// Where one arrow-key step goes in a paragraph laid out with bidi runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HorizontalStep {
    /// To this caret stop: an offset within the paragraph and its affinity.
    Stop(usize, bool),
    /// One grapheme forward or back in the text, into the neighbouring paragraph or along a
    /// row drawn left to right.
    Logical { forward: bool },
    /// Nowhere: the caret is at the edge it can not leave that way.
    Stay,
}

/// The layout info of a line with soft wrapped lines.
pub(crate) struct LineLayout {
    /// Total bytes length of this line.
    len: usize,
    /// The soft wrapped lines of this line (Include the first line).
    pub(crate) wrapped_lines: SmallVec<[InputLine; 1]>,
    /// Extra left offset applied to continuation wrapped lines, used to reserve the first line's
    /// indentation when [`WrappingIndent::Same`] is used.
    pub(crate) wrap_indent: Pixels,
    pub(crate) longest_width: Pixels,
    /// The edge this line's rows are aligned to.
    pub(crate) align: TextAlign,
    pub(crate) whitespace_indicators: Option<WhitespaceIndicators>,
    /// Whitespace indicators: (line_index, x_position, the tab's width, or `None` for a space)
    pub(crate) whitespace_chars: Vec<(usize, Pixels, Option<Pixels>)>,
    /// Whether any run of this line carries a background color, so [`Self::paint_background`]
    /// can skip the glyph walk for the common case of a line without highlights.
    has_background: bool,
    /// Whether the paragraph's base direction is right-to-left (first strong character,
    /// UAX #9 P2/P3). Such a line is aligned to the right edge, whatever the input's
    /// own alignment is.
    rtl: bool,
    /// The rows around `wrapped_lines` that were not shaped. Offsets and positions stay
    /// relative to the whole line.
    omitted: OmittedRows,
}

impl LineLayout {
    pub(crate) fn new() -> Self {
        Self {
            rtl: false,
            len: 0,
            longest_width: px(0.),
            align: TextAlign::Left,
            wrapped_lines: SmallVec::new(),
            wrap_indent: px(0.),
            whitespace_chars: Vec::new(),
            whitespace_indicators: None,
            has_background: false,
            omitted: OmittedRows::default(),
        }
    }

    /// Record the rows left out of a long line. Call after the rows are set.
    pub(crate) fn omitting(mut self, omitted: OmittedRows) -> Self {
        self.omitted = omitted;
        self.len += omitted.bytes_before + omitted.bytes_after;
        self
    }

    /// Whether some rows of this line were not laid out.
    pub(crate) fn is_partial(&self) -> bool {
        self.omitted != OmittedRows::default()
    }

    /// Whether the line offset `offset` is on a laid-out row.
    pub(crate) fn holds_offset(&self, offset: usize) -> bool {
        offset >= self.omitted.bytes_before
            && offset <= self.len.saturating_sub(self.omitted.bytes_after)
    }

    /// The offset in the line of the first laid-out byte.
    pub(crate) fn first_offset(&self) -> usize {
        self.omitted.bytes_before
    }

    /// Whether laid-out row `i` is the last row of the line.
    pub(crate) fn ends_line(&self, i: usize) -> bool {
        i + 1 == self.wrapped_lines.len() && self.omitted.rows_after == 0
    }

    /// Distance from the top of the line to the top of laid-out row `i`.
    pub(crate) fn row_top(&self, i: usize, line_height: Pixels) -> Pixels {
        (self.omitted.rows_before + i) * line_height
    }

    /// `pos` moved onto the nearest laid-out row, when it is over a row of this line
    /// that was left out. A pointer can be there while a drag scrolls the viewport.
    pub(crate) fn nearest_laid_out(
        &self,
        pos: Point<Pixels>,
        line_height: Pixels,
    ) -> Point<Pixels> {
        let height = self.size(line_height).height;
        if !self.is_partial() || pos.y < px(0.) || pos.y >= height {
            return pos;
        }
        let top = self.row_top(0, line_height);
        let last = self.row_top(self.wrapped_lines.len().saturating_sub(1), line_height);
        point(pos.x, pos.y.clamp(top, last))
    }

    /// Record whether any run of this line carries a background color.
    pub(crate) fn with_background(mut self, has_background: bool) -> Self {
        self.has_background = has_background;
        self
    }

    /// Mark the paragraph as right-to-left.
    pub(crate) fn rtl(mut self, rtl: bool) -> Self {
        self.rtl = rtl;
        self
    }

    /// Whether this paragraph's base direction is right-to-left.
    pub(crate) fn is_rtl(&self) -> bool {
        self.rtl
    }

    /// Whether any visual row of this paragraph was laid out by the bidi path.
    pub(crate) fn has_bidi(&self) -> bool {
        self.wrapped_lines.iter().any(InputLine::is_bidi)
    }

    /// Set the left offset reserved for continuation wrapped lines.
    pub(crate) fn wrap_indent(mut self, wrap_indent: Pixels) -> Self {
        self.wrap_indent = wrap_indent;
        self
    }

    /// The pixel indent applied to the given visual line, relative to the line's
    /// leading text. Only continuation lines (index > 0) are indented.
    #[inline]
    pub(crate) fn line_indent(&self, line_index: usize) -> Pixels {
        if line_index + self.omitted.rows_before == 0 {
            px(0.)
        } else {
            self.wrap_indent
        }
    }

    /// Where the given visual line starts, from the left of a text area
    /// `content_width` wide: its indent and its alignment.
    ///
    /// Each visual line is aligned on its own, by its own width, as it is
    /// painted, so the caret, a selection and a click land where it is drawn.
    pub(crate) fn row_x(&self, line_index: usize, content_width: Pixels) -> Pixels {
        let indent = self.line_indent(line_index);
        let width = self
            .wrapped_lines
            .get(line_index)
            .map_or(px(0.), |line| line.width);
        indent
            + match self.align {
                TextAlign::Left => px(0.),
                TextAlign::Center => (content_width - width).half().max(px(0.)),
                TextAlign::Right => (content_width - width).max(px(0.)),
            }
    }

    pub(crate) fn lines(mut self, wrapped_lines: SmallVec<[ShapedLine; 1]>) -> Self {
        self.set_wrapped_lines(wrapped_lines);
        self
    }

    pub(crate) fn set_wrapped_lines(&mut self, wrapped_lines: SmallVec<[ShapedLine; 1]>) {
        self.len = wrapped_lines.iter().map(|l| l.len).sum();
        let width = wrapped_lines
            .iter()
            .map(|l| l.width)
            .max()
            .unwrap_or_default();
        self.longest_width = width;
        self.wrapped_lines = wrapped_lines.into_iter().map(InputLine::from).collect();
    }

    pub(crate) fn inline_lines(mut self, lines: SmallVec<[InputLine; 1]>) -> Self {
        self.len = lines.iter().map(|line| line.len).sum();
        self.longest_width = lines
            .iter()
            .map(|line| line.width)
            .max()
            .unwrap_or_default();
        self.wrapped_lines = lines;
        self
    }

    pub(crate) fn with_whitespaces(mut self, indicators: Option<WhitespaceIndicators>) -> Self {
        self.whitespace_indicators = indicators;
        let Some(indicators) = self.whitespace_indicators.as_ref() else {
            return self;
        };

        let space_indicator_offset = indicators.space.width.half();

        for (line_index, wrapped_line) in self.wrapped_lines.iter().enumerate() {
            for (relative_offset, c) in wrapped_line.text.char_indices() {
                if matches!(c, ' ' | '\t') {
                    let is_tab = c == '\t';
                    let (start_x, end_x) = wrapped_line
                        .x_range_for_chars(relative_offset..relative_offset + c.len_utf8());
                    // Center the indicator in the actual character's space
                    let x_position = if c == ' ' {
                        (start_x + end_x).half() - space_indicator_offset
                    } else {
                        start_x
                    };

                    self.whitespace_chars.push((
                        line_index,
                        x_position,
                        is_tab.then_some(end_x - start_x),
                    ));
                }
            }
        }
        self
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Get the position (x, y) for the given index in this line layout.
    ///
    /// - The `offset` is a local byte index in this line layout.
    /// - When `line_end_affinity` is true, an offset at a soft wrap boundary is placed at
    ///   the end of the current visual line rather than the start of the next one.
    /// - The return value is relative to the top-left corner of this line layout, start from (0, 0)
    pub(crate) fn position_for_index(
        &self,
        offset: usize,
        last_layout: &LastLayout,
        line_end_affinity: bool,
    ) -> Option<Point<Pixels>> {
        let mut acc_len = self.omitted.bytes_before;
        let mut offset_y = self.row_top(0, last_layout.line_height);

        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let is_last = self.ends_line(i);

            let matches = if line.len == 0 {
                // Empty visual lines still own their boundary offset.
                offset == acc_len
            } else if is_last || line_end_affinity {
                // Inclusive: cursor can sit at end of this visual line.
                offset >= acc_len && offset <= acc_len + line.len
            } else {
                // Exclusive: boundary offset belongs to the next visual line.
                offset >= acc_len && offset < acc_len + line.len
            };

            if matches {
                let local = offset.saturating_sub(acc_len);
                // With affinity the caret hangs on the character before the offset: at a
                // wrapped row's end, or at a direction change inside a bidi row.
                let x = if line_end_affinity {
                    line.x_for_index_trailing(local)
                } else {
                    line.x_for_index(local)
                } + self.row_x(i, last_layout.content_width);
                return Some(point(x, offset_y));
            }

            // Always advance by actual line length. The last line gets +1 so the
            // cursor can be placed after the final character.
            acc_len += if is_last { line.len + 1 } else { line.len };
            offset_y += last_layout.line_height;
        }

        None
    }

    /// The top-left of the box an inline object over the local byte `range` is
    /// drawn in, relative to this line layout. On a bidi row this is the left
    /// edge of the object's rectangle; the caret position of its start would
    /// be its right edge in a right-to-left run (Quill patch).
    pub(crate) fn object_position(
        &self,
        range: Range<usize>,
        last_layout: &LastLayout,
    ) -> Option<Point<Pixels>> {
        let mut acc_len = self.omitted.bytes_before;
        let mut offset_y = self.row_top(0, last_layout.line_height);
        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let is_last = self.ends_line(i);
            let inside = range.start >= acc_len
                && (range.start < acc_len + line.len
                    || (is_last && range.start <= acc_len + line.len));
            if inside {
                let local = range.start - acc_len..(range.end - acc_len).min(line.len);
                let left = if line.is_bidi() {
                    line.range_rects(local.clone())
                        .into_iter()
                        .map(|(left, _)| left)
                        .reduce(|a, b| a.min(b))
                        .unwrap_or_else(|| line.x_for_index(local.start))
                } else {
                    line.x_for_index(local.start)
                };
                let x = left + self.row_x(i, last_layout.content_width);
                return Some(point(x, offset_y));
            }
            acc_len += if is_last { line.len + 1 } else { line.len };
            offset_y += last_layout.line_height;
        }
        None
    }

    /// One arrow-key step from the stop `(offset, trailing)` on screen, in a paragraph laid
    /// out with bidi runs: the next stop on the same row, else the facing edge of the
    /// neighbouring row the text flows to, the way the caret crosses a soft wrap in Qt.
    pub(crate) fn horizontal_step(
        &self,
        offset: usize,
        trailing: bool,
        left: bool,
    ) -> HorizontalStep {
        let Some((i, acc_len)) = self.row_of_stop(offset, trailing) else {
            return HorizontalStep::Stay;
        };
        let Some(row) = self.wrapped_lines.get(i) else {
            return HorizontalStep::Stay;
        };
        if !row.is_bidi() {
            // A row without bidi runs is drawn left to right.
            return HorizontalStep::Logical { forward: !left };
        }
        if let Some((ix, trailing)) = row.visual_step(offset - acc_len, trailing, left) {
            return HorizontalStep::Stop(ix + acc_len, trailing);
        }
        // At the row's visual edge. The key points forward in the text when it points the
        // way the paragraph reads.
        let forward = left == self.is_rtl();
        let neighbour = if forward {
            Some(i + 1).filter(|next| *next < self.wrapped_lines.len())
        } else {
            i.checked_sub(1)
        };
        let Some(next) = neighbour else {
            // The first or last laid-out row: only the logical end the key points at
            // flows on into the neighbouring paragraph.
            let at_end = if forward {
                offset == self.len()
            } else {
                offset == self.first_offset()
            };
            return if at_end {
                HorizontalStep::Logical { forward }
            } else {
                HorizontalStep::Stay
            };
        };
        let next_start = if forward {
            acc_len + row.len
        } else {
            acc_len - self.wrapped_lines.get(next).map_or(0, |row| row.len)
        };
        let Some(next_row) = self.wrapped_lines.get(next) else {
            return HorizontalStep::Stay;
        };
        // Enter the row at the edge facing the one the caret left.
        let edge = if left { px(f32::MAX) } else { px(f32::MIN) };
        let (ix, trailing) = next_row.closest_stop_for_x(edge);
        // The end of a row that is not the paragraph's last is the next row's start too;
        // the caret hangs on this row's last character.
        let trailing = trailing || (ix == next_row.len && !self.ends_line(next));
        HorizontalStep::Stop(next_start + ix, trailing)
    }

    /// The row a caret stop is drawn on, with the offset the row starts at.
    fn row_of_stop(&self, offset: usize, trailing: bool) -> Option<(usize, usize)> {
        let mut acc_len = self.omitted.bytes_before;
        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let is_last = self.ends_line(i);
            let inside = if trailing && offset > acc_len {
                offset <= acc_len + line.len
            } else {
                offset >= acc_len && (offset < acc_len + line.len || is_last)
            };
            if inside {
                return Some((i, acc_len));
            }
            acc_len += line.len;
        }
        None
    }

    /// Whether two caret stops are drawn on different rows.
    pub(crate) fn crosses_rows(&self, a: (usize, bool), b: (usize, bool)) -> bool {
        self.row_of_stop(a.0, a.1).map(|(i, _)| i) != self.row_of_stop(b.0, b.1).map(|(i, _)| i)
    }

    /// Steps over the characters between two stops: the character the caret passes going
    /// from `from` to `to`, both `(offset, trailing)` stops of this layout, with the
    /// offset it starts at.
    pub(crate) fn char_between_stops(
        &self,
        from: (usize, bool),
        to: (usize, bool),
    ) -> Option<(usize, char)> {
        let (i, acc_len) = self.row_of_stop(from.0, from.1)?;
        let line = self.wrapped_lines.get(i)?;
        let a = line.stop_x(from.0 - acc_len, from.1);
        let b = line.stop_x(to.0.checked_sub(acc_len)?, to.1);
        line.char_between(a, b)
            .map(|(offset, c)| (offset + acc_len, c))
    }

    /// Get the closest index for the given x in this line layout.
    ///
    /// This ignores y, so it only makes sense for a layout that is known to occupy a single
    /// visual line. Wrapped layouts must use [`Self::closest_index_for_position`], which also
    /// reports the caret affinity that a wrap boundary needs.
    pub(crate) fn closest_index_for_x(&self, x: Pixels, last_layout: &LastLayout) -> usize {
        let mut acc_len = self.omitted.bytes_before;
        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let x = x - self.row_x(i, last_layout.content_width);
            if x <= line.width {
                return acc_len + line.closest_index_for_x(x);
            }
            acc_len += line.len;
        }

        acc_len
    }

    /// Resolve `pos` to the wrapped sub-line under it.
    ///
    /// Returns the sub-line index, the byte offset that sub-line starts at within this line
    /// layout, and `pos.x` translated into that sub-line's own coordinate space.
    fn wrapped_line_at(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> Option<(usize, usize, Pixels)> {
        let mut offset = self.omitted.bytes_before;
        let mut line_top = self.row_top(0, last_layout.line_height);

        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let line_bottom = line_top + last_layout.line_height;
            if pos.y >= line_top && pos.y < line_bottom {
                return Some((i, offset, pos.x - self.row_x(i, last_layout.content_width)));
            }

            offset += line.len;
            line_top = line_bottom;
        }

        None
    }

    /// Get the index for the given position (x, y) in this line layout.
    ///
    /// The `pos` is relative to the top-left corner of this line layout, start from (0, 0).
    ///
    /// Returns a local byte index in this line layout (start from 0) together with the caret
    /// affinity to use for it: `true` when the index landed on the wrap boundary of a non-final
    /// sub-line. That boundary offset is shared by the end of one visual line and the start of
    /// the next, so the affinity is what tells [`Self::position_for_index`] which of the two the
    /// caret belongs to. Without it a click past the last glyph of a wrapped line would put a
    /// visible caret on the following line.
    pub(crate) fn closest_index_for_position(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> Option<(usize, bool)> {
        let (i, offset, x) = self.wrapped_line_at(pos, last_layout)?;
        let line = &self.wrapped_lines[i];
        let (ix, trailing) = line.closest_stop_for_x(x);
        // The same flag serves a bidi direction change: the caret hangs on the character
        // before the offset, at the end of a wrapped row or on the near side of a run.
        let line_end_affinity = (!self.ends_line(i) && ix == line.len) || trailing;

        Some((offset + ix, line_end_affinity))
    }

    /// How many columns the given position sits past the end of the line under it.
    ///
    /// Past the end of a line there is no glyph to hit-test against, so a position out
    /// there resolves to the line end and loses how far right it really was. The extra
    /// distance is reported here in whole spaces, letting a columnar selection keep its
    /// width over a short row. Only the final visual line of a wrapped layout has that
    /// trailing space; a continuation line ends at a wrap boundary, where the next glyph
    /// merely lives on the following row.
    ///
    /// The `pos` is relative to the top-left corner of this line layout, start from (0, 0).
    pub(crate) fn columns_past_line_end(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> usize {
        let Some((i, _, x)) = self.wrapped_line_at(pos, last_layout) else {
            return 0;
        };

        if !self.ends_line(i) || last_layout.space_width <= px(0.) {
            return 0;
        }

        let past_end = x - self.wrapped_lines[i].width;
        if past_end <= px(0.) {
            return 0;
        }

        (past_end / last_layout.space_width).round() as usize
    }

    pub(crate) fn index_for_position(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> Option<usize> {
        let (i, offset, x) = self.wrapped_line_at(pos, last_layout)?;

        Some(offset + self.wrapped_lines[i].index_for_x(x)?)
    }

    pub(crate) fn size(&self, line_height: Pixels) -> Size<Pixels> {
        let width = self
            .wrapped_lines
            .iter()
            .enumerate()
            .map(|(ix, line)| line.width + self.line_indent(ix))
            .max()
            .unwrap_or(self.longest_width);
        size(width, self.row_count() * line_height)
    }

    /// How many rows the line wraps into, laid out or not.
    pub(crate) fn row_count(&self) -> usize {
        self.omitted.rows_before + self.wrapped_lines.len() + self.omitted.rows_after
    }

    /// Paint only the glyph background quads of this line.
    ///
    /// gpui's [`ShapedLine::paint`] does not draw backgrounds, so every line painted with
    /// [`Self::paint`] needs this called first, with the same origin and content width.
    pub(crate) fn paint_background(
        &self,
        pos: Point<Pixels>,
        line_height: Pixels,
        content_width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Painting a background walks every glyph and pushes a scene layer, so skip the
        // whole pass for lines that have no background color to paint.
        if !self.has_background {
            return;
        }

        for (ix, line) in self.wrapped_lines.iter().enumerate() {
            _ = line.paint_background(
                pos + point(self.row_x(ix, content_width), self.row_top(ix, line_height)),
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }

    pub(crate) fn paint(
        &self,
        pos: Point<Pixels>,
        line_height: Pixels,
        content_width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (ix, line) in self.wrapped_lines.iter().enumerate() {
            _ = line.paint(
                pos + point(self.row_x(ix, content_width), self.row_top(ix, line_height)),
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        // Paint whitespace indicators
        if let Some(indicators) = self.whitespace_indicators.as_ref() {
            for (line_index, x_position, tab_width) in &self.whitespace_chars {
                let origin = point(
                    pos.x + *x_position + self.row_x(*line_index, content_width),
                    pos.y + self.row_top(*line_index, line_height),
                );

                match tab_width {
                    Some(tab_width) => {
                        let tab_cell =
                            ContentMask::rect(Bounds::new(origin, size(*tab_width, line_height)));
                        window.with_content_mask(Some(tab_cell), |window| {
                            _ = indicators.tab.paint(
                                origin,
                                line_height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        });
                    }
                    None => {
                        _ = indicators.space.paint(
                            origin,
                            line_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::row_wrap::tests::measured_wrap_boundaries;
    use super::*;
    use std::rc::Rc;

    #[cfg(target_os = "linux")]
    use gpui::TestAppContext;
    use gpui::{Boundary, FontFeatures, FontStyle, FontWeight, px};
    use unicode_segmentation::UnicodeSegmentation as _;

    #[cfg(target_os = "linux")]
    fn shaped_width(text: &str, font: &Font, font_size: Pixels, cx: &App) -> Pixels {
        gpui::WindowTextSystem::new(cx.text_system().clone())
            .layout_line(
                text,
                font_size,
                &[gpui::TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width
    }

    // Linux exposes its native text engine without creating a desktop window.
    // macOS platform creation requires the main thread, and Windows headless
    // mode uses NoopTextSystem rather than native shaping.
    #[cfg(target_os = "linux")]
    fn shaping_test_context() -> TestAppContext {
        let platform = gpui_platform::current_platform(true);
        TestAppContext::build_with_text_system(
            gpui::TestDispatcher::new(0),
            None,
            platform.text_system(),
        )
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn production_wrap_keeps_shaped_cjk_latin_boundary_during_edits() {
        let cx = shaping_test_context();
        cx.update(|cx| {
            let font = test_font();
            let font_size = px(14.);
            let prefix = "abcd的";
            let width = shaped_width(prefix, &font, font_size, cx);
            assert!(shaped_width("abcd的s", &font, font_size, cx) > width);
            let mut wrapper = TextWrapper::new(font.clone(), font_size, Some(width));
            let mut previous = Rope::new();

            for value in ["abcd的", "abcd的s", "abcd的ss", "abcd的s", "abcd的"] {
                let text = Rope::from(value);
                let start = previous.len().min(text.len());
                let inserted = Rope::from(text.slice(start..).to_string());
                wrapper.update(&text, &(start..previous.len()), &inserted, cx);
                let expected = if value.ends_with('s') {
                    vec![0..prefix.len(), prefix.len()..value.len()]
                } else {
                    vec![0..prefix.len()]
                };
                assert_eq!(wrapper.line(0).unwrap().wrapped_lines.as_slice(), expected);
                for range in &wrapper.line(0).unwrap().wrapped_lines {
                    assert!(shaped_width(&value[range.clone()], &font, font_size, cx) <= width);
                }
                assert_eq!(
                    wrapper.offset_to_display_point(value.len()).row,
                    usize::from(value.ends_with('s'))
                );
                previous = text;
            }
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn production_wrap_preserves_words_and_complete_graphemes() {
        let cx = shaping_test_context();
        cx.update(|cx| {
            let font = test_font();
            let font_size = px(14.);
            for (value, prefix) in [("hello world", "hello "), ("a👩‍💻b", "a👩‍💻")] {
                // Either complete row must fit even when the native font makes
                // the second word wider than the first word and its space.
                let width = shaped_width(prefix, &font, font_size, cx).max(shaped_width(
                    &value[prefix.len()..],
                    &font,
                    font_size,
                    cx,
                ));
                assert!(shaped_width(value, &font, font_size, cx) > width);
                let text = Rope::from(value);
                let mut wrapper = TextWrapper::new(font.clone(), font_size, Some(width));
                wrapper.update(&text, &(0..0), &text, cx);
                assert_eq!(
                    wrapper.line(0).unwrap().wrapped_lines.as_slice(),
                    [0..prefix.len(), prefix.len()..value.len()]
                );
                for range in &wrapper.line(0).unwrap().wrapped_lines {
                    assert!(shaped_width(&value[range.clone()], &font, font_size, cx) <= width);
                }
            }
        });
    }

    #[test]
    fn measured_wrap_keeps_cjk_latin_boundary_stable_during_edits() {
        let measure = |text: &str| {
            px(text
                .chars()
                .map(|c| if c.is_ascii() { 1. } else { 2. })
                .sum())
        };
        let mut wrapper = TextWrapper::new(gpui::font("Arial"), px(14.), Some(px(6.)));
        let mut previous = Rope::new();
        for value in ["abcd的", "abcd的s", "abcd的ss", "abcd的s", "abcd的"] {
            let text = Rope::from(value);
            let start = previous.len().min(text.len());
            let inserted = Rope::from(text.slice(start..).to_string());
            wrapper._update(
                &text,
                &(start..previous.len()),
                &inserted,
                &mut |line, width, _, _| {
                    measured_wrap_boundaries(line, width, WrappingIndent::None, measure)
                },
            );
            let expected = if value.ends_with('s') {
                vec![0..7, 7..value.len()]
            } else {
                vec![0..7]
            };
            assert_eq!(wrapper.line(0).unwrap().wrapped_lines.as_slice(), expected);
            let cursor = wrapper.offset_to_display_point(value.len());
            assert_eq!(cursor.row, usize::from(value.ends_with('s')));
            previous = text;
        }
    }

    #[test]
    fn measured_wrap_preserves_words_graphemes_and_indentation() {
        let wrap = |text: &str, width, indent| {
            measured_wrap_boundaries(text, px(width), indent, |s| {
                px(s.graphemes(true).count() as f32)
            })
            .into_iter()
            .map(|b| b.ix)
            .collect::<Vec<_>>()
        };
        assert_eq!(wrap("hello world", 8., WrappingIndent::None), vec![6]);
        assert_eq!(wrap("a👩‍💻b", 2., WrappingIndent::None), vec!["a👩‍💻".len()]);
        assert_eq!(wrap("  abcdefgh", 5., WrappingIndent::Same), vec![5, 8]);
        assert_eq!(wrap("  abcdefgh", 5., WrappingIndent::None), vec![2, 7]);
        assert!(wrap("", 0., WrappingIndent::None).is_empty());
        assert_eq!(wrap("abc", 0., WrappingIndent::None), vec![1, 2]);
        // Closing punctuation stays with the preceding Chinese character.
        assert_eq!(wrap("你好，世界", 2., WrappingIndent::None), vec![3, 9]);
    }

    #[test]
    fn rope_lines_walk_matches_line_lookups() {
        let long = "x".repeat(5000);
        let texts = [
            String::new(),
            "\n".into(),
            "a\n\nb".into(),
            "Hello, 世界!\r\nsecond\nthird\n".into(),
            format!("{long}\n{long}é{long}\n\n中{long}"),
            format!("{long}\n").repeat(40),
        ];
        for text in texts {
            let rope = Rope::from(text.as_str());
            for row in 0..rope.lines_len() {
                let walked: Vec<(usize, String)> = LinesFrom::new(&rope, row)
                    .map(|(start, line)| (start, line.into_owned()))
                    .collect();
                let looked_up: Vec<(usize, String)> = (row..rope.lines_len())
                    .map(|row| {
                        (
                            rope.line_start_offset(row),
                            rope.slice_line(row).to_string(),
                        )
                    })
                    .collect();
                assert_eq!(walked, looked_up, "{text:?} from row {row}");
            }
        }
    }

    #[test]
    fn test_update() {
        let font = gpui::Font {
            family: "Arial".into(),
            weight: FontWeight::default(),
            style: FontStyle::Normal,
            features: FontFeatures::default(),
            fallbacks: None,
        };

        let mut wrapper = TextWrapper::new(font, px(14.), None);
        let mut text = Rope::from(
            "Hello, 世界!\r\nThis is second line.\nThis is third line.\n这里是第 4 行。",
        );

        fn fake_wrap_line(
            _line: &str,
            _wrap_width: Pixels,
            _: usize,
            _: Option<&Resume>,
        ) -> Vec<Boundary> {
            vec![]
        }

        #[track_caller]
        fn assert_wrapper_lines(text: &Rope, wrapper: &TextWrapper, expected_lines: &[&[&str]]) {
            let mut actual_lines = vec![];
            let mut offset = 0;
            for line in wrapper.iter_lines() {
                actual_lines.push(
                    line.wrapped_lines
                        .iter()
                        .map(|range| text.slice(offset + range.start..offset + range.end))
                        .collect::<Vec<_>>(),
                );
                // +1 \n
                offset += line.len() + 1;
            }
            assert_eq!(actual_lines, expected_lines);
        }

        wrapper._update(&text, &(0..text.len()), &text, &mut fake_wrap_line);
        assert_eq!(wrapper.lines_count(), 4);
        assert_wrapper_lines(
            &text,
            &wrapper,
            &[
                &["Hello, 世界!\r"],
                &["This is second line."],
                &["This is third line."],
                &["这里是第 4 行。"],
            ],
        );

        // Add a new text to end
        let range = text.len()..text.len();
        let new_text = "New text";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &Rope::from(new_text), &mut fake_wrap_line);
        assert_eq!(
            text.to_string(),
            "Hello, 世界!\r\nThis is second line.\nThis is third line.\n这里是第 4 行。New text"
        );
        assert_eq!(wrapper.lines_count(), 4);
        assert_eq!(wrapper.lines_count(), 4);
        assert_wrapper_lines(
            &text,
            &wrapper,
            &[
                &["Hello, 世界!\r"],
                &["This is second line."],
                &["This is third line."],
                &["这里是第 4 行。New text"],
            ],
        );

        // Replace first line `Hello` to `AAA`
        let range = 0..5;
        let new_text = "AAA";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &Rope::from(new_text), &mut fake_wrap_line);
        assert_eq!(
            text.to_string(),
            "AAA, 世界!\r\nThis is second line.\nThis is third line.\n这里是第 4 行。New text"
        );
        assert_eq!(wrapper.lines_count(), 4);
        assert_wrapper_lines(
            &text,
            &wrapper,
            &[
                &["AAA, 世界!\r"],
                &["This is second line."],
                &["This is third line."],
                &["这里是第 4 行。New text"],
            ],
        );

        // Remove the second line
        let start_offset = text.line_start_offset(1);
        let end_offset = text.line_end_offset(1);
        let range = start_offset..end_offset + 1;
        text.replace(range.clone(), "");
        wrapper._update(&text, &range, &Rope::from(""), &mut fake_wrap_line);
        assert_eq!(
            text.to_string(),
            "AAA, 世界!\r\nThis is third line.\n这里是第 4 行。New text"
        );
        assert_eq!(wrapper.lines_count(), 3);
        assert_wrapper_lines(
            &text,
            &wrapper,
            &[
                &["AAA, 世界!\r"],
                &["This is third line."],
                &["这里是第 4 行。New text"],
            ],
        );

        // Replace the first 2 lines to "This is a new line."
        let range = text.line_start_offset(0)..text.line_end_offset(1) + 1;
        let new_text = "This is a new line.\nThis is new line 2.\n";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &Rope::from(new_text), &mut fake_wrap_line);
        assert_eq!(
            text.to_string(),
            "This is a new line.\nThis is new line 2.\n这里是第 4 行。New text"
        );
        assert_eq!(wrapper.lines_count(), 3);
        assert_wrapper_lines(
            &text,
            &wrapper,
            &[
                &["This is a new line."],
                &["This is new line 2."],
                &["这里是第 4 行。New text"],
            ],
        );

        // Add a new line at the end
        let range = text.len()..text.len();
        let new_text = "\nThis is a new line at the end.";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &Rope::from(new_text), &mut fake_wrap_line);
        assert_eq!(
            text.to_string(),
            "This is a new line.\nThis is new line 2.\n这里是第 4 行。New text\nThis is a new line at the end."
        );
        assert_eq!(wrapper.lines_count(), 4);
        assert_wrapper_lines(
            &text,
            &wrapper,
            &[
                &["This is a new line."],
                &["This is new line 2."],
                &["这里是第 4 行。New text"],
                &["This is a new line at the end."],
            ],
        );

        // Add a new line at the beginning
        let range = 0..0;
        let new_text = "This is a new line at the beginning.\n";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &Rope::from(new_text), &mut fake_wrap_line);
        assert_eq!(
            text.to_string(),
            "This is a new line at the beginning.\nThis is a new line.\nThis is new line 2.\n这里是第 4 行。New text\nThis is a new line at the end."
        );
        assert_eq!(wrapper.lines_count(), 5);
        assert_wrapper_lines(
            &text,
            &wrapper,
            &[
                &["This is a new line at the beginning."],
                &["This is a new line."],
                &["This is new line 2."],
                &["这里是第 4 行。New text"],
                &["This is a new line at the end."],
            ],
        );

        // Remove all to at least one line in `lines`.
        let range = 0..text.len();
        let new_text = "";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &Rope::from(new_text), &mut fake_wrap_line);
        assert_eq!(text.to_string(), "");
        assert_eq!(wrapper.lines_count(), 1);
        assert_eq!(wrapper.line(0).unwrap().wrapped_lines.as_slice(), [0..0]);

        // Test update_all
        let range = 0..text.len();
        let new_text = "This is a full text.\nThis is a second line.";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &text, &mut fake_wrap_line);
        assert_eq!(
            text.to_string(),
            "This is a full text.\nThis is a second line."
        );
        assert_eq!(wrapper.lines_count(), 2);
    }

    fn test_font() -> gpui::Font {
        gpui::Font {
            family: "Arial".into(),
            weight: FontWeight::default(),
            style: FontStyle::Normal,
            features: FontFeatures::default(),
            fallbacks: None,
        }
    }

    /// Font spans move over edits by the same rule as the decorations they come from.
    #[test]
    fn font_spans_follow_edits_like_decorations() {
        let bold = |range: Range<usize>| FontSpan {
            range,
            weight: Some(FontWeight::BOLD),
            style: None,
        };
        let mut wrapper = TextWrapper::new(test_font(), px(14.), Some(px(100.)));
        wrapper.font_spans = Rc::from([bold(2..6), bold(10..12)]);
        // Typing at a span's edge leaves it as it is; typing inside widens it.
        wrapper.adjust_font_spans(&(2..2), 3);
        wrapper.adjust_font_spans(&(8..8), 1);
        assert_eq!(&*wrapper.font_spans, &[bold(5..10), bold(14..16)]);
        // A span whose text is deleted is dropped; one deleted in part shrinks.
        wrapper.adjust_font_spans(&(4..15), 0);
        assert_eq!(&*wrapper.font_spans, &[bold(4..5)]);
    }

    /// The longest-row summary stays exact when the previously-longest line is shrunk.
    #[test]
    fn test_longest_row_after_shrink() {
        let mut wrapper = TextWrapper::new(test_font(), px(14.), None);
        let mut text = Rope::from("aa\nthis is the longest line\nbb");
        wrapper._update(&text, &(0..text.len()), &text, &mut |_, _, _, _| vec![]);
        assert_eq!(wrapper.longest_row(), 1);

        // Shrink line 1 so line 2-equivalent isn't longest.
        // Make line 0 the longest now.
        let start = text.line_start_offset(0);
        let end = text.line_end_offset(0);
        let range = start..end;
        let new_text = "a very very long first line now";
        text.replace(range.clone(), new_text);
        wrapper._update(
            &text,
            &range,
            &Rope::from(new_text),
            &mut |_, _, _, _| vec![],
        );
        assert_eq!(wrapper.longest_row(), 0);
    }

    /// Editing the last line and deleting everything must keep the tree consistent.
    #[test]
    fn test_edit_last_line_and_full_delete() {
        let mut wrapper = TextWrapper::new(test_font(), px(14.), None);
        let mut text = Rope::from("one\ntwo\nthree");
        wrapper._update(&text, &(0..text.len()), &text, &mut |_, _, _, _| vec![]);
        assert_eq!(wrapper.lines_count(), 3);

        // Replace the last line only.
        let start = text.line_start_offset(2);
        let range = start..text.len();
        let new_text = "THREE EDITED";
        text.replace(range.clone(), new_text);
        wrapper._update(
            &text,
            &range,
            &Rope::from(new_text),
            &mut |_, _, _, _| vec![],
        );
        assert_eq!(wrapper.lines_count(), 3);
        assert_eq!(wrapper.line(2).unwrap().len(), "THREE EDITED".len());

        // Delete everything.
        let range = 0..text.len();
        text.replace(range.clone(), "");
        wrapper._update(&text, &range, &Rope::from(""), &mut |_, _, _, _| vec![]);
        assert_eq!(wrapper.lines_count(), 1);
        assert_eq!(wrapper.len(), 1);
        assert_eq!(wrapper.line(0).unwrap().wrapped_lines.as_slice(), [0..0]);
    }

    #[test]
    fn test_wrap_row_buffer_line_boundaries() {
        let mut wrapper = TextWrapper::new(test_font(), px(14.), None);
        wrapper.text = Rope::from("aa\nbbbb\nc");
        wrapper.lines = SumTree::from_iter(
            vec![
                LineItem {
                    len: 2,
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..2],
                },
                LineItem {
                    len: 4,
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..2, 2..4],
                },
                LineItem {
                    len: 1,
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..1],
                },
            ],
            &(),
        );

        assert_eq!(wrapper.lines_count(), 3);
        assert_eq!(wrapper.len(), 4);

        assert_eq!(wrapper.buffer_line_to_first_wrap_row(0), 0);
        assert_eq!(wrapper.buffer_line_to_first_wrap_row(1), 1);
        assert_eq!(wrapper.buffer_line_to_first_wrap_row(2), 3);
        assert_eq!(wrapper.buffer_line_to_first_wrap_row(3), 4);

        assert_eq!(wrapper.buffer_line_to_wrap_row_range(0), 0..1);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(1), 1..3);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(2), 3..4);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(3), 4..4);

        assert_eq!(wrapper.wrap_row_to_buffer_line(0), 0);
        assert_eq!(wrapper.wrap_row_to_buffer_line(1), 1);
        assert_eq!(wrapper.wrap_row_to_buffer_line(2), 1);
        assert_eq!(wrapper.wrap_row_to_buffer_line(3), 2);
        assert_eq!(wrapper.wrap_row_to_buffer_line(4), 2);
    }

    #[test]
    fn test_wrap_row_queries_after_incremental_splice() {
        let mut wrapper = TextWrapper::new(test_font(), px(14.), Some(px(10.)));
        let mut text = Rope::from("aa\nbbbb\nc");
        let mut fake_wrap_line = |line: &str, _wrap_width: Pixels, _: usize, _: Option<&Resume>| {
            if line.len() > 2 {
                vec![Boundary {
                    ix: 2,
                    next_indent: 0,
                }]
            } else {
                vec![]
            }
        };

        wrapper._update(&text, &(0..text.len()), &text, &mut fake_wrap_line);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(0), 0..1);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(1), 1..3);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(2), 3..4);

        let range = text.line_start_offset(1)..text.line_end_offset(1);
        let new_text = "dd\neeee";
        text.replace(range.clone(), new_text);
        wrapper._update(&text, &range, &Rope::from(new_text), &mut fake_wrap_line);

        assert_eq!(wrapper.lines_count(), 4);
        assert_eq!(wrapper.len(), 5);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(0), 0..1);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(1), 1..2);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(2), 2..4);
        assert_eq!(wrapper.buffer_line_to_wrap_row_range(3), 4..5);
        assert_eq!(wrapper.wrap_row_to_buffer_line(0), 0);
        assert_eq!(wrapper.wrap_row_to_buffer_line(1), 1);
        assert_eq!(wrapper.wrap_row_to_buffer_line(2), 2);
        assert_eq!(wrapper.wrap_row_to_buffer_line(3), 2);
        assert_eq!(wrapper.wrap_row_to_buffer_line(4), 3);
    }

    #[test]
    fn test_line_layout() {
        let mut line_layout = LineLayout::new();

        let line1 = ShapedLine::default().with_len(100);
        let line2 = ShapedLine::default().with_len(50);
        let wrapped_lines = smallvec::smallvec![line1, line2];
        line_layout.set_wrapped_lines(wrapped_lines);
        assert_eq!(line_layout.len(), 150);
        assert_eq!(line_layout.wrapped_lines.len(), 2);
    }

    /// A layout context whose only load-bearing field is the line height.
    fn test_last_layout(line_height: Pixels) -> LastLayout {
        LastLayout {
            visible_range: 0..1,
            visible_buffer_lines: vec![0],
            visible_line_byte_offsets: vec![0],
            visible_top: px(0.),
            anchor_display_row: 0,
            visible_range_offset: 0..0,
            lines: Rc::new(vec![]),
            line_height,
            wrap_width: None,
            wrapping_indent: WrappingIndent::default(),
            line_number_width: px(0.),
            gutter_gap: px(0.),
            gutter_icon_width: px(0.),
            gutter_decorations_width: px(0.),
            ghost_lines: None,
            spacer_rows: Vec::new(),
            gutter_side: crate::Side::Left,
            gutter_order: crate::input::GutterColumn::DEFAULT_ORDER,
            text_origin_x: px(0.),
            gutter_origin_x: px(0.),
            text_width: px(0.),
            space_width: px(0.),
            cursor_bounds: None,
            text_align: TextAlign::Left,
            content_width: px(0.),
        }
    }

    #[test]
    fn test_position_for_index_prefers_first_leading_empty_visual_line() {
        let mut line_layout = LineLayout::new();
        line_layout.set_wrapped_lines(smallvec::smallvec![
            ShapedLine::default(),
            ShapedLine::default(),
            ShapedLine::default().with_len(3),
        ]);

        assert_eq!(
            line_layout.position_for_index(0, &test_last_layout(px(20.)), false),
            Some(point(px(0.), px(0.)))
        );
    }

    #[test]
    fn clicking_past_a_wrapped_row_keeps_the_caret_on_that_row() {
        // One buffer line wrapped into two visual rows, splitting at byte 10.
        let mut line_layout = LineLayout::new();
        line_layout.set_wrapped_lines(smallvec::smallvec![
            ShapedLine::default().with_len(10),
            ShapedLine::default().with_len(5),
        ]);
        let last_layout = test_last_layout(px(20.));

        // Clicking past the last glyph of the first row resolves to the wrap boundary, which is
        // also the first offset of the second row -- hence the affinity.
        let (ix, line_end_affinity) = line_layout
            .closest_index_for_position(point(px(999.), px(5.)), &last_layout)
            .unwrap();
        assert_eq!(ix, 10);
        assert!(line_end_affinity);

        // Carrying that affinity is what keeps the caret on the row that was clicked; dropping it
        // is the bug -- the caret shows up one row below the pointer.
        assert_eq!(
            line_layout
                .position_for_index(ix, &last_layout, line_end_affinity)
                .map(|pos| pos.y),
            Some(px(0.))
        );
        assert_eq!(
            line_layout
                .position_for_index(ix, &last_layout, false)
                .map(|pos| pos.y),
            Some(px(20.))
        );

        // The final row owns the end of the line outright, so there is nothing to disambiguate.
        let (ix, line_end_affinity) = line_layout
            .closest_index_for_position(point(px(999.), px(25.)), &last_layout)
            .unwrap();
        assert_eq!(ix, 15);
        assert!(!line_end_affinity);
    }

    #[test]
    fn a_wrap_boundary_offset_resolves_to_the_row_the_caret_is_drawn_on() {
        let mut wrapper = TextWrapper::new(test_font(), px(14.), None);
        wrapper.text = Rope::from("first line\nthis one wraps");
        wrapper.lines = SumTree::from_iter(
            vec![
                LineItem {
                    len: Rope::from("first line").len(),
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..10],
                },
                LineItem {
                    len: Rope::from("this one wraps").len(),
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..9, 9..14],
                },
            ],
            &(),
        );

        // Offset 20 is the wrap boundary of the second buffer line: 11 (line start) + 9.
        // It is the last offset of wrap row 1 and the first of wrap row 2 at the same time, so
        // only the affinity can say which row a vertical move should step away from.
        assert_eq!(
            wrapper.offset_to_display_point_with_affinity(20, true),
            WrapDisplayPoint::new(1, 0, 9)
        );
        assert_eq!(
            wrapper.offset_to_display_point_with_affinity(20, false),
            WrapDisplayPoint::new(2, 1, 0)
        );
        assert_eq!(
            wrapper.offset_to_display_point(20),
            wrapper.offset_to_display_point_with_affinity(20, false)
        );

        // An offset that is not on a boundary is unaffected either way.
        for line_end_affinity in [false, true] {
            assert_eq!(
                wrapper.offset_to_display_point_with_affinity(23, line_end_affinity),
                WrapDisplayPoint::new(2, 1, 3)
            );
        }
    }

    #[test]
    fn test_offset_to_display_point() {
        let font = gpui::Font {
            family: "Arial".into(),
            weight: FontWeight::default(),
            style: FontStyle::Normal,
            features: FontFeatures::default(),
            fallbacks: None,
        };

        let mut wrapper = TextWrapper::new(font, px(14.), None);
        wrapper.text = Rope::from(
            "Hello, 世界!\r\nThis is second line.\nThis is third line.\n这里是第 4 行。",
        );
        wrapper.lines = SumTree::from_iter(
            vec![
                // range: 0..15
                LineItem {
                    len: Rope::from("Hello, 世界!\r").len(),
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..15],
                },
                // range: 16..36
                LineItem {
                    len: Rope::from("This is second line.\n").len(),
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..10, 10..20],
                },
                // range: 37..56
                LineItem {
                    len: Rope::from("This is third line.\n").len(),
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..9, 9..15, 15..20],
                },
                // range: 57..79
                LineItem {
                    len: Rope::from("这里是第 4 行。").len(),
                    indent: 0,
                    wrapped_lines: smallvec::smallvec![0..22],
                },
            ],
            &(),
        );

        assert_eq!(
            wrapper.offset_to_display_point(12),
            WrapDisplayPoint::new(0, 0, 12)
        );
        assert_eq!(
            wrapper.offset_to_display_point(15),
            WrapDisplayPoint::new(0, 0, 15)
        );

        assert_eq!(
            wrapper.offset_to_display_point(16),
            WrapDisplayPoint::new(1, 0, 0)
        );
        assert_eq!(
            wrapper.offset_to_display_point(21),
            WrapDisplayPoint::new(1, 0, 5)
        );
        assert_eq!(
            wrapper.offset_to_display_point(27),
            WrapDisplayPoint::new(2, 1, 1)
        );
        assert_eq!(
            wrapper.offset_to_display_point(37),
            WrapDisplayPoint::new(3, 0, 0)
        );
        assert_eq!(
            wrapper.offset_to_display_point(54),
            WrapDisplayPoint::new(5, 2, 2)
        );
        assert_eq!(
            wrapper.offset_to_display_point(59),
            WrapDisplayPoint::new(6, 0, 2)
        );

        assert_eq!(
            wrapper.display_point_to_offset(WrapDisplayPoint::new(6, 0, 2)),
            59
        );
        assert_eq!(
            wrapper.display_point_to_offset(WrapDisplayPoint::new(5, 2, 2)),
            54
        );
        assert_eq!(
            wrapper.display_point_to_offset(WrapDisplayPoint::new(3, 0, 0)),
            37
        );
        assert_eq!(
            wrapper.display_point_to_offset(WrapDisplayPoint::new(2, 1, 1)),
            27
        );
        assert_eq!(
            wrapper.display_point_to_offset(WrapDisplayPoint::new(1, 0, 5)),
            21
        );
        assert_eq!(
            wrapper.display_point_to_offset(WrapDisplayPoint::new(1, 0, 0)),
            16
        );
        assert_eq!(
            wrapper.display_point_to_offset(WrapDisplayPoint::new(0, 0, 15)),
            15
        );
    }

    #[test]
    fn test_wrapping_indent_same_keeps_indent_reserved() {
        let mut wrapper = TextWrapper::new(test_font(), px(14.0), Some(px(10.)));
        wrapper.wrapping_indent = WrappingIndent::Same;
        let text = Rope::from("  abcdefghijklmnopqrstuv");
        let mut fake_wrap_line = |line: &str, _wrap_width: Pixels, _: usize, _: Option<&Resume>| {
            if line.starts_with(' ') {
                vec![Boundary {
                    ix: 5,
                    next_indent: 2,
                }]
            } else {
                let mut boundaries = vec![];
                let mut i = 8;
                while i < line.len() {
                    boundaries.push(Boundary {
                        ix: i,
                        next_indent: 0,
                    });
                    i += 8;
                }
                boundaries
            }
        };

        wrapper._update(&text, &(0..text.len()), &text, &mut fake_wrap_line);

        let line = wrapper.line(0).unwrap();
        assert_eq!(line.indent, 2);
        assert_eq!(line.wrapped_lines.as_slice(), [0..5, 5..24]);
    }

    #[test]
    fn test_wrapping_indent_none_continuation_lines_wrapped_at_full_width() {
        let mut wrapper = TextWrapper::new(test_font(), px(14.0), Some(px(10.)));
        wrapper.wrapping_indent = WrappingIndent::None;
        let text = Rope::from("  abcdefghijklmnopqrstuv");

        wrapper._update(&text, &(0..text.len()), &text, &mut |line, width, _, _| {
            measured_wrap_boundaries(line, width, WrappingIndent::None, |s| px(s.len() as f32))
        });

        let line = wrapper.line(0).unwrap();
        assert_eq!(line.indent, 0);
        assert_eq!(line.wrapped_lines.as_slice(), [0..2, 2..12, 12..22, 22..24]);
    }

    #[test]
    fn a_right_aligned_paragraph_aligns_each_row_by_its_own_width() {
        let row = |text: &str, width: f32| {
            let mut row = InputLine::from(ShapedLine::default());
            row.text = text.to_owned().into();
            row.width = px(width);
            row
        };
        let mut arabic = LineLayout::new()
            .inline_lines(smallvec::smallvec![row("١٢ مرحبا", 60.), row("hello", 40.)]);
        arabic.align = TextAlign::Right;
        assert_eq!(arabic.row_x(0, px(100.)), px(40.));
        assert_eq!(arabic.row_x(1, px(100.)), px(60.));
    }

    #[test]
    fn test_wrap_indent_offsets_continuation_lines() {
        let mut line_layout = LineLayout::new();
        line_layout.set_wrapped_lines(smallvec::smallvec![
            ShapedLine::default().with_len(5),
            ShapedLine::default().with_len(10),
        ]);

        line_layout = line_layout.wrap_indent(px(20.0));

        let last_layout = LastLayout {
            visible_range: 0..1,
            visible_buffer_lines: vec![0],
            visible_line_byte_offsets: vec![0],
            visible_top: px(0.),
            anchor_display_row: 0,
            visible_range_offset: 0..0,
            lines: Rc::new(vec![]),
            line_height: px(20.0),
            wrap_width: Some(px(10.)),
            wrapping_indent: WrappingIndent::Same,
            line_number_width: px(0.),
            gutter_gap: px(0.),
            gutter_icon_width: px(0.),
            gutter_decorations_width: px(0.),
            ghost_lines: None,
            spacer_rows: Vec::new(),
            gutter_side: crate::Side::Left,
            gutter_order: crate::input::GutterColumn::DEFAULT_ORDER,
            text_origin_x: px(0.),
            gutter_origin_x: px(0.),
            text_width: px(0.),
            space_width: px(0.),
            cursor_bounds: None,
            text_align: TextAlign::Left,
            content_width: px(0.),
        };

        assert_eq!(
            line_layout.position_for_index(0, &last_layout, false),
            Some(point(px(0.), px(0.))),
        );

        assert_eq!(
            line_layout.position_for_index(6, &last_layout, false),
            Some(point(px(20.), px(20.))),
        )
    }
}
