//! Reactions on a picture (`message.media.reactions`), drawn a second time.
//!
//! A playing clip is drawn by the history's animation layer, over all the row
//! paints. The row keeps its own chips, which take the clicks, the wheel and
//! the focus, and the layer draws these copies of them above the clip
//! (`anim_layer::mirror_above`). A copy has no hit area, as a layer holding
//! one draws in whole frames: the row's chip tells it where it stands and
//! whether the pointer or the keyboard is on it. What moves in a chip is left
//! out, since the layer draws that itself.
#![deny(clippy::indexing_slicing)]

use super::reaction_chip_art::{ChipArt, ChipDraw, GLYPH_BOX};
use super::reaction_chip_row::chip_box;
use super::reaction_userpics::userpics;
use crate::ui::pressable::{PRESSED, focus_ring, hover_fill};
use crate::ui::saved_sublists::{TagChipMenu, tag_chip_menu};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

/// The line of a chip, inside its box.
const LINE: f32 = 1.;

/// What is on the row's own chip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Touch {
    pointer: bool,
    keyboard: bool,
}

/// The fills of a chip under the pointer and held down, and its wave where the
/// style has presses show one.
#[derive(Clone, Copy)]
struct Fills {
    over: Hsla,
    held: Hsla,
    ripple: Option<PressRipple>,
}

/// What the row's chip tells its copy, each time the row is drawn.
#[derive(Clone, Default)]
pub(super) struct Told {
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
    touch: Rc<Cell<Touch>>,
    /// The press on it, which outlasts the frame the row was built in.
    press: Rc<Cell<Option<PressHandle>>>,
}

/// The colors of a chip.
#[derive(Clone, Copy)]
pub(super) struct ChipColors {
    pub(super) fill: Hsla,
    pub(super) line: Hsla,
    pub(super) text: Hsla,
}

/// What stands behind a chip's glyph.
#[derive(Clone)]
pub(super) enum ChipTail {
    /// A tag of Saved Messages has nothing there.
    Nothing,
    Count(String),
    /// Who reacted, and the color between their photos.
    Photos(Vec<(String, Option<PathBuf>)>, Hsla),
}

/// Draws a chip's glyph again.
pub(super) type GlyphCopy = Rc<dyn Fn() -> AnyElement>;

struct ChipCopy {
    told: Told,
    name: String,
    colors: ChipColors,
    fills: Fills,
    ring: Hsla,
    tail: ChipTail,
    glyph: GlyphCopy,
}

/// The copies of one row of chips.
#[derive(Clone, Default)]
pub(in crate::ui) struct ChipCopies {
    row: Rc<Cell<Option<Bounds<Pixels>>>>,
    chips: Rc<Cell<Vec<ChipCopy>>>,
}

impl ChipCopies {
    /// A copy of the chip `name`, and what that chip has to tell it.
    pub(super) fn add(
        &self,
        name: String,
        colors: ChipColors,
        tail: ChipTail,
        glyph: GlyphCopy,
        cx: &App,
    ) -> Told {
        let told = Told::default();
        let mut chips = self.chips.take();
        chips.push(ChipCopy {
            told: told.clone(),
            name,
            colors,
            fills: Fills {
                over: hover_fill(cx.theme()),
                held: cx.theme().foreground.opacity(PRESSED),
                ripple: cx
                    .theme()
                    .shape
                    .press
                    .ripple(cx.theme().foreground.opacity(PRESSED)),
            },
            ring: focus_ring(cx.theme()).color,
            tail,
            glyph,
        });
        self.chips.set(chips);
        told
    }

