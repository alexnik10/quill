//! One width policy for every bubble kind, following Telegram Desktop's
//! `Message::countGeometry` and each media view's `countOptimalSize` /
//! `countCurrentSize`. The pure numbers live in `quill::bubble_layout`;
//! this module turns them into the widths the renderers set, measures the
//! text they depend on, and lays a voice waveform out across its row
//! (`PaintWaveform` in `history_view_document.cpp`).
//!
//! The rules per kind (`docs/decisions/codex-bubble-width-policy.md` has
//! the long form):
//!
//! - text: shrink-wrap to the text, never past `msgMaxWidth`; the sender
//!   name, reply and forward lines only widen it (flex does both);
//! - photo / video / GIF: the picture decides the bubble, widened to the
//!   caption's longest line up to `msgMaxWidth` (`Photo::countCurrentSize`);
//! - voice note: a fixed row as wide as a full waveform, the waveform
//!   filling it; a caption or transcript wraps inside;
//! - music and files: `msgFileMinWidth` to `msgMaxWidth`, the name
//!   widening the row in between;
//! - poll: `msgFileMinWidth` floor, the question and answers widen it;
//! - contact: as wide as its lines and buttons, no floor.
//!
//! A narrow history narrows all of them (`Message::resizeContentGetHeight`
//! and each media's `countCurrentSize` fit the history's width): every
//! width here is capped by the row's [`BubbleRoom`].

use super::*;
use quill::bubble_layout::{
    CAPTION_CHROME, FILE_MIN_WIDTH, FileContext, HistoryWidth, MAX_MEDIA_SIZE, MSG_MAX_WIDTH,
    MediaContext, PHOTO_BUBBLE_MIN_WIDTH, WAVEFORM_BAR, WAVEFORM_MAX, WAVEFORM_MIN,
    WAVEFORM_SAMPLES, WAVEFORM_SKIP, file_max_width, skip_block_width,
};
use quill::style::BubbleSizes;

/// How wide one row's bubble may get in the history it is drawn in
/// ([`HistoryWidth::bubble_room`]), and whether the row has the plain
/// look. In a wide history it changes nothing; in a narrow one it caps
/// the bubble, its rows and its pictures so they shrink instead of being
/// clipped at the history's edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct BubbleRoom {
    room: i32,
    plain: bool,
    /// What the bubble's padding takes of its width (`BubbleSizes::chrome`).
    chrome: i32,
    /// A text line's height for each pixel of its size.
    line: f32,
}

impl BubbleRoom {
    /// The row of a bubble with this look; `photo` when the row keeps the
    /// sender photo column.
    pub(in crate::ui) fn of(look: &BubbleLook, photo: bool) -> Self {
        Self::new(look.history, photo, look.plain, &look.sizes)
    }

    fn new(history: HistoryWidth, photo: bool, plain: bool, sizes: &BubbleSizes) -> Self {
        Self {
            room: history.bubble_room(photo, plain, sizes),
            plain,
            chrome: sizes.whole_chrome(),
            line: sizes.line,
        }
    }

    /// A row in a wide history: nothing is narrowed.
    pub(in crate::ui) fn wide(plain: bool) -> Self {
        Self::new(HistoryWidth::WIDE, true, plain, &BubbleSizes::built_in())
    }

    /// The bubble's outer width limit: `msgMaxWidth`, less in a narrow
    /// history.
    pub(in crate::ui) fn outer(self) -> i32 {
        MSG_MAX_WIDTH.min(self.room)
    }

    /// The widest a picture is drawn: `maxMediaSize`, or what the room
    /// leaves inside the bubble's border (`led`: the picture leads the
    /// bubble) or inside its padding.
    pub(in crate::ui) fn media(self, led: bool) -> i32 {
        let chrome = if self.plain {
            0
        } else if led {
            2
        } else {
            self.chrome
        };
        MAX_MEDIA_SIZE.min(self.room - chrome).max(1)
    }

