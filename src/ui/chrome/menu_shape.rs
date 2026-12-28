//! Floating menus wear Web K's shape: `.btn-menu` in tweb's
//! `scss/partials/_button.scss` is `$border-radius-medium` (16px) with
//! `0 0 10px rgba(0, 0, 0, .15)` in both themes, and its rows clip to the
//! corners. Classic menus keep the kit's.
//!
//! In dark the cards are near black, the menu's own fill is too, and a 15%
//! black shadow does not show on them, so a menu would merge with the card
//! under it. Web K's dark menu is lighter than its columns; here the menu
//! takes a fill a step lighter than the cards, a faint light edge and a
//! deeper shadow.
//!
//! Every window notes its look (`QuillApp::note_window_width`) before it
//! builds anything else, and a menu reads the look of the window it is in:
//! its shape here, its entrance in `menu_pop`.

use gpui_kit::component::popover_shape::{MenuEnter, PopoverShape, PopoverShapeHook};
use gpui_kit::component::theme::Theme;
use gpui_kit::*;
use quill::density::Density;
use quill::layout_style::Look;
use quill::style::{Shape, built_in};
use std::collections::HashMap;

/// The corner of the kit's own popovers in Floating: Web K's, as Floating's
/// menus have it. A style file changes Quill's menus alone (`menu_surface`).
fn popover_radius(look: Look, cx: &App) -> Pixels {
    let corner = built_in(look, Density::Standard).menu_corner;
    match cx.try_global::<Theme>() {
        Some(theme) => super::list_parts::corner(corner, theme),
        None => px(DIALOG_RADIUS),
    }
}

/// A dialog's corner before there is a theme.
const DIALOG_RADIUS: f32 = 16.;

/// What menus and dialogs take from the window they are in.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    look: Look,
    /// `Shape::card_corner`: a dialog is rounded as the cards around it.
    card_corner: f32,
}

/// Each open window's look, as its last frame noted it.
#[derive(Default)]
struct WindowLooks(HashMap<WindowId, Drawn>);

impl Global for WindowLooks {}

/// What `window` last drew: `None` (Classic's shape) until it has.
fn drawn_in(window: &Window, cx: &App) -> Option<Drawn> {
    cx.try_global::<WindowLooks>()?
        .0
        .get(&window.window_handle().window_id())
        .copied()
}

/// Web K's menu shadow; deeper in dark, where its 15% black would not show.
pub(in crate::ui) fn menu_shadow(dark: bool) -> Vec<BoxShadow> {
    if dark {
        return vec![BoxShadow {
            color: hsla(0., 0., 0., 0.55),
            offset: point(px(0.), px(4.)),
            blur_radius: px(18.),
            spread_radius: px(0.),
            inset: false,
        }];
    }
    vec![BoxShadow {
        color: hsla(0., 0., 0., 0.15),
        offset: point(px(0.), px(0.)),
        blur_radius: px(10.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// How much lighter a dark menu is than the theme's popover fill.
const DARK_MENU_LIFT: f32 = 0.10;

/// The dark menu's fill and edge (`None, None` in light).
fn dark_surface(cx: &App) -> (Option<Hsla>, Option<Hsla>) {
    match cx.try_global::<Theme>() {
        Some(theme) if theme.is_dark() => {
            let base = theme.popover;
            let fill = hsla(base.h, base.s, (base.l + DARK_MENU_LIFT).min(1.), 1.);
            (Some(fill), Some(hsla(0., 0., 1., 0.10)))
        }
        _ => (None, None),
    }
}

/// The shape menus in `window` take: `Some` in Floating.
pub(in crate::ui) fn menu_shape(window: &Window, cx: &App) -> Option<PopoverShape> {
    let drawn = drawn_in(window, cx)?;
    let shape = menu_shape_in(drawn.look, cx)?;
    Some(PopoverShape {
        dialog_radius: dialog_radius(drawn.card_corner, cx),
        ..shape
    })
}

/// The shape menus take in a window with this look.
pub(in crate::ui) fn menu_shape_in(look: Look, cx: &App) -> Option<PopoverShape> {
    match look {
        Look::Lines => None,
        Look::Cards => {
            let (fill, edge) = dark_surface(cx);
            Some(PopoverShape {
                radius: popover_radius(look, cx),
                shadow: menu_shadow(edge.is_some()),
                fill,
                edge,
                enter: MenuEnter::Pop,
                dialog_radius: dialog_radius(built_in(look, Density::Standard).card_corner, cx),
                section_radius: px(SECTION_RADIUS),
            })
        }
    }
}

/// A settings group's corners: Web K's `$border-radius-medium` (16).
/// Its sections are rounder (`$section-rounded-border-radius`, 24) but
/// run edge to edge; Quill's group holds rows inset by 4 pt whose hover
/// fill has its own small radius, and 16 keeps the two concentric.
const SECTION_RADIUS: f32 = 16.;

/// A dialog's corners in a window with these cards: the card radius, so a
/// box over the wallpaper is rounded as the cards around it (Web K's
/// popups are rounder still, `--popup-border-radius: 2.5rem`).
fn dialog_radius(card_corner: f32, cx: &App) -> Pixels {
    match cx.try_global::<Theme>() {
        Some(theme) => theme.radius * card_corner,
        None => px(DIALOG_RADIUS),
    }
}

/// How menus in a window with this look enter.
pub(in crate::ui) fn menu_entrance(look: Look) -> MenuEnter {
    match look {
        Look::Cards => MenuEnter::Pop,
        Look::Lines => MenuEnter::FadeSlide,
    }
}

/// `window` is about to draw with `shape`; the kit's popovers ask
/// through the same answer. A window seen for the first time drops the
/// looks of windows that have closed.
pub(in crate::ui) fn note_drawn_window(window: WindowId, shape: &Shape, cx: &mut App) {
    let drawn = Drawn {
        look: shape.at.look,
        card_corner: shape.card_corner,
    };
    if !cx.has_global::<PopoverShapeHook>() {
        cx.set_global(PopoverShapeHook(menu_shape));
    }
    let known = cx
        .try_global::<WindowLooks>()
        .and_then(|looks| looks.0.get(&window).copied());
    match known {
        Some(known) if known == drawn => {}
        Some(_) => {
            cx.default_global::<WindowLooks>().0.insert(window, drawn);
        }
        None => {
            let open: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
            let looks = &mut cx.default_global::<WindowLooks>().0;
            looks.retain(|id, _| open.contains(id));
            looks.insert(window, drawn);
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "menu_shape_tests.rs"]
mod tests;
