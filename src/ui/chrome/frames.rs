//! The frames of the chat list column, the side panels, the chat header
//! and the composer: Classic's lines, or Floating's cards and pills
//! (docs/decisions/floating-layout.md).
//! Every call site passes its element through here, so the two layouts
//! cannot drift apart at one site.
//!
//! A card clips its content to its rounded shape ([`card_clip`],
//! docs/decisions/rounded-content-masks.md), so a hovered row at the
//! bottom corner or a profile cover is cut by the card's corners.

use super::radius::card_in;
use gpui_kit::component::Size;
use gpui_kit::component::theme::Theme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::layout_style::{Chrome, Edge, Elevation, Look};

/// The chat list column's own frame, inside its slot: Classic's right
/// border, or a card's rounded fill (none over glass: the slot's card
/// draws the lens, `glass`).
pub(in crate::ui) fn list_frame<E: Styled + FluentBuilder>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> E {
    match chrome.shape.at.look {
        Look::Lines => this
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.sidebar),
        Look::Cards => surface(this, chrome, theme, glass),
    }
}

/// A side panel's frame: Classic's left border, or a card's rounded fill
/// (none over glass: the panels' card draws the lens).
pub(in crate::ui) fn panel_frame<E: Styled + FluentBuilder>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> E {
    match chrome.shape.at.look {
        Look::Lines => this
            .border_l_1()
            .border_color(theme.border)
            .bg(theme.sidebar),
        Look::Cards => surface(this, chrome, theme, glass),
    }
}

/// The folder rail's frame (the Left folder layout): Classic's fill and
/// right border; over cards the rail and the chat list are one card, so
/// the rail takes the card's left corners and its edge on its three outer
/// sides, and the list's own edge is the line between them
/// ([`joined_to_rail`]). Over glass the slot's lens is the fill.
pub(in crate::ui) fn rail_frame<E: Styled + FluentBuilder>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> E {
    match chrome.shape.at.look {
        Look::Lines => this
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border),
        Look::Cards => {
            let this = this.rounded_l(card_in(&chrome.shape, theme));
            match (glass, card_edge(chrome, theme)) {
                (Some(_), _) => this,
                (None, Some(edge)) => this
                    .bg(theme.sidebar)
                    .border_l_1()
                    .border_t_1()
                    .border_b_1()
                    .border_color(edge),
                (None, None) => this.bg(theme.sidebar),
            }
        }
    }
}

/// The chat list beside the folder rail: over cards its left corners are
/// square, as the rail holds the card's left end.
pub(in crate::ui) fn joined_to_rail<E: Styled>(this: E, chrome: &Chrome) -> E {
    match chrome.shape.at.look {
        Look::Lines => this,
        Look::Cards => this.rounded_l(px(0.)),
    }
}

/// A column beside the chat list (the forum's topics): Classic's lined
/// column, or a card with the gutter before it, above and below it.
/// `slot` holds the column and takes its width; `column` is the column.
pub(in crate::ui) fn side_column<S, E>(
    slot: S,
    column: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> S
where
    S: Styled + ParentElement + FluentBuilder,
    E: Styled + FluentBuilder + IntoElement,
{
    match chrome.shape.at.look {
        Look::Lines => slot.child(
            column
                .size_full()
                .border_r_1()
                .border_color(theme.border)
                .bg(theme.sidebar),
        ),
        Look::Cards => {
            let gutter = px(chrome.shape.card_margin);
            slot.pl(gutter).py(gutter).child(card(
                surface(column.size_full(), chrome, theme, glass),
                chrome,
                theme,
                glass,
            ))
        }
    }
}

/// How far a side panel's rows sit in from its card's edge (the header's
/// `px_3`): its header line and tab strip start there.
const PANEL_INSET: f32 = 12.;

/// The line under a side panel's header: Classic's full-width border, or
/// over cards a hairline inset as the header card's are
/// ([`super::bars::card_divider`]).
pub(in crate::ui) fn panel_header_rule<E: Styled + ParentElement>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
) -> E {
    match chrome.shape.at.look {
        Look::Lines => this.border_b_1().border_color(theme.border),
        Look::Cards => this.relative().child(
            super::bars::card_divider(px(PANEL_INSET), theme)
                .absolute()
                .bottom_0()
                .left_0()
                .right_0(),
        ),
    }
}