    /// The widest a widget is drawn: the bubble's width (`msgMaxWidth`,
    /// narrowed to the room) inside its border when the widget leads the
    /// bubble (`led`), inside its padding under a header.
    pub(in crate::ui) fn widget(self, led: bool) -> i32 {
        let chrome = if self.plain {
            0
        } else if led {
            2
        } else {
            self.chrome
        };
        (self.outer() - chrome).max(1)
    }

    pub(in crate::ui) const fn line(self) -> f32 {
        self.line
    }

    pub(in crate::ui) const fn is_plain(self) -> bool {
        self.plain
    }

    /// Content width of a bubble `outer` wide: its padding less, unless the
    /// row has the plain look.
    pub(in crate::ui) fn content(self, outer: i32) -> Pixels {
        let inner = if self.plain {
            outer
        } else {
            outer - self.chrome
        };
        px(inner.max(0) as f32)
    }

    /// The widest a padded bubble's inside gets.
    pub(in crate::ui) fn padded(self) -> i32 {
        self.outer() - self.chrome
    }

    /// A width Telegram Desktop gives a bubble, narrowed to the room.
    fn cap(self, outer: i32) -> i32 {
        outer.min(self.outer())
    }
}

/// A voice note row (`Document::countOptimalSize` with a
/// `HistoryDocumentVoice`): the widest of `msgFileMinWidth`, the status
/// line with the unread dot and the time's skip block, and a full
/// 100-bar waveform with the row's disc and padding. The waveform then
/// fills whatever is left of it. `status_width` is the duration label's
/// width, `info_width` the time footer's (0 when hidden),
/// `transcribe_width` the transcribe button's with its skip (0 without).
pub(in crate::ui) fn voice_row_width(
    status_width: i32,
    info_width: i32,
    transcribe_width: i32,
    room: BubbleRoom,
) -> Pixels {
    let outer = file_max_width(FileContext {
        thumbed: false,
        voice: true,
        name_width: 0,
        status_width,
        skip_block_width: skip_block_width(info_width),
        transcribe_width,
    });
    room.content(room.cap(outer))
}

/// A music or document row: `msgFileMinWidth` at the narrowest and
/// `msgMaxWidth` at the widest (`Document::countOptimalSize` caps the name
/// there); between the two the name widens the row, which flex does.
/// A narrow history lowers both to its room.
pub(in crate::ui) fn file_row_bounds(room: BubbleRoom) -> (Pixels, Pixels) {
    (
        room.content(room.cap(FILE_MIN_WIDTH)),
        room.content(room.outer()),
    )
}

/// A poll never gets narrower than `msgFileMinWidth`
/// (`Poll::countOptimalSize`) unless the history is narrower; its question
/// and answers widen it.
pub(in crate::ui) fn poll_min_width(room: BubbleRoom) -> Pixels {
    room.content(room.cap(FILE_MIN_WIDTH))
}

pub(in crate::ui) use super::text_measure::longest_line_width;

/// A media message's caption and its entities, empty for other content
/// and for media without one.
pub(in crate::ui) fn caption_parts(content: &MessageContent) -> (&str, &[TextEntity]) {
    match content {
        MessageContent::Photo(photo) => (&photo.caption, &photo.caption_entities),
        MessageContent::Video(video) => (&video.caption, &video.caption_entities),
        MessageContent::Animation(animation) => (&animation.caption, &animation.caption_entities),
        MessageContent::Document(document) => (&document.caption, &document.caption_entities),
        MessageContent::VoiceNote(note) => (&note.caption, &note.caption_entities),
        MessageContent::Audio(audio) => (&audio.caption, &audio.caption_entities),
        MessageContent::Widget(widget) => (&widget.caption, &widget.caption_entities),
        _ => ("", &[]),
    }
}

