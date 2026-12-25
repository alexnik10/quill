//! The color of the controls inside your own messages (the play disc, the
//! waveform, the transcribe button, actions and icons), decided from the
//! fill the bubble really has. Text takes its color from the theme
//! (`chat_theme::text_on_fill`); this is the same choice for everything
//! else, and the only one.
//!
//! Telegram Desktop gives outgoing controls their own palette keys, not
//! white: a disc of `msgFileOutBg` with the icon in the bubble's color
//! (`historyFileOutIconFg: msgOutBg`, lib_ui `ui/colors.palette:392,416`),
//! the waveform in `msgWaveformOutActive` / `Inactive` (`:431,433`) and a
//! transcribe button of `msgFileOutBg` at 18%
//! (`history_view_transcribe_button.cpp:35,281`), all shifted to the
//! theme's bubble accent (`ui/chat/chat_theme.cpp:417-458`).
#![deny(clippy::indexing_slicing)]

use super::bubble_theme::OutgoingFill;
use gpui_kit::{Hsla, rgb};
use quill::theme_colorize::{contrast, readable};

/// The least contrast a solid mark may have with what is right behind it:
/// tdesktop's lowest floor for an outgoing reply bar on a light bubble
/// (`ui/chat/chat_theme_readability.cpp`, `GlobalFloors`). White on every
/// dark bubble, and on the accent colors white text already sits on,
/// passes it.
pub(super) const MARK_MIN: f64 = 2.0;
/// What a color picked here reaches on the fill: WCAG 2.1 SC 1.4.11,
/// non-text contrast.
pub(super) const TINT_MIN: f64 = 3.0;
/// Today's translucent white disc.
const FROST: f32 = 0.22;
/// tdesktop `kOutNonChosenOpacity`.
const WASH: f32 = 0.18;

/// What outgoing rows' controls sit on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum OutgoingSurface {
    /// The accent bubble, no chat theme.
    #[default]
    Accent,
    /// A theme's fill: one color, or a gradient's stops.
    Theme(OutgoingFill),
    /// Bubbles are off: the wallpaper's colors behind the message, with
    /// the received controls' color as their tone.
    Plain(OutgoingFill),
}

/// The colors of one outgoing bubble's controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BubbleInk {
    /// Waveform, seek line, icons and text actions.
    pub accent: Hsla,
    /// The round action disc, its icon and its progress ring.
    pub disc: Hsla,
    pub on_disc: Hsla,
    /// The small button behind an accent icon (transcribe).
    pub wash: Hsla,
}

impl BubbleInk {
    /// White on a translucent white disc: a dark fill.
    fn frosted() -> Self {
        let white = gpui_kit::white();
        Self {
            accent: white,
            disc: white.opacity(FROST),
            on_disc: white,
            wash: white.opacity(FROST),
        }
    }

    /// The ink for a fill of `stops` (0xRRGGBB, at least one). `solid`
    /// stands for the whole fill and `tone` is the hue a tinted ink takes.
    fn on_fill(stops: &[u32], solid: u32, tone: u32) -> Self {
        let every = |ok: &dyn Fn(u32) -> bool| stops.iter().all(|&stop| ok(stop));
        if every(&|stop| contrast(0xffffff, over(0xffffff, FROST, stop)) >= MARK_MIN) {
            return Self::frosted();
        }
        // White still reads on the fill itself, but not through the frost:
        // a solid white disc with the icon in the bubble's color. Else the
        // fill is light: a tone dark enough for it.
        let accent = if every(&|stop| contrast(0xffffff, stop) >= MARK_MIN) {
            0xffffff
        } else {
            let tinted = stops
                .iter()
                .fold(tone, |color, &stop| readable(color, stop, TINT_MIN));
            if every(&|stop| contrast(tinted, stop) >= TINT_MIN) {
                tinted
            } else {
                0x000000
            }
        };
        let color: Hsla = rgb(accent).into();
        // A wash of a dark ink darkens the fill under its own icon; under
        // white it must darken too.
        let wash = if accent == 0xffffff {
            gpui_kit::black().opacity(WASH)
        } else {
            color.opacity(WASH)
        };
        Self {
            accent: color,
            disc: color,
            on_disc: rgb(solid).into(),
            wash,
        }
    }

    /// The ink with bubbles off: the received controls' color where it
    /// shows on every one of the wallpaper's `stops`, else a shade of it
    /// that does, the disc's icon white like theirs.
    fn on_wallpaper(stops: &[u32], received: u32) -> Self {
        let shows = |color: u32, min: f64| {
            stops.iter().all(|&stop| {
                contrast(color, stop) >= min && contrast(color, over(color, WASH, stop)) >= MARK_MIN
            })
        };
        let accent = if shows(received, MARK_MIN) {
            received
        } else {
            let shade = stops
                .iter()
                .fold(received, |color, &stop| readable(color, stop, TINT_MIN));
            let worst = |color: u32| {
                stops
                    .iter()
                    .map(|&stop| contrast(color, stop))
                    .fold(f64::MAX, f64::min)
            };
            if shows(shade, TINT_MIN) {
                shade
            } else if worst(0xffffff) >= worst(0x000000) {
                0xffffff
            } else {
                0x000000
            }
        };
        let on_disc = if contrast(0xffffff, accent) >= MARK_MIN {
            0xffffff
        } else {
            0x000000
        };
        let color: Hsla = rgb(accent).into();
        Self {
            accent: color,
            disc: color,
            on_disc: rgb(on_disc).into(),
            wash: color.opacity(WASH),
        }
    }

    /// The ink of outgoing rows on a theme's fill or the wallpaper; `None`
    /// on the accent bubble, whose fill is the row's to say.
    pub(super) fn of(surface: OutgoingSurface) -> Option<Self> {
        match surface {
            OutgoingSurface::Accent => None,
            OutgoingSurface::Plain(under) => Some(Self::on_wallpaper(under.colors(), under.tone())),
            OutgoingSurface::Theme(fill) => {
                Some(Self::on_fill(fill.colors(), fill.solid(), fill.tone()))
            }
        }
    }

    /// The ink on the accent bubble filled with `accent`.
    pub(super) fn on_accent(accent: u32) -> Self {
        Self::on_fill(&[accent], accent, accent)
    }
}

/// Whether a theme color drawn straight on a chat theme's fill (a link, a
/// grey caption) is lost there, so the bubble's text color has to stand in,
/// as tdesktop's black or white fallback does (`chat_theme.cpp:494-537`).
/// The accent bubble keeps its colors.
pub(super) fn lost_on(surface: OutgoingSurface, color: u32) -> bool {
    match surface {
        OutgoingSurface::Theme(fill) => fill
            .colors()
            .iter()
            .any(|&stop| contrast(color, stop) < MARK_MIN),
        OutgoingSurface::Accent | OutgoingSurface::Plain(_) => false,
    }
}

/// `top` at `alpha` over `bottom`, both 0xRRGGBB.
pub(super) fn over(top: u32, alpha: f32, bottom: u32) -> u32 {
    let channel = |shift: u32| {
        let top = ((top >> shift) & 0xff) as f32;
        let bottom = ((bottom >> shift) & 0xff) as f32;
        (top * alpha + bottom * (1. - alpha)).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

#[cfg(test)]
#[path = "bubble_ink_tests.rs"]
mod tests;
