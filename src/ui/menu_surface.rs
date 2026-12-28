//! The look of Quill's own pop-up menus (message, chat, archive, folder,
//! story and link menus): the kit popover surface, a hairline border and
//! a soft shadow. They used to wear an accent-coloured border, which read
//! as a stuck focus ring.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::chrome::list_parts;
use crate::ui::chrome::menu_shape::menu_shape_in;
use crate::ui::glass::{GlassRole, GlassSurface as _};
use crate::ui::pressable::{PRESSED, ripple};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::popover_shape::concentric_radius;
use gpui_kit::*;
use quill::layout_style::Look;
use quill::style::{Corner, MenuSizes};

/// What a window's menus are drawn in: its look, and its style's sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MenuLook {
    pub(crate) look: Look,
    pub(crate) sizes: MenuSizes,
}

impl QuillApp {
    pub(crate) fn menu_look(&self) -> MenuLook {
        MenuLook {
            look: self.look(),
            sizes: self.shape().menu_sizes(),
        }
    }
}

pub(crate) trait MenuSurface: Styled + Sized {
    /// Rounded popover surface with the theme's border and a shadow, or
    /// glass while glass effects are on (`ui/glass`). The glass keeps a
    /// clear hairline where the border was, so rows sit where they do on
    /// the solid surface.
    ///
    /// In Floating it takes Web K's shape (`chrome::menu_shape`): the shadow
    /// and rows clipped to the corners. The corners are the style's.
    fn menu_surface(self, menu: MenuLook, cx: &App) -> Self {
        let theme = cx.theme();
        let shape = menu_shape_in(menu.look, cx);
        // Rows whose corners do not fit the menu's are cut by them.
        let clips = shape.is_some() || menu.sizes.row_corner != Corner::Auto;
        let this = self.rounded(menu_radius(menu, cx));
        let this = if clips { this.clip_rounded() } else { this };
        this.border_1()
            .text_color(theme.popover_foreground)
            .glass_or(GlassRole::Menu, cx, |this| match shape {
                Some(shape) => this
                    .border_color(shape.edge.unwrap_or(theme.border))
                    .bg(shape.fill.unwrap_or(theme.popover))
                    .shadow(shape.shadow),
                None => this
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .shadow_lg(),
            })
    }

    /// A panel of menu rows: the surface with the space around its rows.
    fn menu_panel(self, menu: MenuLook, cx: &App) -> Self {
        self.px(px(menu.sizes.side))
            .py(px(menu.sizes.vertical))
            .menu_surface(menu, cx)
    }
}

impl<E: Styled> MenuSurface for E {}

/// The corner radius of a menu (`menu.corner`).
pub(crate) fn menu_radius(menu: MenuLook, cx: &App) -> Pixels {
    match menu.sizes.corner {
        Corner::Round => px(ROUND_MENU),
        corner => list_parts::corner(corner, cx.theme()),
    }
}

/// `round` for a menu, which has no one height to be half of.
const ROUND_MENU: f32 = 24.;

/// The corner radius of a row in a menu (`menu.row.corner`): its own, or
/// concentric with the menu's corners inside them.
pub(crate) fn menu_row_radius(menu: MenuLook, cx: &App) -> Pixels {
    match menu.sizes.row_corner {
        Corner::Auto => {
            let (side, vertical) = menu.sizes.inset();
            concentric_radius(menu_radius(menu, cx), px(side.min(vertical)))
        }
        corner => list_parts::corner(corner, cx.theme()),
    }
}

pub(crate) trait MenuRowShape: Styled + Sized {
    /// The box of a menu row: its height, corners and text, the icon and the
    /// text at the style's places. Its first child is an icon of 16.
    fn menu_row_shape(self, menu: MenuLook, cx: &App) -> Self {
        let sizes = menu.sizes;
        let row = self
            .flex()
            .items_center()
            .gap(px(sizes.row_gap()))
            .menu_row_paddings(menu)
            .rounded(menu_row_radius(menu, cx))
            .text_size(px(sizes.text));
        match sizes.row_height {
            Some(height) => row.min_h(px(height)),
            None => row,
        }
    }