/// `Element::textualMaxWidth`'s text part for a caption: its longest
/// line, bold and italic runs in their own faces and custom emoji at
/// their placeholder's width, plus, on the last line, the room the inline
/// time takes (`skipBlockWidth`) when `footer_reserve` is given, which the
/// caller does only when the caption ends the bubble. With it goes what the
/// style's paddings take beyond the layout's own. 0 without a caption.
pub(in crate::ui) fn caption_width(
    cx: &App,
    content: &MessageContent,
    look: &BubbleLook,
    footer_reserve: Option<Pixels>,
) -> i32 {
    let (caption, entities) = caption_parts(content);
    let extra = footer_reserve.map_or(0, |reserve| f32::from(reserve).ceil() as i32);
    match super::text_measure::styled_longest_line(cx, caption, entities, look.font, extra) {
        0 => 0,
        width => width + look.sizes.beyond_caption_chrome(),
    }
}

/// How wide a message's time line is drawn, its signature included, and the
/// room its bubble leaves for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct TimeWidth {
    pub(in crate::ui) drawn: Pixels,
    /// On the text's last line ([`BubbleSizes::time_room`]); a line with a
    /// signature is under the text.
    pub(in crate::ui) room: Pixels,
    /// In a bubble whose picture has the time under it.
    pub(in crate::ui) under_picture: Pixels,
}

impl TimeWidth {
    /// The least width of a picture with this time on it.
    pub(in crate::ui) fn least_picture(self, sizes: &BubbleSizes) -> Pixels {
        px(sizes.least_picture_with_time(
            self.room.into(),
            self.drawn.into(),
            crate::ui::synthetic::MEDIA_PILL_CHROME,
        ))
    }

    /// `caption_width` of a picture that has this time on it: a small picture
    /// is widened to hold it the way a caption widens it.
    pub(in crate::ui) fn widening_picture(self, caption_width: i32, sizes: &BubbleSizes) -> i32 {
        let least = f32::from(self.least_picture(sizes)).ceil() as i32;
        if least > PHOTO_BUBBLE_MIN_WIDTH {
            caption_width.max(least - CAPTION_CHROME)
        } else {
            caption_width
        }
    }
}

pub(in crate::ui) fn time_width(
    cx: &App,
    meta: &crate::ui::message_text::FooterMeta,
    outgoing: bool,
    sizes: &BubbleSizes,
) -> TimeWidth {
    let width = |text: &str| super::text_measure::one_line_width(cx, text, px(sizes.time));
    let drawn = meta.drawn_width(outgoing, width);
    let usual = meta.usual_width(outgoing);
    TimeWidth {
        drawn: px(drawn + meta.signature_width(width)),
        room: px(sizes.time_room(usual, drawn)),
        under_picture: px(sizes.time_room_under_picture(usual, drawn)),
    }
}

/// What follows a caption in its bubble, for [`caption_ends_bubble`].
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::ui) struct CaptionTail {
    /// The caption sits above the media (`show_caption_above_media`).
    pub(in crate::ui) above_media: bool,
    /// An inline keyboard, reactions, a self-destruct or auto-delete
    /// badge, or the comments / replies bar renders after it.
    pub(in crate::ui) rows_after: bool,
    /// The footer carries views or a signature and takes its own line.
    pub(in crate::ui) footer_own_line: bool,
    /// The caption's last line is right-to-left: the time goes under it.
    pub(in crate::ui) ends_rtl: bool,
    /// The message has a date to stamp.
    pub(in crate::ui) dated: bool,
}

/// Whether the inline time shares the caption's last line, so the
/// caption's width takes the skip block (Telegram Desktop keeps the skip
/// block only on the text that ends the bubble).
pub(in crate::ui) fn caption_ends_bubble(tail: CaptionTail) -> bool {
    !tail.above_media && !tail.rows_after && !tail.footer_own_line && !tail.ends_rtl && tail.dated
}

/// Whether the message has an inline keyboard with a button in it.
pub(in crate::ui) fn has_inline_keyboard(message: &HistoryMessage) -> bool {
    use quill::telegram::envelope::ReplyMarkup;
    message
        .ephemeral
        .as_ref()
        .and_then(|ephemeral| ephemeral.reply_markup.as_ref())
        .or(message.reply_markup.as_ref())
        .is_some_and(|markup| {
            matches!(markup, ReplyMarkup::InlineKeyboard(keyboard)
                if keyboard.rows.iter().any(|row| !row.is_empty()))
        })
}

