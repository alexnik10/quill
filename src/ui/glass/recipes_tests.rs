//! The limits on every recipe, in the light and dark themes:
//!
//! - over a mid grey (mixed content behind the labels), primary text
//!   keeps 4.5:1 and secondary text and icons 2.4:1;
//! - over a flat pure black or pure white backdrop, primary text keeps
//!   2:1. This is the price of the liquid look Idan picked (2026-11-25):
//!   dark glass over a white photo is the weak case
//!   (docs/decisions/glass-effects.md, "Recipes");
//! - media glass, which sits over video that can be a flat white frame,
//!   keeps the full rule over pure black and white. A role that holds
//!   only icons keeps 3:1.
//!
//! (High contrast never draws glass: it resolves to the solid look,
//! `quill::glass::resolve`.)

use super::*;

impl GlassRole {
    /// Whether the role carries text (4.5:1) or only icons (3:1).
    fn holds_text(self) -> bool {
        self != GlassRole::MediaIcon
    }

    fn is_media(self) -> bool {
        is_media(self)
    }

    const ALL: [GlassRole; 9] = [
        GlassRole::Menu,
        GlassRole::Panel,
        GlassRole::Card,
        GlassRole::Control,
        GlassRole::MediaIcon,
        GlassRole::MediaText,
        GlassRole::Bar,
        GlassRole::Selection,
        GlassRole::Highlight,
    ];
}

/// The labels a recipe has to keep readable: primary text and the
/// secondary text and icons.
#[derive(Clone, Copy, Debug)]
struct Labels {
    primary: Hsla,
    secondary: Hsla,
}

/// The labels `role` draws in a theme.
fn labels(role: GlassRole, colors: &ThemeColor) -> Labels {
    match role {
        GlassRole::Menu | GlassRole::Panel => Labels {
            primary: colors.popover_foreground,
            secondary: colors.muted_foreground,
        },
        GlassRole::Control => Labels {
            primary: colors.foreground,
            secondary: colors.muted_foreground,
        },
        GlassRole::Bar | GlassRole::Card => Labels {
            primary: colors.sidebar_foreground,
            secondary: colors.muted_foreground,
        },
        GlassRole::MediaIcon => Labels {
            primary: gpui_kit::white(),
            secondary: gpui_kit::white(),
        },
        GlassRole::MediaText => Labels {
            primary: gpui_kit::white(),
            secondary: Hsla {
                a: 0.8,
                ..gpui_kit::white()
            },
        },
        GlassRole::Selection => Labels {
            primary: colors.foreground,
            secondary: colors.muted_foreground,
        },
        GlassRole::Highlight => Labels {
            primary: colors.popover_foreground,
            secondary: colors.muted_foreground,
        },
    }
}

/// The colour the middle of the glass settles to over a flat `backdrop`:
/// the frost mixes the tint over it in the sRGB-encoded space the optics
/// work in; tinted glass is its own colour.
fn settled_over(style: &LensStyle, backdrop: Rgba) -> Rgba {
    let tint = Rgba::from(style.color);
    match style.material {
        LensMaterial::Tinted { .. } => Rgba { a: 1.0, ..tint },
        LensMaterial::Clear { frost, .. } => {
            let mix = |b: f32, t: f32| b + (t - b) * frost.clamp(0.0, 1.0);
            Rgba {
                r: mix(backdrop.r, tint.r),
                g: mix(backdrop.g, tint.g),
                b: mix(backdrop.b, tint.b),
                a: 1.0,
            }
        }
    }
}

