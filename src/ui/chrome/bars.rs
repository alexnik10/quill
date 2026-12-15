//! The bars above and below a chat's history (docs/decisions/floating-layout.md).
//! Classic stacks them, each with its own hairline. Floating gathers them
//! into two cards: the header and every bar over the history in one, the
//! composer and the strips over it in the other. Inside a card a bar
//! drops its line and its fill and takes the card's; an inset hairline
//! parts it from its neighbour.

use super::frames::pill;
use super::radius::card_in;
use crate::ui::app::QuillApp;
use gpui_kit::component::theme::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::layout_style::{ChromeMetrics, Look};

/// Where Classic draws a bar's hairline: under it (a bar over the history)
/// or over it (a bar under the history).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum BarLine {
    Under,
    Over,
}

fn line<E: Styled>(this: E, line: BarLine, theme: &Theme) -> E {
    match line {
        BarLine::Under => this.border_b_1().border_color(theme.border),
        BarLine::Over => this.border_t_1().border_color(theme.border),
    }
}

/// Extra room under the pinned bar at the foot of Floating's header card.
const PINNED_CARD_FOOT: f32 = 4.;

/// How far a tinted bar sits in from its card's edge.
const TINT_INSET: f32 = 6.;

fn tile<E: Styled>(this: E, metrics: &ChromeMetrics, theme: &Theme) -> E {
    this.m(px(TINT_INSET))
        .rounded((card_in(metrics, theme) - px(TINT_INSET)).max(px(0.)))
}

/// The hairline between two rows of a card, inset by the card's padding.
pub(in crate::ui) fn card_divider(inset: Pixels, theme: &Theme) -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .mx(inset)
        .bg(theme.border.opacity(0.5))
}

impl QuillApp {
    /// A bar with a plain fill: Classic's line, or a row of its card that
    /// takes the card's fill. Call it after the bar's own `bg`.
    pub(in crate::ui) fn bar_frame<E: Styled>(&self, this: E, at: BarLine, cx: &App) -> E {
        match self.look() {
            Look::Lines => line(this, at, cx.theme()),
            Look::Cards => this.bg(transparent_black()),
        }
    }

    /// A bar that keeps its own colour (a call, a notice): Classic's line,
    /// or a rounded tile inset in its card, concentric with the card's
    /// corners, so its colour never reaches past the card's round ends.
    pub(in crate::ui) fn tinted_bar_frame<E: Styled>(&self, this: E, at: BarLine, cx: &App) -> E {
        let metrics = self.chrome_metrics();
        match metrics.look {
            Look::Lines => line(this, at, cx.theme()),
            Look::Cards => tile(this, metrics, cx.theme()),
        }
    }

    /// A coloured bar with no line in Classic (the call bars): as it is,
    /// or the rounded tile in its card.
    pub(in crate::ui) fn tinted_tile_frame<E: Styled>(&self, this: E, cx: &App) -> E {
        let metrics = self.chrome_metrics();
        match metrics.look {
            Look::Lines => this,
            Look::Cards => tile(this, metrics, cx.theme()),
        }
    }

    /// A strip over the composer (the bottom tab strip, the busy banner):
    /// Classic's line, or a row of the composer's card with the hairline
    /// under it, towards the composer.
    pub(in crate::ui) fn strip_frame<E: Styled + ParentElement + FluentBuilder>(
        &self,
        this: E,
        at: BarLine,
        cx: &App,
    ) -> E {
        match self.look() {
            Look::Lines => line(this, at, cx.theme()),
            Look::Cards => {
                let inset = px(self.density().header_inset_x);
                this.relative().child(
                    card_divider(inset, cx.theme())
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0(),
                )
            }
        }
    }

    /// The pinned bar, the header card's last row: in Floating its stripe
    /// starts where the card's hairline does, and it keeps clear of the
    /// card's round lower corners. As it is in Classic.
    pub(in crate::ui) fn pinned_bar_frame<E: Styled>(&self, this: E) -> E {
        let m = self.density();
        match self.look() {
            Look::Lines => this,
            Look::Cards => this
                .pl(px(m.header_inset_x))
                .pb(px(m.pinned_inset_y + PINNED_CARD_FOOT)),
        }
    }