/// [`CaptionTail`] for `message` from what it carries itself;
/// `bottom_bar` says whether a comments / replies bar renders under it.
pub(in crate::ui) fn caption_tail(
    message: &HistoryMessage,
    bottom_bar: bool,
    // Reactions on the picture are not under its caption.
    reactions: quill::style::ReactionPlace,
    now_ms: u64,
) -> CaptionTail {
    let reactions = reactions == quill::style::ReactionPlace::Under
        && super::reaction_chip_row::has_reactions(message);
    let views = message
        .interaction_info
        .as_ref()
        .is_some_and(|info| info.view_count > 0);
    let signature = message.author_signature.is_some() && message.forward_info.is_none();
    let (caption, _) = caption_parts(&message.content);
    CaptionTail {
        above_media: crate::ui::message_text::caption_above_media(&message.content),
        rows_after: has_inline_keyboard(message)
            || bottom_bar
            || reactions
            || message.self_destruct_badge(now_ms).is_some()
            || message.auto_delete_chip(now_ms).is_some(),
        footer_own_line: views || signature,
        ends_rtl: quill::text::last_line_is_rtl(caption),
        dated: message.date > 0,
    }
}

/// The widest a text bubble gets (`Message::_bubbleWidthLimit`):
/// `msgMaxWidth`, or wider so a `pre` block of `monospace` width (its
/// chrome included, `text_measure::widest_pre_block`) fits unwrapped
/// (`monospaceMaxWidth`). The kit bubble's own share of the pane still
/// caps it. `None` keeps the default limit.
fn bubble_width_limit(monospace: i32, plain: bool, sizes: &BubbleSizes) -> Option<Pixels> {
    let outer = if plain {
        monospace
    } else {
        monospace + sizes.whole_chrome()
    };
    (outer > MSG_MAX_WIDTH).then(|| px(outer as f32))
}

/// [`bubble_width_limit`] for a text message or a media caption.
pub(in crate::ui) fn message_width_limit(
    cx: &App,
    content: &MessageContent,
    look: &BubbleLook,
) -> Option<Pixels> {
    let (text, entities) = match content {
        MessageContent::Text(text) => (text.text.as_str(), text.entities.as_slice()),
        other => caption_parts(other),
    };
    let monospace = super::text_measure::monospace_width(cx, text, entities, look.font);
    bubble_width_limit(monospace, look.plain, &look.sizes)
}

/// Horizontal room the link preview card takes around its copy and media
/// (`link_preview_card`: `px_2` on both sides and the 2 px accent bar).
pub(in crate::ui) const PREVIEW_CARD_CHROME: i32 = 8 + 8 + 2;

/// `webPagePhotoDelta`: the gap between an article's copy and its
/// thumbnail (`gap_2`).
pub(in crate::ui) const PREVIEW_PHOTO_DELTA: i32 = 8;

/// The widest a link preview card's inside gets: the padded bubble at its
/// outer limit (`msgMaxWidth` in a wide history), less the card's own
/// chrome.
pub(in crate::ui) fn preview_inner_max(room: BubbleRoom) -> i32 {
    (room.padded() - PREVIEW_CARD_CHROME).max(1)
}

/// `ArticleThumbWidth`: a thumbnail of `dims` in a box `height` tall
/// keeps its proportions but is never wider than tall, nor under 1 px.
pub(in crate::ui) fn article_thumb_width(dims: (i32, i32), height: i32) -> i32 {
    let (w, h) = dims;
    if h > 0 {
        (height * w.max(0) / h).min(height).max(1)
    } else {
        1
    }
}

/// `linesMax` of an ordinary link preview (`WebPage::countCurrentSize`):
/// what its site name, title and description take together.
pub(in crate::ui) const PREVIEW_LINES: usize = 5;