/// A side panel's tab strip: as it is in Classic; over cards inset from
/// the card's edge, so its first tab and its underline do not touch it.
pub(in crate::ui) fn panel_strip(strip: AnyElement, chrome: &Chrome) -> AnyElement {
    match chrome.shape.at.look {
        Look::Lines => strip,
        Look::Cards => div().px(px(PANEL_INSET)).child(strip).into_any_element(),
    }
}

/// The edge a card draws, as [`surface`] does: the hairline, the faint
/// light edge of a dark card, or none.
fn card_edge(chrome: &Chrome, theme: &Theme) -> Option<Hsla> {
    match chrome.edge {
        Edge::Hairline => Some(theme.border),
        Edge::None if theme.is_dark() => Some(DARK_CARD_EDGE),
        Edge::None => None,
    }
}

/// The column resize handle: Classic's lights its line on hover; between
/// cards there is no line to light.
pub(in crate::ui) fn resize_handle<E: InteractiveElement>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
) -> E {
    match chrome.shape.at.look {
        Look::Lines => {
            let line = theme.border;
            this.hover(move |style| style.bg(line))
        }
        Look::Cards => this,
    }
}

/// The settings window: Classic's page fill; in Floating no fill of its
/// own, so the window's wallpaper shows in the gutter around its two cards.
pub(in crate::ui) fn settings_frame<E: Styled>(this: E, chrome: &Chrome, theme: &Theme) -> E {
    match chrome.shape.at.look {
        Look::Lines => this.bg(theme.background),
        Look::Cards => {
            let gutter = px(chrome.shape.card_margin);
            this.p(gutter).gap(gutter)
        }
    }
}

/// The settings list inside its card: no line at its edge, and clear on a
/// glass card. Classic keeps the kit sidebar as it is.
pub(in crate::ui) fn settings_list<E: Styled>(this: E, chrome: &Chrome, fill: Hsla) -> E {
    match chrome.shape.at.look {
        Look::Lines => this,
        Look::Cards => this.border_r_0().border_l_0().bg(fill),
    }
}

/// A settings page: as it is in Classic; a card (fill, edge, shadow and
/// clip) in Floating.
pub(in crate::ui) fn page_card<E: Styled + FluentBuilder>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> E {
    match chrome.shape.at.look {
        Look::Lines => this,
        Look::Cards => card(surface(this, chrome, theme, glass), chrome, theme, glass),
    }
}

/// A pill over the history: a card's fill, edge and shadow, or its glass.
/// It does not clip, as the composer's popups hang outside it.
pub(super) fn pill<E: Styled + FluentBuilder>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> E {
    match glass {
        Some(lens) => lens_on(this, chrome, theme, lens),
        None => surface(this, chrome, theme, None)
            .when(chrome.elevation == Elevation::Shadowed, |this| {
                this.shadow(card_shadow(theme))
            }),
    }
}

/// A card's fill and edge, rounded. Over glass it draws neither: the lens
/// is the fill, the rim and the shadow (docs/decisions/glass-effects.md).
pub(super) fn surface<E: Styled + FluentBuilder>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> E {
    let this = this.rounded(card_in(&chrome.shape, theme));
    match glass {
        Some(_) => this,
        None => this.bg(theme.sidebar).map(|this| match chrome.edge {
            Edge::Hairline => this.border_1().border_color(theme.border),
            // A near-black card on a dark wallpaper has no outline of its
            // own and its shadow does not show: a faint light edge keeps it.
            Edge::None if theme.is_dark() => this.border_1().border_color(DARK_CARD_EDGE),
            Edge::None => this,
        }),
    }
}

/// How wide a card's edge is drawn (`surface`): a hairline, or none.
pub(in crate::ui) fn edge_width(chrome: &Chrome, theme: &Theme) -> Pixels {
    match chrome.edge {
        Edge::Hairline => px(1.),
        Edge::None if theme.is_dark() => px(1.),
        Edge::None => px(0.),
    }
}

