//! Appearance › Layout: the picker between Classic and Floating, shared by
//! the Settings card, which adds the imported styles (`style_rows.rs`), and
//! the onboarding card. A click writes the pref through `set_appearance`, so
//! the two cards and the pref cannot disagree
//! (docs/decisions/floating-layout.md).

use super::*;
use crate::ui::chrome::miniature::miniature;
use gpui_kit::component::radio::{Radio, RadioGroup};
use quill::density::Density;
use quill::layout_style::{LayoutStyle, Look};
use quill::settings::WallpaperSource;
use quill::style::{Shape, built_in};
use std::sync::Arc;

/// The two options, in the order they are shown.
pub(super) const OPTIONS: [LayoutStyle; 2] = [LayoutStyle::Classic, LayoutStyle::Floating];

/// The preview's size in a tile: Settings' tiles, and the onboarding
/// card's larger ones, which carry the card.
pub(super) const PREVIEW: gpui_kit::Size<Pixels> = gpui_kit::Size {
    width: px(160.),
    height: px(100.),
};
pub(in crate::ui) const ONBOARDING_PREVIEW: gpui_kit::Size<Pixels> = gpui_kit::Size {
    width: px(232.),
    height: px(145.),
};

/// Room for two lines of a tile's description.
const ABOUT_LINES: Pixels = px(32.);

/// A tile's padding around the radio, the preview and the text.
const TILE_PAD: Pixels = px(10.);

/// What a tile of the picker stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LayoutChoice {
    Layout(LayoutStyle),
    /// An imported style, by its name.
    Style(String),
}

/// One tile of the picker.
pub(super) struct LayoutTile {
    pub(super) choice: LayoutChoice,
    pub(super) selector: SharedString,
    pub(super) name: SharedString,
    pub(super) about: SharedString,
    /// What its preview is drawn from; none for a file that cannot be used.
    pub(super) shape: Option<Arc<Shape>>,
}

impl LayoutTile {
    pub(super) fn built_in(style: LayoutStyle) -> Self {
        let (about, look) = match style {
            LayoutStyle::Classic => (tr(keys::Q_PREFS_LAYOUT_CLASSIC_ABOUT), Look::Lines),
            LayoutStyle::Floating => (tr(keys::Q_PREFS_LAYOUT_FLOATING_ABOUT), Look::Cards),
        };
        Self {
            choice: LayoutChoice::Layout(style),
            selector: tile_selector(style).into(),
            name: layout_name(style).into(),
            about: about.into(),
            shape: Some(built_in(look, Density::Standard).clone()),
        }
    }
}

pub(super) fn layout_name(style: LayoutStyle) -> &'static str {
    match style {
        LayoutStyle::Classic => tr(keys::Q_PREFS_LAYOUT_CLASSIC),
        LayoutStyle::Floating => tr(keys::Q_PREFS_LAYOUT_FLOATING),
    }
}

/// The test selector of an option's tile.
pub(in crate::ui) fn tile_selector(style: LayoutStyle) -> &'static str {
    match style {
        LayoutStyle::Classic => "layout-option-classic",
        LayoutStyle::Floating => "layout-option-floating",
    }
}

impl QuillApp {
    /// Classic and Floating, as the onboarding card shows them.
    pub(in crate::ui) fn layout_picker(
        &self,
        preview: gpui_kit::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = LayoutChoice::Layout(self.layout_choice());
        let tiles = OPTIONS.map(LayoutTile::built_in).into();
        self.layout_tiles(preview, tiles, &chosen, cx)
    }

