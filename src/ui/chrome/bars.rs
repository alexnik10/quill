//! The bars above and below a chat's history (docs/decisions/floating-layout.md).
//! Classic stacks them, each with its own hairline. Floating gathers them
//! into two cards: the header and every bar over the history in one, the
//! composer and the strips over it in the other. Inside a card a bar
//! drops its line and its fill and takes the card's; an inset hairline
//! parts it from its neighbour.

use super::frames::pill;
use super::radius::card_in;
use crate::ui::app::QuillApp;
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::theme::{ActiveTheme, Theme};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::layout_style::Look;
use quill::style::{BarButton, BottomAction, ControlSize, Corner, EmojiPlace, HeaderSizes, Shape};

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

/// The space above and below what a bar holds.
pub(in crate::ui) fn bar_padding<E: Styled>(this: E, (above, below): (f32, f32)) -> E {
    this.pt(px(above)).pb(px(below))
}

/// The height of a bar in the message field's place: as the field's with one
/// line where the style gives that, and more for more lines of text.
pub(in crate::ui) fn in_field_place<E: Styled>(this: E, shape: &Shape) -> E {
    let this = bar_padding(this, shape.in_field_place_padding());
    match shape.in_field_place_height() {
        Some(height) => this.min_h(px(height + line_over(shape))),
        None => this,
    }
}

/// The line over a bar at the foot of the chat, which Floating has not.
fn line_over(shape: &Shape) -> f32 {
    match shape.at.look {
        Look::Lines => 1.,
        Look::Cards => 0.,
    }
}

/// The height of a bar above the chat: the style's, or its text and buttons
/// with the header's space around them.
pub(in crate::ui) fn header_height<E: Styled>(this: E, sizes: &HeaderSizes) -> E {
    match sizes.height {
        Some(height) => this.h(px(height)),
        None => this.py(px(sizes.vertical)),
    }
}

/// A button with a picture, as wide in its bar and with the press area the
/// style gives it.
pub(in crate::ui) fn bar_button(button: Button, sizes: BarButton) -> Button {
    let button = button
        .w(px(sizes.press))
        .h(px(sizes.press))
        .mx(px(sizes.beside()));
    match sizes.corner {
        Corner::Auto => button,
        Corner::Round => button.rounded(ButtonRounded::Size(px(PILL))),
        Corner::Pixels(corner) => button.rounded(ButtonRounded::Size(px(corner))),
    }
}

/// The message field's own height with one line, which its bar's content had
/// before a style made the buttons higher.
const FIELD: f32 = 32.;

/// A square button in the message field's row: level with a field higher than
/// it.
pub(in crate::ui) fn field_button(button: Button, sizes: BarButton) -> Button {
    bar_button(button, sizes).my(px(beside_line(sizes)))
}

/// Above and below a button that is lower than the field's one line.
pub(in crate::ui) fn beside_line(sizes: BarButton) -> f32 {
    ((FIELD - sizes.press) / 2.).max(0.)
}

/// Something in the message field's row that is not one of its square
/// buttons (the bot's menu, a sender's picture): level with those buttons,
/// whatever its own height.
pub(in crate::ui) fn beside_field(this: AnyElement, shape: &Shape) -> AnyElement {
    let button = shape.composer_button();
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(button.press.max(FIELD)))
        .px(px(((button.width - FIELD) / 2.).max(0.)))
        .child(this)
        .into_any_element()
}

/// The rows of the message field's bar all have 12 left and right; the row
/// with the field has the style's. Where no button `leads`, the field's text
/// is the first thing in it and keeps the 12.
pub(in crate::ui) fn field_row<E: Styled>(this: E, leads: bool, shape: &Shape) -> E {
    let side = shape.composer_side_padding;
    let this = this.mx(px(side - BESIDE_COMPOSER_ROWS));
    match leads {
        true => this,
        false => this.pl(px((BESIDE_COMPOSER_ROWS - side).max(0.))),
    }
}

/// The composer block's `px_3`.
const BESIDE_COMPOSER_ROWS: f32 = 12.;

/// Where a panel over the message field stands: at the end its button is at.
/// With no room for it there it starts at the bar's left edge.
pub(in crate::ui) fn over_emoji_button(panel: AnyElement, shape: &Shape) -> Div {
    let seat = div().absolute().left(px(8.)).bottom(relative(1.)).pb_1();
    match shape.composer_emoji_place {
        EmojiPlace::First => seat.child(panel),
        EmojiPlace::Last => seat
            .right(px(8.))
            .flex()
            .child(div().flex_1().min_w_0())
            .child(div().flex_none().child(panel)),
    }
}

/// The one action of the bar in the message field's place (Join, Start,
/// Unblock): a button in the bar, or the bar itself.
pub(in crate::ui) fn bottom_action(button: Button, shape: &Shape, theme: &Theme) -> Button {
    match shape.bottom_bar_action {
        BottomAction::Button => button
            .primary()
            .rounded(action_rounding(shape))
            .w_full()
            .max_w(px(360.)),
        BottomAction::Bar => button
            .ghost()
            .size_full()
            .rounded(match shape.at.look {
                Look::Lines => ButtonRounded::None,
                Look::Cards => action_rounding(shape),
            })
            .text_color(theme.primary)
            .font_semibold(),
    }
}