/// The most lines a preview's title takes.
pub(in crate::ui) const PREVIEW_TITLE_LINES: usize = 2;

/// The lines each of an article preview's texts is drawn on at one width,
/// for its thumbnail's box.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::ui) struct CopyLines {
    pub(in crate::ui) site: usize,
    pub(in crate::ui) title: usize,
    pub(in crate::ui) description: usize,
}

/// `WebPage::countCurrentSize` for an article: the small thumbnail's
/// box (width, height) beside the copy in a card `inner` wide. It starts
/// five lines tall and loses a line at a time while the copy beside it
/// has fewer lines, down to one; its width is [`article_thumb_width`] for
/// its height, and the copy (`lines` at a width) wraps in what the
/// thumbnail leaves. `heights` are the title's line and the smaller line
/// of the site name and description. Telegram Desktop's lines are all
/// `UnitedLineHeight` tall; Quill's differ, so the box takes the copy's
/// real height over that many lines.
pub(in crate::ui) fn article_thumb(
    dims: (i32, i32),
    heights: (f32, f32),
    inner: i32,
    lines: impl Fn(i32) -> CopyLines,
) -> (i32, i32) {
    let (title_line, small_line) = heights;
    let line = title_line.max(1.);
    let floor = line.round() as i32;
    for count in (1..=PREVIEW_LINES).rev() {
        let trial = (count as f32 * line).round() as i32;
        let left = inner - PREVIEW_PHOTO_DELTA - article_thumb_width(dims, trial).max(floor);
        let copy = lines(left);
        let heights = std::iter::repeat_n(small_line, copy.site)
            .chain(std::iter::repeat_n(title_line, copy.title))
            .chain(std::iter::repeat_n(small_line, copy.description));
        if copy.site + copy.title + copy.description >= count || count == 1 {
            let height = heights.take(count).sum::<f32>().max(line).round() as i32;
            return (article_thumb_width(dims, height).max(floor), height);
        }
    }
    (floor, floor)
}

/// A link preview's large photo (`WebPage` with a `Photo` attach): the
/// photo's own optimal width, capped at the card's inside at
/// `msgMaxWidth` (or what a narrow history leaves), and its frame there
/// (`Photo::countCurrentSize`). The card draws it at least that wide and
/// fills a wider card's inside at the same proportions.
pub(in crate::ui) fn preview_photo_frame(dims: (i32, i32), room: BubbleRoom) -> (i32, i32) {
    use quill::bubble_layout::{Size, photo_current, photo_optimal};
    let dims = Size::new(dims.0, dims.1);
    let context = media_context(0, 0);
    let width = photo_optimal(dims, context).w.min(preview_inner_max(room));
    let frame = photo_current(dims, context, width);
    (frame.w.min(width), frame.h)
}

/// What a picture in a bubble needs besides its pixels: the caption's
/// width and the time pill's (`Message::infoWidth`, 0 when hidden).
pub(in crate::ui) fn media_context(caption_width: i32, info_width: i32) -> MediaContext {
    MediaContext {
        has_bubble: true,
        info_width,
        keyboard_width: 0,
        caption_width,
    }
}

/// One bar of a laid-out waveform: its left edge, top and height in the
/// row's pixels (`msgWaveformBar` wide).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct WaveBar {
    pub(in crate::ui) left: i32,
    pub(in crate::ui) top: f32,
    pub(in crate::ui) height: i32,
}

/// Height the waveform takes: `msgWaveformMax` under a `lineWidth` of top
/// room.
pub(in crate::ui) const WAVEFORM_HEIGHT: i32 = WAVEFORM_MAX + 1;