    /// [`Self::menu_row_shape`] for rows whose fill has the small corner of 6
    /// where the style names none.
    fn small_menu_row(self, menu: MenuLook, cx: &App) -> Self {
        let row = self.menu_row_shape(menu, cx);
        match menu.sizes.row_corner {
            Corner::Auto => row.rounded_md(),
            _ => row,
        }
    }

    /// The paddings of a menu row, for a line that is not a row to click.
    fn menu_row_paddings(self, menu: MenuLook) -> Self {
        self.px(px(menu.sizes.row_side()))
            .py(px(menu.sizes.row_vertical()))
    }
}

impl<E: Styled> MenuRowShape for E {}

pub(crate) trait RowHighlight: InteractiveElement + Styled + Sized {
    /// The row is lit (keyboard or selection): a glass highlight while
    /// glass effects are on, `fill` otherwise.
    fn lit(self, fill: Hsla, cx: &App) -> Self {
        match crate::ui::glass::lens(GlassRole::Highlight, cx) {
            Some(lens) => self.backdrop_glass(Some(lens)),
            None => self.bg(fill),
        }
    }

    /// The pointer lights the row: a glass highlight while glass effects
    /// are on, `fill` otherwise. A press shows what the style has for it.
    fn hover_highlight(self, fill: Hsla, cx: &App) -> Self
    where
        Self: StatefulInteractiveElement,
    {
        let theme = cx.theme();
        let this = ripple(self, theme, theme.foreground.opacity(PRESSED));
        match crate::ui::glass::lens(GlassRole::Highlight, cx) {
            Some(lens) => this.hover(move |style| style.backdrop_glass(Some(lens))),
            None => this.hover(move |style| style.bg(fill)),
        }
    }
}

impl<E: InteractiveElement + Styled> RowHighlight for E {}

/// Width of a context menu panel and of the submenu beside it.
pub(crate) const MENU_WIDTH: f32 = 240.;
/// A submenu draws over its parent menu, which is not deferred.
const SUBMENU_PRIORITY: usize = 1;

/// A submenu beside its parent row (a child of that row), its top rows
/// level with it. As tdesktop's `PopupMenu::prepareGeometryFor` does, it
/// opens to the right of the parent menu and moves to its left when the
/// right has no room; near the top or bottom edge it moves back inside the
/// window.
///
/// `on_bounds` gets the panel's bounds as it prepaints and `on_pointer` each
/// pointer move over it (the parent menu's aim, `menu_aim`).
///
/// The panel is drawn deferred, as the kit's `PopupMenu` draws its
/// submenus: a deferred draw takes no content mask from its ancestors, so
/// the parent menu's rounded clip in Floating (`menu_surface`) cannot cut
/// the submenu away, nor its hit test.
pub(crate) fn submenu_panel(
    id: &'static str,
    rows: Vec<AnyElement>,
    on_bounds: impl FnOnce(Bounds<Pixels>) + 'static,
    on_pointer: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static,
    menu: MenuLook,
    cx: &App,
) -> AnyElement {
    // The parent menu's outer left and right edges, relative to the row,
    // which sits this far inside them.
    let (side, vertical) = menu.sizes.inset();
    let parent_menu = Bounds::new(point(px(-side), px(0.)), size(px(MENU_WIDTH), px(0.)));
    let panel = anchored()
        .position_mode(AnchoredPositionMode::Local)
        .attach(parent_menu, Anchor::TopRight)
        .anchor(Anchor::TopLeft)
        .offset(point(px(0.), px(-vertical)))
        .snap_to_window_with_margin(px(8.))
        .child(
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .occlude()
                .flex()
                .flex_col()
                .w(px(MENU_WIDTH))
                .menu_panel(menu, cx)
                .on_mouse_move(on_pointer)
                .children(rows)
                .on_prepaint(move |bounds, _, _| on_bounds(bounds)),
        );
    // Measured from the row's own corner, not from where its padding puts
    // the next child.
    div()
        .absolute()
        .top_0()
        .left_0()
        .child(deferred(panel).with_priority(SUBMENU_PRIORITY))
        .into_any_element()
}
