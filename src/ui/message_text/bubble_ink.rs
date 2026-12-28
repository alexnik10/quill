//! The colors a style chooses among the theme's for what stands in a bubble:
//! the time and its checks (`message.time.color`), code
//! (`message.code.fill`) and a link's preview (`message.link_preview.fill`).
//! Each is made darker or lighter until it can be read on the bubble.
#![deny(clippy::indexing_slicing)]

use crate::ui::chat_theme::{accent, bg_bubble_incoming, success};
use crate::ui::synthetic::BubbleLook;
use gpui_kit::{App, Hsla, Rgba};
use quill::style::{CodeFill, MetaColor, PreviewFill};
use quill::theme_colorize::{WCAG_AA, contrast};
use std::cell::Cell;

/// The time's colors; `None` is the one it always had.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::ui) struct MetaInk {
    pub(super) time: Option<Hsla>,
    pub(super) checks: Option<Hsla>,
}

impl MetaInk {
    pub(in crate::ui) fn of(look: &BubbleLook, outgoing: bool, cx: &App) -> Self {
        let (time, checks) = (look.sizes.time_color, look.sizes.checks_color);
        if (time, checks) == (MetaColor::Quiet, MetaColor::Quiet) {
            return Self::default();
        }
        let bubble = Bubble::of(look, outgoing, cx);
        Self {
            time: bubble.meta(time),
            checks: bubble.meta(checks),
        }
    }
}

/// A bubble's fill and the text on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bubble {
    pub(super) fill: Rgba,
    pub(super) text: Hsla,
}

impl Bubble {
    fn of(look: &BubbleLook, outgoing: bool, cx: &App) -> Self {
        use gpui_kit::component::ActiveTheme as _;
        match (look.plain, outgoing) {
            (true, _) => Self {
                fill: cx.theme().background.into(),
                text: look.text,
            },
            (false, true) => Self {
                fill: look.outgoing_fill(),
                text: look.outgoing_text(),
            },
            (false, false) => Self {
                fill: bg_bubble_incoming(),
                text: crate::ui::chat_theme::text_bright().into(),
            },
        }
    }

    fn meta(&self, color: MetaColor) -> Option<Hsla> {
        match color {
            MetaColor::Quiet => None,
            MetaColor::Text => Some(self.text),
            MetaColor::Accent => Some(self.readable(accent())),
            MetaColor::Green => Some(self.readable(success())),
        }
    }

    /// `color` as it can be read on the bubble.
    pub(super) fn readable(&self, color: Rgba) -> Hsla {
        readable_on(color, self.fill, self.text)
    }

    /// `color` as it can be read on [`Self::tint`].
    pub(super) fn readable_on_tint(&self, color: Rgba) -> Hsla {
        let fill = Hsla::from(self.fill).blend(self.tint()).into();
        Self { fill, ..*self }.readable(color)
    }

    /// The bubble with a little of its text's color over it.
    pub(super) fn tint(&self) -> Hsla {
        self.text.opacity(TINT)
    }

    pub(super) fn lit_tint(&self) -> Hsla {
        self.text.opacity(LIT_TINT)
    }
}

/// `color`, moved as far towards `text` as it takes to be read on `fill`. So it
/// gets lighter where the text is light, and darker where that is dark.
pub(in crate::ui) fn readable_on(color: Rgba, fill: Rgba, text: Hsla) -> Hsla {
    let to = Rgba::from(text);
    (0..STEPS)
        .map(|step| {
            let share = step as f32 / STEPS as f32;
            let mix = |from: f32, to: f32| from + (to - from) * share;
            Rgba {
                r: mix(color.r, to.r),
                g: mix(color.g, to.g),
                b: mix(color.b, to.b),
                a: 1.,
            }
        })
        .find(|mixed| contrast(hex(*mixed), hex(fill)) >= WCAG_AA)
        .map_or(text, Hsla::from)
}

const STEPS: u32 = 20;
const TINT: f32 = 0.08;
/// The same under the pointer.
const LIT_TINT: f32 = 0.14;

fn hex(color: Rgba) -> u32 {
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u32;
    (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
}

/// The bubble around the text built now, where the style draws some of it on
/// the bubble itself.
#[derive(Clone, Copy, Default)]
struct Around {
    code: Option<Bubble>,
    preview: Option<Bubble>,
}

thread_local! {
    static AROUND: Cell<Around> = const { Cell::new(Around { code: None, preview: None }) };
}

/// Puts back what was around before, however the row's builder ends.
pub(in crate::ui) struct InBubble(Around);

impl Drop for InBubble {
    fn drop(&mut self) {
        AROUND.with(|around| around.set(self.0));
    }
}

/// What is built until the result is dropped is in this bubble. `None` where
/// the style leaves code and previews their own fills.
pub(in crate::ui) fn enter(look: &BubbleLook, outgoing: bool, cx: &App) -> Option<InBubble> {
    let (code, preview) = (look.sizes.code_fill, look.sizes.preview_fill);
    if (code, preview) == (CodeFill::Filled, PreviewFill::Own) {
        return None;
    }
    let bubble = Bubble::of(look, outgoing, cx);
    let around = Around {
        code: (code == CodeFill::None).then_some(bubble),
        preview: (preview == PreviewFill::Bubble).then_some(bubble),
    };
    Some(InBubble(AROUND.with(|now| now.replace(around))))
}

/// The bubble code is drawn on without a fill of its own.
pub(super) fn under_code() -> Option<Bubble> {
    AROUND.with(Cell::get).code
}

/// The bubble a link's preview takes its colors from.
pub(super) fn under_preview() -> Option<Bubble> {
    AROUND.with(Cell::get).preview
}

#[cfg(test)]
#[path = "bubble_ink_tests.rs"]
mod tests;