/// `PaintWaveform`: lays `values` (5-bit peaks, 0..=31) out across
/// `available` pixels as `msgWaveformBar` bars `msgWaveformSkip` apart,
/// between `msgWaveformMin` and `msgWaveformMax` tall. More samples than
/// bars are merged on a `samples x bars` grid, taking each cell's peak, as
/// Telegram Desktop does; fewer samples are repeated so a short waveform
/// still fills the row (Telegram Desktop would draw them at the left).
/// No samples draw flat bars.
pub(in crate::ui) fn waveform_bars(values: &[u8], available: i32) -> Vec<WaveBar> {
    let step = WAVEFORM_BAR + WAVEFORM_SKIP;
    let fit = (available.max(0) / step).max(0) as usize;
    if fit == 0 {
        return Vec::new();
    }
    let stretched: Vec<u8>;
    let samples: &[u8] = if values.is_empty() {
        stretched = vec![0; WAVEFORM_SAMPLES as usize];
        &stretched
    } else if values.len() < fit {
        stretched = (0..fit)
            .map(|i| values.get(i * values.len() / fit).copied().unwrap_or(0))
            .collect();
        &stretched
    } else {
        values
    };
    let count = samples.len();
    let bar_count = fit.min(count);
    let wavemax = samples.iter().copied().max().unwrap_or(0);
    let norm = i32::from(wavemax) + 1;
    let max_delta = WAVEFORM_MAX - WAVEFORM_MIN;
    let mut bars = Vec::with_capacity(bar_count);
    let mut left = 0;
    let mut sum = 0usize;
    let mut max_value = 0i32;
    for &sample in samples {
        let value = i32::from(sample);
        if sum + bar_count < count {
            max_value = max_value.max(value);
            sum += bar_count;
            continue;
        }
        sum = sum + bar_count - count;
        if sum < bar_count.div_ceil(2) {
            max_value = max_value.max(value);
        }
        let bar_value = (max_value * max_delta + norm / 2) / norm;
        bars.push(WaveBar {
            left,
            top: 1. + (WAVEFORM_MAX - bar_value) as f32 / 2.,
            height: WAVEFORM_MIN + bar_value,
        });
        left += step;
        max_value = if sum < bar_count.div_ceil(2) {
            0
        } else {
            value
        };
    }
    bars
}

#[cfg(test)]
mod tests {
    use super::{
        BubbleRoom, CaptionTail, CopyLines, WAVEFORM_MAX, WAVEFORM_MIN, article_thumb,
        article_thumb_width, bubble_width_limit, caption_ends_bubble, file_row_bounds,
        poll_min_width, preview_inner_max, preview_photo_frame, voice_row_width, waveform_bars,
    };
    use gpui_kit::px;
    use quill::bubble_layout::HistoryWidth;
    use quill::style::BubbleSizes;

    static PADDED: LazyLock<BubbleRoom> = LazyLock::new(|| BubbleRoom::wide(false));
    static PLAIN: LazyLock<BubbleRoom> = LazyLock::new(|| BubbleRoom::wide(true));
    use std::sync::LazyLock;

    #[test]
    fn rows_take_telegram_desktop_widths_less_the_bubble_chrome() {
        // msgFileMinWidth 268 is the bubble's width; the padded kit bubble
        // adds 12 + 12 + 2 around its content.
        assert_eq!(PADDED.content(268), px(242.));
        assert_eq!(PLAIN.content(268), px(268.));
        assert_eq!(poll_min_width(*PLAIN), px(268.));
    }

    #[test]
    fn a_voice_row_is_as_wide_as_a_full_waveform() {
        // 100 bars of 3 px, the row's 12 + 10 padding, the 44 px disc and
        // its 11 px skip: 377, as Telegram Desktop; 351 inside the bubble.
        assert_eq!(voice_row_width(40, 30, 0, *PLAIN), px(377.));
        assert_eq!(voice_row_width(40, 30, 0, *PADDED), px(351.));
        // A very wide status line (a long "played / total") still wins.
        // 67 text left + 300 status + 12 unread dot + 40 skip block + 11.
        assert_eq!(voice_row_width(300, 30, 0, *PLAIN), px(430.));
        // The transcribe button and its skip widen the row by their width.
        assert_eq!(voice_row_width(40, 30, 38, *PLAIN), px(415.));
    }

