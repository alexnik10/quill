//! What a style changes in the kit's own parts (`Shape::control_sizes`), put
//! into the kit's theme. The kit draws its parts for every window alike.
#![deny(clippy::indexing_slicing)]

use crate::ui::chat_theme::accent;
use crate::ui::message_text::bubble_ink::readable_on;
use gpui_kit::component::popover_shape::MenuEnter;
use gpui_kit::component::theme::{
    AvatarLine, ButtonShape, CheckShape, DialogShape, DropdownShape, FieldShape, FooterButtons,
    MotionTokens, PartShape, PressShape, ScrollbarShape, SliderShape, SwitchShape, Theme,
    TooltipShape,
};
use gpui_kit::component::{clear_icon_resolver, set_icon_resolver};
use gpui_kit::{App, FontWeight, Global, Pixels, SharedString, px};
use quill::style::{ControlSizes, Corner, MenuOpening};
use std::time::Duration;

/// How long a ripple takes to fill a part, and to fade.
const RIPPLE_GROWS: Duration = Duration::from_millis(250);
const RIPPLE_FADES: Duration = Duration::from_millis(200);

/// How a menu opens, in the kit's words.
pub(in crate::ui) fn menu_enter(opening: MenuOpening) -> MenuEnter {
    match opening {
        MenuOpening::Rise => MenuEnter::FadeSlide,
        MenuOpening::Pop => MenuEnter::Pop,
        MenuOpening::AtOnce => MenuEnter::AtOnce,
    }
}

/// `sizes` as the kit takes them. High contrast keeps the fill of a dialog's
/// buttons.
fn part_shape(sizes: &ControlSizes, high_contrast: bool, theme: &Theme) -> PartShape {
    let corner = |corner: Option<Corner>| {
        corner.map(|corner| crate::ui::chrome::list_parts::corner(corner, theme))
    };
    let length = |length: Option<f32>| -> Option<Pixels> { length.map(px) };
    let weight = |weight: Option<f32>| weight.map(FontWeight);
    PartShape {
        avatar: match sizes.hides_avatar_line {
            true => AvatarLine::Hidden,
            false => AvatarLine::Shown,
        },
        button: ButtonShape {
            corner: corner(sizes.button_corner),
            height: length(sizes.button_height),
            side_padding: length(sizes.button_side_padding),
            text_size: length(sizes.button_text_size),
            text_weight: weight(sizes.button_text_weight),
        },
        field: FieldShape {
            corner: corner(sizes.field_corner),
            height: length(sizes.field_height),
            side_padding: length(sizes.field_side_padding),
        },
        switch: SwitchShape {
            width: length(sizes.switch_width),
            height: length(sizes.switch_height),
        },
        check: CheckShape {
            size: length(sizes.check_size),
            corner: length(sizes.check_corner),
        },
        radio_size: length(sizes.radio_size),
        slider: SliderShape {
            track: length(sizes.slider_track),
            thumb: length(sizes.slider_thumb),
        },
        dialog: DialogShape {
            corner: length(sizes.dialog_corner),
            padding: length(sizes.dialog_padding),
            title_size: length(sizes.dialog_title_size),
            title_weight: weight(sizes.dialog_title_weight),
            buttons: match sizes.dialog_words && !high_contrast {
                true => FooterButtons::Words(readable_on(
                    accent(),
                    theme.background.into(),
                    theme.foreground,
                )),
                false => FooterButtons::Own,
            },
        },
        tooltip: TooltipShape {
            corner: length(sizes.tooltip_corner),
            side_padding: length(sizes.tooltip_side_padding),
            vertical_padding: length(sizes.tooltip_vertical_padding),
            text_size: length(sizes.tooltip_text_size),
        },
        scrollbar: ScrollbarShape {
            width: length(sizes.scrollbar_width),
            inset: length(sizes.scrollbar_inset),
            corner: corner(sizes.scrollbar_corner),
        },
        menu: DropdownShape {
            corner: length(sizes.dropdown_corner),
            padding: length(sizes.dropdown_padding),
            row_height: length(sizes.dropdown_row_height),
            row_corner: length(sizes.dropdown_row_corner),
            text_size: length(sizes.dropdown_text_size),
            enter: sizes.menu_opening.map(menu_enter),
        },
        press: match sizes.ripples {
            true => PressShape::Ripple {
                grow: RIPPLE_GROWS.mul_f32(sizes.motion_length.unwrap_or(1.)),
                fade: RIPPLE_FADES.mul_f32(sizes.motion_length.unwrap_or(1.)),
            },
            false => PressShape::Fill,
        },
        motion_length: sizes.motion_length,
    }
}

/// Give the kit's parts `sizes`, where that changes anything.
pub(super) fn apply(sizes: &ControlSizes, high_contrast: bool, cx: &mut App) {
    let Some(theme) = cx.try_global::<Theme>() else {
        return;
    };
    let shape = part_shape(sizes, high_contrast, theme);
    if theme.shape != shape {
        // The scrollbar reads a copy, which `update` makes again.
        Theme::update(cx, |theme| {
            if theme.shape.motion_length != shape.motion_length {
                theme.motion = MotionTokens::default().scaled(shape.motion_length());
            }
            theme.shape = shape;
        });
    }
    crate::ui::motion::set_length(shape.motion_length());
    draw_icons(sizes.filled_icons, cx);
}

/// The filled icons are drawn, for as long as this is here.
struct FilledIcons;

impl Global for FilledIcons {}

/// Every icon, Quill's and the kit's, asks the kit's one hook for its drawing.
/// The hook is there only while the icons are the filled ones.
fn draw_icons(filled: bool, cx: &mut App) {
    if filled == cx.has_global::<FilledIcons>() {
        return;
    }
    if filled {
        cx.set_global(FilledIcons);
        set_icon_resolver(cx, |path, _| {
            quill::filled_icons::path_for(path).map(SharedString::new_static)
        });
    } else {
        cx.remove_global::<FilledIcons>();
        clear_icon_resolver(cx);
    }
    cx.refresh_windows();
}