    /// Tells where the row stands; the copies stand in it as its chips do.
    pub(super) fn row_place(&self) -> impl IntoElement {
        let row = self.row.clone();
        canvas(move |bounds, _, _| row.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .inset_0()
            .size_full()
    }

    /// The copies, in a box as large as the row.
    pub(super) fn draw(&self) -> AnyElement {
        let chips = self.chips.take();
        let row = self.row.get();
        let copies: Vec<Div> = chips
            .iter()
            .filter_map(|chip| Some(chip.draw(row?, chip.told.place.get()?)))
            .collect();
        self.chips.set(chips);
        div()
            .relative()
            .size_full()
            .children(copies)
            .into_any_element()
    }
}

impl ChipCopy {
    fn draw(&self, row: Bounds<Pixels>, place: Bounds<Pixels>) -> Div {
        let (tag, photos) = match &self.tail {
            ChipTail::Nothing => (true, false),
            ChipTail::Count(_) => (false, false),
            ChipTail::Photos(..) => (false, true),
        };
        let (colors, fills, ring) = (self.colors, self.fills, self.ring);
        let (touch, press) = (self.told.touch.clone(), self.told.press.clone());
        let name = format!("{}-copy", self.name);
        let selector = name.clone();
        // Read as it is painted: the row's chip was, just before.
        let under = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let on = touch.get();
                let round = bounds.size.height / 2.;
                let ripple = fills.ripple.filter(|_| !cx.reduce_motion());
                let press = press.take().inspect(|held| press.set(Some(held.clone())));
                let held = press.as_ref().is_some_and(PressHandle::is_down);
                let fill = match (on.pointer, held && ripple.is_none()) {
                    (_, true) => fills.held,
                    (true, false) => fills.over,
                    (false, false) => colors.fill,
                };
                window.paint_quad(quad(
                    bounds,
                    round,
                    fill,
                    px(LINE),
                    colors.line,
                    BorderStyle::Solid,
                ));
                // The row's chip asks for the frames; this one only follows.
                if let Some((press, ripple)) = press.zip(ripple) {
                    press.paint_wave(&ripple, bounds, Corners::all(round), window, cx);
                }
                if on.keyboard {
                    window.paint_quad(quad(
                        bounds,
                        round,
                        transparent_black(),
                        px(crate::ui::pressable::RING_WIDTH),
                        ring,
                        BorderStyle::Solid,
                    ));
                }
            },
        )
        .absolute()
        .inset(px(-LINE));
        chip_box(div(), tag, photos)
            .debug_selector(move || selector)
            .absolute()
            .left(place.left() - row.left())
            .top(place.top() - row.top())
            .w(place.size.width)
            .border_color(transparent_black())
            .text_xs()
            .text_color(self.colors.text)
            .child(under)
            .child((self.glyph)())
            .map(|this| match &self.tail {
                ChipTail::Nothing => this,
                ChipTail::Count(count) => this.child(count.clone()),
                ChipTail::Photos(who, fill) => {
                    this.child(userpics(format!("{name}-userpics"), who, *fill))
                }
            })
    }
}

/// The glyph of a chip with `art`, in its box. A moving one leaves the box
/// empty: the layer draws it there.
pub(super) fn glyph_copy(art: Option<&ChipArt>, fallback: GlyphCopy) -> GlyphCopy {
    let Some(art) = art else {
        return Rc::new(move || glyph_box().child(fallback()).into_any_element());
    };
    let still = match &art.draw {
        ChipDraw::Moving { .. } => None,
        ChipDraw::Awaiting {
            picture, others, ..
        } => picture.clone().filter(|_| *others),
        ChipDraw::Still(frame) => Some(frame.clone()),
    };
    let side = art.side;
    Rc::new(move || {
        let inset = px((GLYPH_BOX - side) / 2.);
        glyph_box()
            .children(still.clone().map(|frame| {
                img(ImageSource::Render(frame))
                    .absolute()
                    .top(inset)
                    .left(inset)
                    .size(px(side))
            }))
            .into_any_element()
    })
}

fn glyph_box() -> Div {
    div()
        .flex_none()
        .relative()
        .size(px(GLYPH_BOX))
        .flex()
        .items_center()
        .justify_center()
}

/// The row's own chip on a picture. A press on it is not one on the picture.
#[derive(IntoElement)]
pub(in crate::ui) struct ChipOnPicture {
    chip: Stateful<Div>,
    key: SharedString,
    told: Told,
    menu: Option<TagChipMenu>,
}

impl ChipOnPicture {
    pub(super) fn new(
        chip: Stateful<Div>,
        key: impl Into<SharedString>,
        told: Told,
        menu: Option<TagChipMenu>,
    ) -> Self {
        Self {
            chip,
            key: key.into(),
            told,
            menu,
        }
    }
}

impl RenderOnce for ChipOnPicture {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus: Entity<FocusHandle> =
            window.use_keyed_state(self.key.clone(), cx, |_, cx: &mut Context<FocusHandle>| {
                cx.focus_handle().tab_stop(true)
            });
        let focus = focus.read(cx).clone();
        let press_key = SharedString::from(format!("{}-press", self.key));
        let press: Entity<PressHandle> =
            window.use_keyed_state(press_key, cx, |_, _| PressHandle::default());
        let press = press.read(cx).clone();
        let (pressed, told) = (focus.clone(), self.told);
        told.press.set(Some(press.clone()));
        let place = told.place;
        let tell = canvas(
            move |bounds, window, _| {
                place.set(Some(bounds.dilate(px(LINE))));
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            {
                let focus = focus.clone();
                move |_, hitbox: Hitbox, window, _| {
                    told.touch.set(Touch {
                        pointer: hitbox.is_hovered(window),
                        keyboard: focus.is_focused(window) && window.last_input_was_keyboard(),
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        let chip = self
            .chip
            .track_focus(&focus)
            .track_press(&press)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&pressed, cx);
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(tell);
        match self.menu {
            Some(menu) => tag_chip_menu(chip, menu),
            None => chip.into_any_element(),
        }
    }
}