    #[test]
    fn waveform_fills_the_row_with_three_pixel_bars() {
        let samples: Vec<u8> = (0..100).map(|i| (i % 32) as u8).collect();
        let bars = waveform_bars(&samples, 300);
        assert_eq!(bars.len(), 100);
        assert_eq!(bars[0].left, 0);
        assert_eq!(bars[99].left, 297);
        // Peak 31 of 32: (31 * 14 + 16) / 32 = 14, so 17 px tall at the top.
        let tallest = bars.iter().map(|bar| bar.height).max().unwrap();
        assert_eq!(tallest, WAVEFORM_MAX);
        assert_eq!(bars[0].height, WAVEFORM_MIN);
        // A flat bar sits centred in the 17 px band under 1 px of room.
        assert_eq!(bars[0].top, 1. + 8.5);
        // Fewer pixels: the samples merge, taking each cell's peak.
        let merged = waveform_bars(&samples, 150);
        assert_eq!(merged.len(), 50);
        assert_eq!(merged[0].height, bars[1].height);
    }

    #[test]
    fn short_and_missing_waveforms_still_fill_the_row() {
        assert_eq!(waveform_bars(&[4, 16, 28], 300).len(), 100);
        let flat = waveform_bars(&[], 300);
        assert_eq!(flat.len(), 100);
        assert!(flat.iter().all(|bar| bar.height == WAVEFORM_MIN));
        assert!(waveform_bars(&[1, 2], 2).is_empty());
    }

    #[test]
    fn file_rows_in_the_plain_look_take_the_whole_bubble_widths() {
        // No bubble padding to leave out: 268..430, not 242..404.
        assert_eq!(file_row_bounds(*PLAIN), (px(268.), px(430.)));
        assert_eq!(file_row_bounds(*PADDED), (px(242.), px(404.)));
    }

    #[test]
    fn a_wide_monospace_block_lifts_the_bubble_limit() {
        // No block, or one that fits: msgMaxWidth stays.
        assert_eq!(bubble_width_limit(0, false, &BubbleSizes::built_in()), None);
        assert_eq!(
            bubble_width_limit(404, false, &BubbleSizes::built_in()),
            None
        );
        // 500 px of code (its chrome included) and the 26 px bubble chrome.
        assert_eq!(
            bubble_width_limit(500, false, &BubbleSizes::built_in()),
            Some(px(526.))
        );
        assert_eq!(
            bubble_width_limit(500, true, &BubbleSizes::built_in()),
            Some(px(500.))
        );
        assert_eq!(
            bubble_width_limit(430, true, &BubbleSizes::built_in()),
            None
        );
    }

    #[test]
    fn the_skip_block_joins_a_caption_only_when_it_ends_the_bubble() {
        let ends = CaptionTail {
            dated: true,
            ..CaptionTail::default()
        };
        assert!(caption_ends_bubble(ends));
        for tail in [
            CaptionTail {
                above_media: true,
                ..ends
            },
            // Reactions, a keyboard, badges or the replies bar follow.
            CaptionTail {
                rows_after: true,
                ..ends
            },
            CaptionTail {
                footer_own_line: true,
                ..ends
            },
            CaptionTail {
                ends_rtl: true,
                ..ends
            },
            CaptionTail {
                dated: false,
                ..ends
            },
        ] {
            assert!(!caption_ends_bubble(tail), "{tail:?}");
        }
    }

    #[test]
    fn article_thumbnails_are_at_most_square() {
        assert_eq!(article_thumb_width((90, 90), 50), 50);
        assert_eq!(article_thumb_width((200, 100), 50), 50);
        assert_eq!(article_thumb_width((100, 200), 50), 25);
        assert_eq!(article_thumb_width((10, 1000), 50), 1);
        assert_eq!(article_thumb_width((0, 0), 50), 1);
    }

