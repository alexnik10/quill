//! What a style changes in the kit's own parts: buttons, fields, switches,
//! marks, sliders, dialogs, tooltips, scrollbars and the menus a button
//! opens. The kit draws them for every window alike, so these come from the
//! shape all windows share (`Style::at_full_width`).

use super::resolve::Changes;
use super::rows::NATURAL_LINE;
use super::{Corner, DialogButtons, IconSet, MenuOpening, PressEffect, Shape, Shown};
use crate::lang::keys;

/// How far a corner's curve cuts into the box, for each pixel of it.
const IN_CORNER: f32 = 0.293;
/// The least way a switch's knob goes.
const SWITCH_WAY: f32 = 4.;

/// A style's values for the kit's parts. `None` is a value the base has too:
/// the kit draws it as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControlSizes {
    pub hides_avatar_line: bool,
    pub button_corner: Option<Corner>,
    pub button_height: Option<f32>,
    pub button_side_padding: Option<f32>,
    pub button_text_size: Option<f32>,
    pub button_text_weight: Option<f32>,
    pub field_corner: Option<Corner>,
    pub field_height: Option<f32>,
    pub field_side_padding: Option<f32>,
    pub switch_width: Option<f32>,
    pub switch_height: Option<f32>,
    pub check_size: Option<f32>,
    pub check_corner: Option<f32>,
    pub radio_size: Option<f32>,
    pub slider_track: Option<f32>,
    pub slider_thumb: Option<f32>,
    pub dialog_corner: Option<f32>,
    pub dialog_padding: Option<f32>,
    pub dialog_title_size: Option<f32>,
    pub dialog_title_weight: Option<f32>,
    pub dialog_words: bool,
    pub tooltip_corner: Option<f32>,
    pub tooltip_side_padding: Option<f32>,
    pub tooltip_vertical_padding: Option<f32>,
    pub tooltip_text_size: Option<f32>,
    pub scrollbar_width: Option<f32>,
    pub scrollbar_inset: Option<f32>,
    pub scrollbar_corner: Option<Corner>,
    pub dropdown_corner: Option<f32>,
    pub dropdown_padding: Option<f32>,
    pub dropdown_row_height: Option<f32>,
    pub dropdown_row_corner: Option<f32>,
    pub dropdown_text_size: Option<f32>,
    /// The icons are the filled ones.
    pub filled_icons: bool,
    pub ripples: bool,
    pub menu_opening: Option<MenuOpening>,
    /// How long short movements take, against the usual.
    pub motion_length: Option<f32>,
}

impl Shape {
    /// The values of the kit's parts that differ from the base's.
    pub fn control_sizes(&self) -> ControlSizes {
        let base = self.base();
        let own = |value: f32, base: f32| (value != base).then_some(value);
        let corner = |value: Corner| (value != Corner::Auto).then_some(value);
        ControlSizes {
            hides_avatar_line: self.avatar_line == Shown::Hidden,
            button_corner: corner(self.button_corner),
            button_height: own(self.button_height, base.button_height),
            button_side_padding: own(self.button_side_padding, base.button_side_padding),
            button_text_size: own(self.button_text_size, base.button_text_size),
            button_text_weight: own(self.button_text_weight, base.button_text_weight),
            field_corner: corner(self.field_corner),
            field_height: own(self.field_height, base.field_height),
            field_side_padding: own(self.field_side_padding, base.field_side_padding),
            switch_width: own(self.switch_width, base.switch_width),
            switch_height: own(self.switch_height, base.switch_height),
            check_size: own(self.check_size, base.check_size),
            check_corner: self.check_corner,
            radio_size: own(self.radio_size, base.radio_size),
            slider_track: own(self.slider_track_height, base.slider_track_height),
            slider_thumb: own(self.slider_thumb_size, base.slider_thumb_size),
            dialog_corner: self.dialog_corner,
            dialog_padding: own(self.dialog_padding, base.dialog_padding),
            dialog_title_size: own(self.dialog_title_size, base.dialog_title_size),
            dialog_title_weight: own(self.dialog_title_weight, base.dialog_title_weight),
            dialog_words: self.dialog_buttons == DialogButtons::Text,
            tooltip_corner: self.tooltip_corner,
            tooltip_side_padding: own(self.tooltip_side_padding, base.tooltip_side_padding),
            tooltip_vertical_padding: own(
                self.tooltip_vertical_padding,
                base.tooltip_vertical_padding,
            ),
            tooltip_text_size: own(self.tooltip_text_size, base.tooltip_text_size),
            scrollbar_width: own(self.scrollbar_width, base.scrollbar_width),
            scrollbar_inset: own(self.scrollbar_inset, base.scrollbar_inset),
            scrollbar_corner: corner(self.scrollbar_corner),
            dropdown_corner: self.dropdown_corner,
            dropdown_padding: own(self.dropdown_padding, base.dropdown_padding),
            dropdown_row_height: own(self.dropdown_row_height, base.dropdown_row_height),
            dropdown_row_corner: self.dropdown_row_corner,
            dropdown_text_size: own(self.dropdown_row_text_size, base.dropdown_row_text_size),
            filled_icons: self.icon_set == IconSet::Filled,
            ripples: self.press_effect == PressEffect::Ripple,
            menu_opening: (self.menu_opening != base.menu_opening).then_some(self.menu_opening),
            motion_length: own(self.motion_length, base.motion_length),
        }
    }

    pub(super) fn apply_control_rules(&mut self, changes: &mut Changes<'_>) {
        changes.grow(
            "switch.width",
            &mut self.switch_width,
            self.switch_height + SWITCH_WAY,
            &["switch.height"],
            keys::Q_STYLE_WHY_SWITCH,
        );
        changes.grow(
            "dropdown.row.height",
            &mut self.dropdown_row_height,
            self.dropdown_row_text_size * NATURAL_LINE,
            &["dropdown.row.text.size"],
            keys::Q_STYLE_WHY_MENU_TEXT,
        );
        const WHY: crate::lang::Key = keys::Q_STYLE_WHY_INSIDE_CORNERS;
        for (name, padding, corner, from) in [
            (
                "dialog.padding",
                &mut self.dialog_padding,
                self.dialog_corner,
                "dialog.corner",
            ),
            (
                "tooltip.side_padding",
                &mut self.tooltip_side_padding,
                self.tooltip_corner,
                "tooltip.corner",
            ),
        ] {
            if let Some(corner) = corner {
                changes.grow(name, padding, corner * IN_CORNER, &[from], WHY);
            }
        }
    }
}