/// The bar around the button: 12 on every side, or the style's height. A
/// sentence over the button makes it higher.
pub(in crate::ui) fn bottom_box<E: Styled>(this: E, shape: &Shape) -> E {
    match (shape.bottom_bar_action, shape.bottom_bar_height) {
        (BottomAction::Button, None) => this.p_3(),
        (BottomAction::Button, Some(height)) => {
            // The button of 32 with the line over the bar.
            let around = ((height - 33.) / 2.).max(0.);
            this.px_3().py(px(around)).min_h(px(height))
        }
        (BottomAction::Bar, _) => this,
    }
}

/// A sentence over that button. A bar that is its button has no space of its
/// own, so there the sentence brings it: 12, or as much as a card's corner
/// cuts into it.
pub(in crate::ui) fn bottom_sentence<E: Styled>(this: E, shape: &Shape, theme: &Theme) -> E {
    match shape.bottom_bar_action {
        BottomAction::Button => this,
        BottomAction::Bar => {
            let around = (card_in(shape, theme) * IN_CORNER + px(4.)).max(px(12.));
            this.w_full().px(around).pt(around)
        }
    }
}

/// How far a round corner cuts into its box, for each pixel of it.
const IN_CORNER: f32 = 0.293;

/// The button in that bar; as the bar itself it has the bar's whole height,
/// which is the channel's bar's where the style names none.
pub(in crate::ui) fn bottom_button(button: Button, shape: &Shape, cx: &App) -> AnyElement {
    let button = bottom_action(button, shape, cx.theme());
    match shape.bottom_bar_action {
        BottomAction::Button => button.into_any_element(),
        BottomAction::Bar => {
            let height = shape.bottom_bar_height.unwrap_or(shape.channel_bar_height);
            div()
                .w_full()
                .h(px(height - line_over(shape)))
                .child(button)
                .into_any_element()
        }
    }
}

/// The search field in the newsfeed's compact bar, a kit input.
fn compact_bar_field(controls: ControlSize) -> f32 {
    match controls {
        ControlSize::Medium => 40.,
        ControlSize::Small => 24.,
    }
}

/// How far a tinted bar sits in from its card's edge.
const TINT_INSET: f32 = 6.;

fn tile<E: Styled>(this: E, shape: &Shape, theme: &Theme) -> E {
    this.m(px(TINT_INSET))
        .rounded((card_in(shape, theme) - px(TINT_INSET)).max(px(0.)))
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
        let shape = self.shape();
        match shape.at.look {
            Look::Lines => line(this, at, cx.theme()),
            Look::Cards => tile(this, &shape, cx.theme()),
        }
    }

    /// A coloured bar with no line in Classic (the call bars): as it is,
    /// or the rounded tile in its card.
    pub(in crate::ui) fn tinted_tile_frame<E: Styled>(&self, this: E, cx: &App) -> E {
        let shape = self.shape();
        match shape.at.look {
            Look::Lines => this,
            Look::Cards => tile(this, &shape, cx.theme()),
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
                let inset = px(self.shape().header_side_padding);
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
        let m = self.shape();
        match self.look() {
            Look::Lines => this,
            Look::Cards => this
                .pl(px(m.header_side_padding))
                .pb(px(m.pinned_bar_padding().1 + PINNED_CARD_FOOT)),
        }
    }

    /// The card the bars gather in: a pill's fill, edge and shadow, or its
    /// glass. Classic has none, so it returns `this`.
    pub(in crate::ui) fn stack_card<E: Styled + FluentBuilder>(&self, this: E, cx: &App) -> E {
        let chrome = self.chrome();
        match chrome.shape.at.look {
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
        let m = self.shape();
        let has_glass = self.card_glass(cx).is_some();
        let pane_bg = if has_glass {
            transparent_black()
        } else {
            theme.background
        };

        match chrome.shape.at.look {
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
                let gutter = chrome.shape.card_margin;
                let bar_gap = chrome.shape.card_gap;
                let header_h = m.newsfeed_header_height();
                let compact_h = if compact_bar.is_some() {
                    compact_bar_field(m.controls)
                        + m.controls.icon_button()
                        + 2. * m.header_vertical_padding
                        + m.sidebar_gap
                        + 16.
                } else {
                    0.
                };
                let top_inset = px(gutter + header_h + compact_h + bar_gap + 6.);
                let inset = px(m.header_side_padding);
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
pub(in crate::ui) fn action_rounding(shape: &Shape) -> ButtonRounded {
    match shape.at.look {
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
pub(in crate::ui) fn notice_corners<E: Styled>(this: E, shape: &Shape) -> E {
    match shape.at.look {
        Look::Lines => this.rounded_md(),
        Look::Cards => this.rounded(px(NOTICE_RADIUS)),
    }
}

/// Web K's `$border-radius`.
const NOTICE_RADIUS: f32 = 12.;