    #[test]
    fn an_article_thumbnail_is_as_tall_as_the_copy_beside_it() {
        let heights = (19.6, 16.8);
        let copy = |description| {
            move |_| CopyLines {
                site: 1,
                title: 1,
                description,
            }
        };
        let inner = preview_inner_max(*PADDED);
        assert_eq!(inner, 386);
        // Site, title and one description line: 16.8 + 19.6 + 16.8.
        assert_eq!(article_thumb((90, 90), heights, inner, copy(1)), (53, 53));
        // A portrait thumbnail keeps its proportions in that height.
        assert_eq!(article_thumb((45, 90), heights, inner, copy(1)), (26, 53));
        // A long description fills the five lines (`linesMax`).
        assert_eq!(article_thumb((90, 90), heights, inner, copy(3)), (87, 87));
        // No copy: one line, never less.
        let empty = article_thumb((90, 90), heights, inner, |_| CopyLines::default());
        assert_eq!(empty, (20, 20));
    }

    #[test]
    fn a_large_preview_photo_fills_the_cards_inside() {
        // A landscape photo's optimal width is msgMaxWidth: the whole
        // inside of the card at the widest bubble.
        let (w, h) = preview_photo_frame((1100, 740), *PADDED);
        assert_eq!(w, preview_inner_max(*PADDED));
        assert_eq!(h, 259);
        // A small one keeps `historyPhotoBubbleMinWidth`.
        assert_eq!(preview_photo_frame((90, 90), *PADDED).0, 200);
    }

    #[test]
    fn a_wide_history_keeps_telegram_desktops_widths() {
        for plain in [false, true] {
            let room = BubbleRoom::wide(plain);
            assert_eq!(room.outer(), 430);
            // maxMediaSize, whatever chrome the bubble has.
            assert_eq!(room.media(true), 430);
            assert_eq!(room.media(false), 430);
        }
        // Any history from 640 px on reads the same, so nothing changes.
        let at = |width: f32| {
            BubbleRoom::new(
                HistoryWidth::new(width),
                true,
                false,
                &BubbleSizes::built_in(),
            )
        };
        assert_eq!(at(640.), *PADDED);
        assert_eq!(at(1180.), *PADDED);
    }

    #[test]
    fn a_narrow_history_narrows_every_row_kind() {
        // A 380 px history: a group row (sender photo column) has 252 px
        // for its bubble, an outgoing row 284.
        let group = BubbleRoom::new(
            HistoryWidth::new(380.),
            true,
            false,
            &BubbleSizes::built_in(),
        );
        let own = BubbleRoom::new(
            HistoryWidth::new(380.),
            false,
            false,
            &BubbleSizes::built_in(),
        );
        assert_eq!(group.outer(), 252);
        assert_eq!(own.outer(), 284);
        // Pictures: inside the 1 px border, or the padding under a header.
        assert_eq!(group.media(true), 250);
        assert_eq!(group.media(false), 226);
        // Files and polls drop their msgFileMinWidth floor to the room.
        assert_eq!(file_row_bounds(group), (px(226.), px(226.)));
        assert_eq!(file_row_bounds(own), (px(242.), px(258.)));
        assert_eq!(poll_min_width(group), px(226.));
        // A voice row narrows (its waveform takes fewer bars).
        assert_eq!(voice_row_width(40, 30, 0, group), px(226.));
        // A link preview card and its large photo.
        assert_eq!(preview_inner_max(group), 252 - 26 - 18);
        let (w, h) = preview_photo_frame((1100, 740), group);
        assert_eq!(w, 208);
        assert!(h < 259 && h > 100, "{h}");
        // A 500 px history only narrows the photo rows a little.
        let mid = BubbleRoom::new(
            HistoryWidth::new(500.),
            true,
            false,
            &BubbleSizes::built_in(),
        );
        assert_eq!(mid.outer(), 348);
        assert_eq!(
            BubbleRoom::new(
                HistoryWidth::new(600.),
                false,
                false,
                &BubbleSizes::built_in()
            )
            .outer(),
            430
        );
    }
}
