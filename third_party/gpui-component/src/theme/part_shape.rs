//! QUILL: the sizes and corners an app may give the kit's own parts, all in
//! one object of the theme. A field that is `None` draws the part as the kit
//! does, so a default [`PartShape`] changes nothing. Sizes are for a part's
//! normal size ([`Size::Medium`]); the smaller and larger ones keep theirs.
//! See QUILL-CHANGES.md.

use std::time::Duration;

use gpui::{Div, FontWeight, Hsla, Pixels, PressRipple, Styled, div, px};

use super::Theme;
use crate::Size;
use crate::popover_shape::MenuEnter;

/// What [`Theme::shape`] holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartShape {
    pub avatar: AvatarLine,
    pub button: ButtonShape,
    pub field: FieldShape,
    pub switch: SwitchShape,
    pub check: CheckShape,
    /// The round mark of a radio button.
    pub radio_size: Option<Pixels>,
    pub slider: SliderShape,
    pub dialog: DialogShape,
    pub tooltip: TooltipShape,
    pub scrollbar: ScrollbarShape,
    pub menu: DropdownShape,
    pub press: PressShape,
    /// How long short movements take, against the usual; `None` is 1. The
    /// app scales `Theme::motion` by it, the kit what stands beside that.
    pub motion_length: Option<f32>,
}

/// What a press on a button or a row shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PressShape {
    /// The part's own pressed colors.
    #[default]
    Fill,
    /// A wave from the pointer (`gpui::PressRipple`), which stops growing
    /// after `grow` and fades in `fade`.
    Ripple { grow: Duration, fade: Duration },
}

impl PressShape {
    /// The wave in `color`, where a press shows one.
    pub fn ripple(self, color: Hsla) -> Option<PressRipple> {
        match self {
            Self::Fill => None,
            Self::Ripple { grow, fade } => Some(PressRipple { color, grow, fade }),
        }
    }
}

/// The line around a picture in an `Avatar`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AvatarLine {
    #[default]
    Shown,
    Hidden,
}

/// A button with a text. One that is a picture alone takes the corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ButtonShape {
    pub corner: Option<Pixels>,
    pub height: Option<Pixels>,
    pub side_padding: Option<Pixels>,
    pub text_size: Option<Pixels>,
    pub text_weight: Option<FontWeight>,
}

/// A field with one line: text, number, choice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldShape {
    pub corner: Option<Pixels>,
    pub height: Option<Pixels>,
    pub side_padding: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SwitchShape {
    pub width: Option<Pixels>,
    pub height: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CheckShape {
    pub size: Option<Pixels>,
    pub corner: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SliderShape {
    pub track: Option<Pixels>,
    pub thumb: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DialogShape {
    pub corner: Option<Pixels>,
    pub padding: Option<Pixels>,
    pub title_size: Option<Pixels>,
    pub title_weight: Option<FontWeight>,
    pub buttons: FooterButtons,
}

/// The buttons at the foot of a dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FooterButtons {
    /// Each with the look it was given.
    #[default]
    Own,
    /// Words without a fill or a line, the main one in this colour.
    Words(Hsla),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TooltipShape {
    pub corner: Option<Pixels>,
    pub side_padding: Option<Pixels>,
    pub vertical_padding: Option<Pixels>,
    pub text_size: Option<Pixels>,
}

/// The thumb of a scrollbar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollbarShape {
    pub width: Option<Pixels>,
    /// Between the thumb and the edge it stands at.
    pub inset: Option<Pixels>,
    pub corner: Option<Pixels>,
}

/// The kit's own menus (`PopupMenu`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DropdownShape {
    pub corner: Option<Pixels>,
    /// Between the menu's edge and its rows.
    pub padding: Option<Pixels>,
    pub row_height: Option<Pixels>,
    pub row_corner: Option<Pixels>,
    pub text_size: Option<Pixels>,
    /// How a list of choices opens; `None` is the window's own
    /// ([`popover_shape`](crate::popover_shape::popover_shape)).
    pub enter: Option<MenuEnter>,
}

impl PartShape {
    pub fn motion_length(&self) -> f32 {
        self.motion_length.unwrap_or(1.)
    }

    /// Width of the line around a picture in an `Avatar`.
    pub fn avatar_line(&self) -> Pixels {
        match self.avatar {
            AvatarLine::Shown => px(1.),
            AvatarLine::Hidden => px(0.),
        }
    }
}

/// What a button at the foot of a dialog always keeps beside its text.
const KEPT: Pixels = px(4.);
/// Between two things in a button.
const BETWEEN: Pixels = px(8.);

impl ButtonShape {
    /// The size of a button with a text, over the kit's. With space that
    /// `gives` it keeps only the least beside the text; the rest is
    /// [`Self::giving_space`] on both sides.
    pub(crate) fn frame<E: Styled>(
        &self,
        this: E,
        size: Size,
        compact: bool,
        gives: Option<Pixels>,
    ) -> E {
        if size != Size::Medium {
            return this;
        }
        let this = match self.height {
            Some(height) => this.h(height),
            None => this,
        };
        match (gives, self.side_padding.filter(|_| !compact)) {
            (Some(_), _) => this.px(KEPT).flex_shrink(1.),
            (None, Some(side)) => this.px(side),
            (None, None) => this,
        }
    }

    /// The part of the space beside a button's text that can be done without.
    pub(crate) fn space_that_gives(&self, size: Size, compact: bool) -> Option<Pixels> {
        let side = self.side_padding.filter(|_| size == Size::Medium && !compact)?;
        let more = side - KEPT - BETWEEN;
        (more > px(0.)).then_some(more)
    }

    /// An empty place that starts `wide` and shrinks to nothing.
    pub(crate) fn giving_space(wide: Pixels) -> Div {
        div().w(wide).min_w_0().flex_shrink(1.)
    }

    pub(crate) fn text<E: Styled>(&self, this: E, size: Size) -> E {
        let this = match self.text_size.filter(|_| size == Size::Medium) {
            Some(text) => this.text_size(text),
            None => this,
        };
        match self.text_weight {
            Some(weight) => this.font_weight(weight),
            None => this,
        }
    }
}

impl FieldShape {
    /// The size of a field, over the kit's.
    pub(crate) fn frame<E: Styled>(&self, this: E, size: Size) -> E {
        if size != Size::Medium {
            return this;
        }
        let this = match self.height {
            Some(height) => this.h(height),
            None => this,
        };
        match self.side_padding {
            Some(side) => this.px(side),
            None => this,
        }
    }
}

impl Theme {
    /// The corner of fields with one line.
    pub(crate) fn field_corner(&self) -> Pixels {
        self.shape.field.corner.unwrap_or(self.radius)
    }
}