/// The edge of a dark card over the wallpaper.
pub(super) const DARK_CARD_EDGE: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 1.,
    a: 0.12,
};

/// The glass of a card, rounded as the card.
fn lens_on<E: Styled>(this: E, chrome: &Chrome, theme: &Theme, lens: &LensStyle) -> E {
    this.rounded(card_in(&chrome.shape, theme))
        .backdrop_glass(Some(*lens))
}

/// The card around a slot's content: its shadow (or its glass), its
/// corners and its clip. Classic has no card, so it returns `this`
/// unchanged. The lens sits here, outside the slot's cached view, so it
/// reads the window's backdrop.
pub(in crate::ui) fn card<E: Styled + FluentBuilder>(
    this: E,
    chrome: &Chrome,
    theme: &Theme,
    glass: Option<&LensStyle>,
) -> E {
    match chrome.shape.at.look {
        Look::Lines => this,
        Look::Cards => card_clip(match glass {
            Some(lens) => lens_on(this, chrome, theme, lens),
            None => this
                .rounded(card_in(&chrome.shape, theme))
                .when(chrome.elevation == Elevation::Shadowed, |this| {
                    this.shadow(card_shadow(theme))
                }),
        }),
    }
}

/// A card's clip: its content is cut by its rounded corners.
pub(in crate::ui) fn card_clip<E: Styled>(this: E) -> E {
    this.overflow_hidden().clip_rounded()
}

/// A card's shadow over the wallpaper: a soft, close one and a wider,
/// fainter one (Web K's `--menu-box-shadow` family, in the theme's ink).
pub(in crate::ui) fn card_shadow(theme: &Theme) -> Vec<BoxShadow> {
    let ink = if theme.is_dark() { 0.32 } else { 0.12 };
    vec![
        BoxShadow {
            color: hsla(0., 0., 0., ink),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
            inset: false,
        },
        BoxShadow {
            color: hsla(0., 0., 0., ink * 0.6),
            offset: point(px(0.), px(4.)),
            blur_radius: px(16.),
            spread_radius: px(0.),
            inset: false,
        },
    ]
}

/// The surface the hidden column peeks in on: kit's sheet surface (the
/// sidebar fill with the overlay shadow), or, where the slot inside draws
/// the list card, a deeper shadow behind that card: the drawer stands over
/// the chat, not beside it (Web K's sliding left column). `blocks`: what
/// is drawn occludes, and the card's margin does not.
pub(in crate::ui) fn peek_surface<E>(this: E, chrome: &Chrome, theme: &Theme, blocks: bool) -> E
where
    E: Styled + ParentElement + FluentBuilder + InteractiveElement,
{
    match chrome.shape.at.look {
        Look::Lines => this
            .bg(theme.sidebar)
            .shadow_xl()
            .when(blocks, |this| this.occlude()),
        Look::Cards => {
            let gutter = px(chrome.shape.card_margin);
            this.child(
                div()
                    .absolute()
                    .top(gutter)
                    .bottom(gutter)
                    .left(gutter)
                    .right_0()
                    .rounded(card_in(&chrome.shape, theme))
                    .shadow(drawer_shadow(theme))
                    .when(blocks, |this| this.occlude()),
            )
        }
    }
}