    /// The card the bars gather in: a pill's fill, edge and shadow, or its
    /// glass. Classic has none, so it returns `this`.
    pub(in crate::ui) fn stack_card<E: Styled + FluentBuilder>(&self, this: E, cx: &App) -> E {
        let chrome = self.chrome();
        match chrome.metrics.look {
            Look::Lines => this,
            Look::Cards => pill(this, &chrome, cx.theme(), self.card_glass(cx).as_ref()),
        }
    }

    /// Wraps a scrollable full-pane view (such as Newsfeed) with its header
    /// and optional compact narrow-window bar:
    /// - Classic (`Look::Lines`): stacks the header above the scroll area;
    ///   drops the opaque pane fill when Glass is active so vibrancy shows.
    /// - Floating (`Look::Cards`): floats the header inside a glass/pill
    ///   `stack_card` over the scrolling body and passes a top scroll inset
    ///   so the first item clears the floating pill with zero overlap.
    pub(in crate::ui) fn chrome_pane_with_header(
        &self,
        pane_id: &'static str,
        floating_header_id: &'static str,
        header: AnyElement,
        compact_bar: Option<AnyElement>,
        scroll_body: impl FnOnce(Pixels) -> AnyElement,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let chrome = self.chrome();
        let m = self.density();
        let has_glass = self.card_glass(cx).is_some();
        let pane_bg = if has_glass {
            transparent_black()
        } else {
            theme.background
        };

        match chrome.metrics.look {
            Look::Lines => div()
                .id(pane_id)
                .debug_selector(move || pane_id.into())
                .test_support()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .bg(pane_bg)
                .child(header)
                .children(compact_bar)
                .child(scroll_body(px(0.)))
                .into_any_element(),
            Look::Cards => {
                let gutter = chrome.metrics.gutter;
                let bar_gap = chrome.metrics.bar_gap;
                let header_h = m.icon_button + 2. * m.header_inset_y;
                let compact_h = if compact_bar.is_some() {
                    m.search_field + m.icon_button + 2. * m.header_inset_y + m.sidebar_gap + 16.
                } else {
                    0.
                };
                let top_inset = px(gutter + header_h + compact_h + bar_gap + 6.);
                let inset = px(m.header_inset_x);
                let mut card = div()
                    .id(floating_header_id)
                    .debug_selector(move || floating_header_id.into())
                    .test_support()
                    .flex()
                    .flex_col()
                    .block_mouse_except_scroll()
                    .map(|this| self.stack_card(this, cx))
                    .map(super::frames::card_clip)
                    .child(header);
                if let Some(compact) = compact_bar {
                    card = card.child(card_divider(inset, theme)).child(compact);
                }
                let floating_bar = div()
                    .absolute()
                    .top(px(gutter))
                    .left(px(gutter))
                    .right(px(gutter))
                    .child(card);
                div()
                    .id(pane_id)
                    .debug_selector(move || pane_id.into())
                    .test_support()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .bg(pane_bg)
                    .child(scroll_body(top_inset))
                    .child(floating_bar)
                    .into_any_element()
            }
        }
    }
}

/// The corners of the one wide button that takes the composer's place
/// (Join Channel, Start, Unblock): the kit's, or a pill in the composer's
/// card, as Web K's Join and Unmute fill its pill-shaped input.
pub(in crate::ui) fn action_rounding(
    metrics: &ChromeMetrics,
) -> gpui_kit::component::button::ButtonRounded {
    use gpui_kit::component::button::ButtonRounded;
    match metrics.look {
        Look::Lines => ButtonRounded::Medium,
        Look::Cards => ButtonRounded::Size(px(PILL)),
    }
}

/// A radius past any button's half height: the ends are round.
const PILL: f32 = 9999.;

/// A notice strip inside the composer card ("Messages forwarded to …",
/// "2 messages selected"): the kit's corners, or Web K's `$border-radius`
/// (12) in the composer's card, concentric with its rounded ends at the
/// strip's inset.
pub(in crate::ui) fn notice_corners<E: Styled>(this: E, metrics: &ChromeMetrics) -> E {
    match metrics.look {
        Look::Lines => this.rounded_md(),
        Look::Cards => this.rounded(px(NOTICE_RADIUS)),
    }
}

/// Web K's `$border-radius`.
const NOTICE_RADIUS: f32 = 12.;