    /// The tiles, each a radio, a `preview`-sized drawing, its name
    /// and one line about it inside one outlined tile, as a radio group:
    /// Tab reaches it, the arrows move the choice.
    pub(super) fn layout_tiles(
        &self,
        preview: gpui_kit::Size<Pixels>,
        tiles: Vec<LayoutTile>,
        chosen: &LayoutChoice,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let selected = tiles.iter().position(|tile| tile.choice == *chosen);
        let choices: Vec<LayoutChoice> = tiles.iter().map(|tile| tile.choice.clone()).collect();
        let radios = tiles.into_iter().map(|tile| {
            let ring = if tile.choice == *chosen {
                theme.primary
            } else {
                theme.border
            };
            let label = match &tile.choice {
                LayoutChoice::Layout(_) => tile.name.clone(),
                // Their line says what the preview shows a sighted person.
                LayoutChoice::Style(_) => format!("{}. {}", tile.name, tile.about).into(),
            };
            let selector = tile.selector.to_string();
            let picture = match &tile.shape {
                Some(shape) => miniature(shape, preview, &theme),
                None => div()
                    .w(preview.width)
                    .h(preview.height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme.muted)
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .large()
                            .text_color(theme.muted_foreground),
                    ),
            };
            Radio::new(tile.selector.clone())
                .accessibility_label(label)
                // The tile: the radio leads inside it, beside the preview.
                .p(TILE_PAD)
                .rounded(theme.radius_lg)
                .border_2()
                .border_color(ring)
                .child(
                    div()
                        .debug_selector(move || selector)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .w(preview.width)
                        .child(
                            div()
                                .rounded(theme.radius)
                                .overflow_hidden()
                                .border_1()
                                .border_color(theme.border)
                                .child(picture),
                        )
                        .child(
                            div()
                                .pt_1()
                                .text_sm()
                                .font_medium()
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(tile.name),
                        )
                        .child(
                            div()
                                // Two lines either way, so the tiles match.
                                .min_h(ABOUT_LINES)
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(tile.about),
                        ),
                )
        });
        RadioGroup::horizontal("appearance-layout")
            // A centred parent would shrink the group to one tile's width.
            .w_full()
            .selected_index(selected)
            .children(radios)
            .on_click(cx.listener(move |this, &ix, _, cx| match choices.get(ix) {
                Some(LayoutChoice::Layout(layout)) => this.choose_layout(*layout, cx),
                Some(LayoutChoice::Style(name)) => this.choose_style(name.clone(), cx),
                None => {}
            }))
            .into_any_element()
    }

    /// Floating over a flat background is cards on one colour: with
    /// Floating chosen and no wallpaper set, one quiet row offers the
    /// account's Telegram wallpaper. Derived, no state of its own:
    /// accepting sets the wallpaper and the row's condition is gone;
    /// declining is not pressing it. `onboarding` adds that the wallpaper
    /// arrives after sign-in.
    pub(in crate::ui) fn layout_wallpaper_offer(
        &self,
        onboarding: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let wanted = self.layout_choice() == LayoutStyle::Floating
            && !self.appearance.disable_chat_wallpaper
            && self.appearance.wallpaper == WallpaperSource::Theme
            && self.theme_wallpaper().is_none();
        if !wanted {
            return None;
        }
        // A pattern for an account that never changed its background (or
        // before sign-in, when none is known); its own wallpaper otherwise.
        let dark = cx.theme().is_dark();
        let label = match self.account_telegram_wallpaper(dark) {
            None | Some(super::super::wallpaper::Wallpaper::Pattern { .. }) => {
                keys::Q_PREFS_LAYOUT_WALLPAPER_USE_PATTERN
            }
            Some(_) => keys::Q_PREFS_LAYOUT_WALLPAPER_USE_YOURS,
        };
        let muted = cx.theme().muted_foreground;
        // Settings: the note beside its button. Onboarding: one centred
        // block under the tiles, the note over the button.
        let hint = div()
            .flex()
            .flex_col()
            .min_w_0()
            .text_xs()
            .text_color(muted)
            .map(|hint| match onboarding {
                true => hint.items_center().text_center(),
                false => hint.flex_1().gap_0p5(),
            })
            .child(tr(keys::Q_PREFS_LAYOUT_WALLPAPER_HINT))
            .when(onboarding, |hint| {
                hint.child(tr(keys::Q_FIRST_RUN_STYLE_WALLPAPER_LATER))
            });
        Some(
            div()
                .debug_selector(|| "layout-wallpaper-offer".into())
                .w_full()
                .flex()
                .items_center()
                .map(|row| match onboarding {
                    true => row.flex_col().gap_2(),
                    false => row.gap_3(),
                })
                .child(hint)
                .child(
                    Button::new("layout-wallpaper-use")
                        .outline()
                        .small()
                        .label(tr(label))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_appearance(cx, |appearance| {
                                appearance.wallpaper = WallpaperSource::Telegram;
                                appearance.disable_chat_wallpaper = false;
                            });
                        })),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "layout_tests.rs"]
mod tests;