/// The held drawer's shadow: wider and darker than a card's.
fn drawer_shadow(theme: &Theme) -> Vec<BoxShadow> {
    let ink = if theme.is_dark() { 0.6 } else { 0.28 };
    vec![BoxShadow {
        color: hsla(0., 0., 0., ink),
        offset: point(px(4.), px(8.)),
        blur_radius: px(32.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// The scrim over the chat behind the held drawer at `shown` of its
/// slide: Floating's (Web K's dimmed chat behind the left column), none in
/// Classic, whose sheet keeps its own shadow.
pub(in crate::ui) fn drawer_scrim(chrome: &Chrome, shown: f32) -> Option<Hsla> {
    match chrome.shape.at.look {
        Look::Lines => None,
        Look::Cards => Some(black().opacity(DRAWER_SCRIM * shown.clamp(0., 1.))),
    }
}

/// How dark the drawer's scrim gets once the drawer is in.
const DRAWER_SCRIM: f32 = 0.32;

/// The main window's "Quill" caption: Classic's label; in Floating none,
/// as Web K's window has no name over the wallpaper. An empty element
/// keeps its place, so the strip's buttons stay at its far end.
pub(in crate::ui) fn app_caption(label: AnyElement, strip: Look) -> AnyElement {
    match strip {
        Look::Lines => label,
        Look::Cards => div().into_any_element(),
    }
}

/// How the title strip's own buttons (Search) sit over the window: bare
/// on Classic's strip; in Floating, where the wallpaper runs under the
/// strip, on a pill of the cards' fill or glass, so they read over any
/// wallpaper. The update button beside them is a pill of its own and
/// stays outside.
#[derive(Clone)]
pub(in crate::ui) struct StripActions {
    chrome: Chrome,
    glass: Option<LensStyle>,
}

impl StripActions {
    pub(in crate::ui) fn new(chrome: Chrome, glass: Option<LensStyle>) -> Self {
        Self { chrome, glass }
    }

    /// The size of the strip's buttons for the density's `control` size
    /// ([`strip_action_fit`]).
    pub(in crate::ui) fn button_size(&self, control: Size) -> Size {
        strip_action_fit(self.chrome.shape.at.look, control).button
    }

    pub(in crate::ui) fn frame<E: Styled + FluentBuilder>(
        self,
        this: E,
        control: Size,
        theme: &Theme,
    ) -> E {
        match self.chrome.shape.at.look {
            Look::Lines => this,
            Look::Cards => {
                let fit = strip_action_fit(Look::Cards, control);
                pill(this, &self.chrome, theme, self.glass.as_ref())
                    .rounded_full()
                    .px(fit.inset_x)
                    .py(fit.inset_y)
                    .mr_2()
            }
        }
    }
}

/// How the strip's buttons fit their Floating pill: the buttons' size and
/// the pill's inset around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) struct StripActionFit {
    pub(in crate::ui) button: Size,
    pub(in crate::ui) inset_x: Pixels,
    pub(in crate::ui) inset_y: Pixels,
}

/// The strip's buttons at the density's `control` size, which is as tall
/// as the strip less its line (32 px in a 34 px strip, 24 in 26). Classic
/// draws them bare at that size. Floating's pill adds a 1 px edge, so at
/// that size the pill filled the strip edge to edge: the buttons go one
/// size down and the pill keeps a margin in the strip and an inset around
/// them (30 px in 34; 22 px in the compact 26 px strip, where only the
/// sides have room for an inset).
pub(in crate::ui) fn strip_action_fit(look: Look, control: Size) -> StripActionFit {
    match (look, control) {
        (Look::Lines, control) => StripActionFit {
            button: control,
            inset_x: px(0.),
            inset_y: px(0.),
        },
        (Look::Cards, Size::Large | Size::Medium | Size::Size(_)) => StripActionFit {
            button: Size::Small,
            inset_x: px(2.),
            inset_y: px(2.),
        },
        (Look::Cards, Size::Small | Size::XSmall) => StripActionFit {
            button: Size::XSmall,
            inset_x: px(2.),
            inset_y: px(0.),
        },
    }
}

/// The title strip's fill and lower edge: the frame's in Classic; in
/// Floating neither, so the window's wallpaper runs under the strip as it
/// does under the cards. Applied after the frame's own, so it only ever
/// takes them away.
pub(in crate::ui) fn title_strip<E: Styled>(this: E, strip: Look) -> E {
    match strip {
        Look::Lines => this,
        Look::Cards => this.border_b_0().bg(transparent_black()),
    }
}

/// Top safe-area spacer replacing the desktop title bar in the embedded
/// browser website demo so content clears the laptop bezel notch.
#[cfg(target_arch = "wasm32")]
pub(in crate::ui) fn wasm_notch_inset(strip: Look, theme: &Theme) -> AnyElement {
    match strip {
        Look::Cards => div().id("wasm-notch-inset").flex_none().h(px(8.)),
        Look::Lines => div()
            .id("wasm-notch-inset")
            .flex_none()
            .h(px(16.))
            .w_full()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border),
    }
    .into_any_element()
}