/// WCAG contrast of `fg` (blended over `bg` by its alpha) against `bg`.
fn contrast(fg: Hsla, bg: Rgba) -> f32 {
    let fg = Rgba::from(fg);
    let blend = |f: f32, b: f32| b + (f - b) * fg.a.clamp(0.0, 1.0);
    let shown = Rgba {
        r: blend(fg.r, bg.r),
        g: blend(fg.g, bg.g),
        b: blend(fg.b, bg.b),
        a: 1.0,
    };
    let (a, b) = (luminance(shown), luminance(bg));
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

fn luminance(color: Rgba) -> f32 {
    let channel = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

fn grey(v: f32) -> Rgba {
    Rgba {
        r: v,
        g: v,
        b: v,
        a: 1.0,
    }
}

/// The backdrops a role is held over, each with the floors for its
/// primary and secondary labels.
fn backdrops(role: GlassRole) -> Vec<(&'static str, Rgba, f32, f32)> {
    let full = if role.holds_text() { 4.5 } else { 3.0 };
    if !role.is_media() {
        return vec![
            ("mid grey", grey(0.5), full, 2.4),
            ("black", grey(0.0), 2.0, 0.0),
            ("white", grey(1.0), 2.0, 0.0),
        ];
    }
    vec![
        ("mid grey", grey(0.5), full, 3.0),
        ("black", grey(0.0), full, 3.0),
        ("white", grey(1.0), full, 3.0),
    ]
}

/// The recipes at their reference dials keep the floors. The shipped
/// defaults (Idan's tuned look, 2026-12-11) are clearer than that and fall
/// below them over flat white or mid grey: his choice, recorded in
/// docs/decisions/glass-effects.md, "Tuning".
fn check(theme: &str, colors: &ThemeColor) {
    let mut failures = Vec::new();
    for role in GlassRole::ALL {
        let style = recipe(role, colors, &GlassTuning::reference());
        let labels = labels(role, colors);
        for (name, backdrop, primary_floor, secondary_floor) in backdrops(role) {
            let glass = settled_over(&style, backdrop);
            let primary = contrast(labels.primary, glass);
            let secondary = contrast(labels.secondary, glass);
            if primary < primary_floor {
                failures.push(format!(
                    "{theme} {role:?} over {name}: primary {primary:.2}:1"
                ));
            }
            if secondary < secondary_floor {
                failures.push(format!(
                    "{theme} {role:?} over {name}: secondary {secondary:.2}:1"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn every_recipe_keeps_its_labels_readable_in_light() {
    check("light", &ThemeColor::light());
}

#[test]
fn every_recipe_keeps_its_labels_readable_in_dark() {
    check("dark", &ThemeColor::dark());
}

/// Floating's cards run the window's height: their rim light stays below
/// a menu's, or the edge reads as a glowing frame.
#[test]
fn a_card_keeps_a_quieter_rim_than_a_menu() {
    for colors in [ThemeColor::light(), ThemeColor::dark()] {
        let card = recipe(GlassRole::Card, &colors, &GlassTuning::default());
        let menu = recipe(GlassRole::Menu, &colors, &GlassTuning::default());
        assert!(card.tune.rim < menu.tune.rim && card.tune.fresnel < menu.tune.fresnel);
    }
}

/// The solid selected tab's label stays readable on its accent-leaning
/// capsule.
#[test]
fn the_solid_selection_keeps_its_label_readable() {
    for (theme, colors) in [("light", ThemeColor::light()), ("dark", ThemeColor::dark())] {
        let ratio = contrast(
            colors.tab_active_foreground,
            Rgba::from(selection_fill(&colors)),
        );
        assert!(ratio >= 4.5, "{theme}: {ratio:.2}:1");
    }
}

/// The default dials draw the shipped look; a dial moves every role's
/// value together, and media glass keeps its frost whatever the dial.
#[test]
fn the_dials_scale_the_shipped_look() {
    use quill::glass_tuning::GlassDial;
    fn radial(style: &LensStyle) -> Option<f32> {
        match style.material {
            LensMaterial::Clear {
                bend: LensBend::Radial { amount },
                ..
            } => Some(f32::from(amount)),
            _ => None,
        }
    }
    fn frost(style: &LensStyle) -> Option<f32> {
        match style.material {
            LensMaterial::Clear { frost, .. } => Some(frost),
            LensMaterial::Tinted { .. } => None,
        }
    }
    let colors = ThemeColor::light();
    let shipped = GlassTuning::reference();
    let bent = shipped.with(GlassDial::Bend, 160.0);
    let clear = shipped.with(GlassDial::Frost, 0.0);
    assert_eq!(
        radial(&recipe(GlassRole::Menu, &colors, &shipped)),
        Some(BEND)
    );
    assert_eq!(
        radial(&recipe(GlassRole::Bar, &colors, &shipped)),
        Some(BAR_BEND)
    );
    assert_eq!(
        radial(&recipe(GlassRole::Menu, &colors, &bent)),
        Some(BEND * 2.0)
    );
    assert_eq!(
        radial(&recipe(GlassRole::Card, &colors, &bent)),
        Some(CARD_BEND * 2.0)
    );
    assert_eq!(frost(&recipe(GlassRole::Menu, &colors, &clear)), Some(0.0));
    for role in [GlassRole::MediaText, GlassRole::MediaIcon] {
        assert_eq!(
            frost(&recipe(role, &colors, &clear)),
            frost(&recipe(role, &colors, &shipped)),
        );
    }
}

#[test]
fn the_contrast_arithmetic_matches_wcag() {
    let black = Hsla::from(Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    });
    let white = Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
    assert!((contrast(black, white) - 21.0).abs() < 0.01);
}

#[test]
fn light_glass_menus_stay_bright_and_readable_with_default_tuning() {
    let colors = ThemeColor::light();
    let default = GlassTuning::default();
    for role in [GlassRole::Menu, GlassRole::Panel] {
        let style = recipe(role, &colors, &default);
        let label = labels(role, &colors);
        for (name, backdrop) in [
            ("black", grey(0.0)),
            ("mid grey", grey(0.5)),
            ("white", grey(1.0)),
        ] {
            let glass = settled_over(&style, backdrop);
            assert!(
                luminance(glass) > 0.55,
                "{role:?} over {name} too dark: lum={:.3}",
                luminance(glass)
            );
            let primary = contrast(label.primary, glass);
            let secondary = contrast(label.secondary, glass);
            assert!(
                primary >= 4.5,
                "{role:?} over {name}: primary {primary:.2}:1"
            );
            assert!(
                secondary >= 3.0,
                "{role:?} over {name}: secondary {secondary:.2}:1"
            );
        }
        // Fallback quad alpha (0.55 + 0.45 * frost) stays bright over dark content.
        if let LensMaterial::Clear { frost, .. } = style.material {
            assert!(
                0.55 + 0.45 * frost >= 0.90,
                "{role:?} fallback alpha too translucent: {frost}"
            );
        }
    }
}

#[test]
fn dark_glass_menus_keep_dark_surface_with_default_tuning() {
    let colors = ThemeColor::dark();
    let default = GlassTuning::default();
    for role in [GlassRole::Menu, GlassRole::Panel] {
        let style = recipe(role, &colors, &default);
        let label = labels(role, &colors);
        let over_black = settled_over(&style, grey(0.0));
        assert!(
            luminance(over_black) < 0.20,
            "{role:?} dark mode over black too bright: lum={:.3}",
            luminance(over_black)
        );
        let over_mid = settled_over(&style, grey(0.5));
        assert!(
            contrast(label.primary, over_mid) >= 4.5,
            "{role:?} dark mode over mid grey: primary {:.2}:1",
            contrast(label.primary, over_mid)
        );
    }
}
