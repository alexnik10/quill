//! The sizes of the bars around a chat and of the folders: what draws them
//! and what reckons with their height read the same values here.

use super::resolve::Changes;
use super::rows::LEAST_LINE;
use super::tokens::natural_line;
use super::{
    ControlSize, Corner, MarkWidth, PinnedText, RailMark, RowText, SendShape, Shape, Shown,
    TabMarkShape,
};
use crate::lang::{Key, keys};

/// A button with a picture in one of the bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarButton {
    /// The width it takes in its bar.
    pub width: f32,
    /// The square that lights under the pointer, and takes the click.
    pub press: f32,
    pub corner: Corner,
}

impl BarButton {
    /// Left and right of the press area.
    pub fn beside(&self) -> f32 {
        ((self.width - self.press) / 2.).max(0.)
    }
}

/// The bar above a chat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderSizes {
    /// With the line under it; `None` fits the text with `vertical` around it.
    pub height: Option<f32>,
    pub side: f32,
    pub vertical: f32,
    pub name: RowText,
    /// Size of the status.
    pub status: f32,
    pub line_height: Option<f32>,
    pub button: BarButton,
    /// Between two buttons.
    pub gap: f32,
}

/// What the pinned bar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinnedSizes {
    pub label: RowText,
    /// Size of the message under the label.
    pub preview: f32,
    pub line_height: Option<f32>,
    pub button: BarButton,
    pub color: PinnedText,
    /// The side of the message's small picture, `None` without one.
    pub picture: Option<f32>,
}

/// The counter on a folder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CounterSizes {
    pub height: f32,
    pub side: f32,
    pub text: RowText,
}

/// The column of folders beside the chat list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailSizes {
    /// With the folders' names.
    pub width: f32,
    /// With their pictures alone.
    pub icons_width: f32,
    /// The least height of a folder.
    pub item_height: Option<f32>,
    pub text: RowText,
    pub mark: RailMark,
    /// The ring around a counter.
    pub ring: f32,
}

/// The strip of folders over the chat list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabSizes {
    pub height: Option<f32>,
    pub text: RowText,
    pub mark: TabMarkShape,
    pub mark_width: MarkWidth,
    pub mark_height: f32,
    pub mark_corner: Corner,
}

impl TabSizes {
    /// The corner of the line's ends.
    pub fn mark_radius(&self) -> f32 {
        match self.mark_corner {
            Corner::Auto => 0.,
            Corner::Round => self.mark_height / 2.,
            Corner::Pixels(corner) => corner.min(self.mark_height / 2.),
        }
    }
}

/// The largest picture in the pinned bar.
const PINNED_PICTURE: f32 = 36.;

/// Beside a folder's name in the column, both sides together.
const BESIDE_RAIL_NAME: f32 = 14.;
/// The line of a bar.
const LINE: f32 = 1.;
/// The kit's room around a tab's text: above and below it, and its mark.
const AROUND_TAB: f32 = 9.;
/// The kit's line height in a tab.
const TAB_LINE: f32 = 1.25;

impl RailSizes {
    /// The widest a folder's name gets before it goes on in a second line.
    pub fn name_width(&self) -> f32 {
        self.width - BESIDE_RAIL_NAME
    }

    /// Height of one line of a name.
    pub fn line(&self) -> f32 {
        self.text.size * 1.2
    }
}

impl Shape {
    pub fn header_sizes(&self) -> HeaderSizes {
        HeaderSizes {
            height: self.header_height,
            side: self.header_side_padding,
            vertical: self.header_vertical_padding,
            name: RowText {
                size: self.header_name_size,
                weight: self.header_name_weight,
            },
            status: self.header_status_size,
            line_height: self.header_line_height,
            button: BarButton {
                width: self.header_button_width,
                press: self.header_button_press,
                corner: self.header_button_corner,
            },
            gap: self.header_gap,
        }
    }

    pub fn pinned_sizes(&self) -> PinnedSizes {
        PinnedSizes {
            label: RowText {
                size: self.pinned_bar_label_size,
                weight: self.pinned_bar_label_weight,
            },
            preview: self.pinned_bar_preview_size,
            line_height: self.pinned_bar_line_height,
            button: BarButton {
                width: self.pinned_bar_button_press,
                press: self.pinned_bar_button_press,
                corner: self.pinned_bar_button_corner,
            },
            color: self.pinned_bar_preview_color,
            // The bar holds its stripe, so a picture as high as that.
            picture: (self.pinned_bar_picture == Shown::Shown)
                .then(|| self.pinned_bar_stripe.min(PINNED_PICTURE)),
        }
    }

    pub fn rail_sizes(&self) -> RailSizes {
        RailSizes {
            width: self.folder_rail_width,
            icons_width: self.folder_rail_icons_width,
            item_height: self.folder_rail_item_height,
            text: RowText {
                size: self.folder_rail_item_size,
                weight: self.folder_rail_item_weight,
            },
            mark: self.folder_rail_mark,
            ring: self.folder_rail_counter_ring,
        }
    }

    pub fn folder_counter(&self) -> CounterSizes {
        CounterSizes {
            height: self.folder_counter_height,
            side: self.folder_counter_side_padding,
            text: RowText {
                size: self.folder_counter_size,
                weight: self.folder_counter_weight,
            },
        }
    }

    pub fn tab_sizes(&self) -> TabSizes {
        TabSizes {
            height: self.folder_tabs_height,
            text: RowText {
                size: self.folder_tabs_size,
                weight: self.folder_tabs_weight,
            },
            mark: self.folder_tabs_mark,
            mark_width: self.folder_tabs_mark_width,
            mark_height: self.folder_tabs_mark_height,
            mark_corner: self.folder_tabs_mark_corner,
        }
    }

    /// The buttons beside the message field. Send and the microphone take the
    /// same room and are round.
    pub fn composer_button(&self) -> BarButton {
        BarButton {
            width: self.composer_button_width,
            press: self.composer_button_press,
            corner: self.composer_button_corner,
        }
    }

    /// Whether Send is drawn on a filled circle.
    pub fn send_filled(&self) -> bool {
        self.composer_send_shape == SendShape::Circle
    }

    /// Whether the Aa button is drawn.
    pub fn format_button(&self) -> bool {
        self.composer_format_button == Shown::Shown
    }

    /// The newsfeed's header: its small buttons with the header's space over
    /// and under them, or the height a file gives the header.
    pub fn newsfeed_header_height(&self) -> f32 {
        self.header_height
            .unwrap_or_else(|| self.controls.icon_button() + 2. * self.header_vertical_padding)
    }

    /// The least height of the message field: a field shorter than the
    /// buttons beside it is centred on them.
    pub fn composer_field_min_height(&self) -> Option<f32> {
        let button = self.composer_button().press;
        let own = button != self.base().composer_button_press;
        match self.controls {
            ControlSize::Medium if !own => None,
            _ => Some(self.composer_content()),
        }
    }

    /// The tallest thing in the message field's bar while the message has one
    /// line: a button, or the field.
    pub(super) fn composer_content(&self) -> f32 {
        self.composer_button_press.max(FIELD)
    }

    /// Above and below what a bar in the message field's place holds, a line
    /// of text or a button of 32: such a bar has none of the field's buttons.
    pub fn in_field_place_padding(&self) -> (f32, f32) {
        self.around(self.composer_height, self.base().composer_height, FIELD)
    }

    /// The least height of such a bar, without a line over it, where the
    /// message field has another height than the base's. A line of text is
    /// lower than a button, and the base leaves its bar that much lower.
    pub fn in_field_place_height(&self) -> Option<f32> {
        (self.composer_height != self.base().composer_height).then_some(self.composer_height)
    }

    /// The least height of the bar above a chat with one title and one status.
    fn header_content(&self) -> f32 {
        let text = self.header_line_height.map_or_else(
            || natural_line(self.header_name_size) + natural_line(self.header_status_size),
            |line| 2. * line,
        );
        text.max(self.header_button_press).max(FIELD) + LINE
    }

    pub(super) fn apply_bar_rules(&mut self, changes: &mut Changes<'_>) {
        const BUTTON: Key = keys::Q_STYLE_WHY_BUTTON_WIDTH;
        for (name, width, press, from) in [
            (
                "header.button.width",
                &mut self.header_button_width,
                self.header_button_press,
                "header.button.press_area",
            ),
            (
                "composer.button.width",
                &mut self.composer_button_width,
                self.composer_button_press,
                "composer.button.press_area",
            ),
        ] {
            changes.grow(name, width, press, &[from], BUTTON);
        }
        // Text is never cut: a given line holds the larger of its two texts,
        // before the bars are made to hold the lines.
        for (name, line, texts, from) in [
            (
                "header.text.line_height",
                &mut self.header_line_height,
                self.header_name_size.max(self.header_status_size),
                ["header.name.text.size", "header.status.text.size"],
            ),
            (
                "pinned_bar.text.line_height",
                &mut self.pinned_bar_line_height,
                self.pinned_bar_label_size.max(self.pinned_bar_preview_size),
                ["pinned_bar.label.text.size", "pinned_bar.preview.text.size"],
            ),
        ] {
            if let Some(line) = line {
                let least = texts * LEAST_LINE;
                changes.grow(name, line, least, &from, keys::Q_STYLE_WHY_LINE);
            }
        }
        let header = self.header_content();
        if let Some(height) = &mut self.header_height {
            changes.grow(
                "header.height",
                height,
                header,
                &[
                    "header.name.text.size",
                    "header.status.text.size",
                    "header.text.line_height",
                    "header.button.press_area",
                ],
                keys::Q_STYLE_WHY_HEADER,
            );
        }
        let pinned = self.pinned_bar_content();
        changes.grow(
            "pinned_bar.height",
            &mut self.pinned_bar_height,
            pinned,
            &[
                "pinned_bar.text.line_height",
                "pinned_bar.stripe",
                "pinned_bar.label.text.size",
                "pinned_bar.preview.text.size",
                "pinned_bar.button.press_area",
            ],
            keys::Q_STYLE_WHY_PINNED_BAR,
        );
        let content = self.composer_content();
        changes.grow(
            "composer.height",
            &mut self.composer_height,
            content,
            &["composer.button.press_area"],
            keys::Q_STYLE_WHY_BAR_BUTTONS,
        );
        changes.grow(
            "channel_bar.height",
            &mut self.channel_bar_height,
            FIELD + LINE,
            &[],
            keys::Q_STYLE_WHY_BAR_BUTTON,
        );
        changes.grow(
            "folder_counter.height",
            &mut self.folder_counter_height,
            self.folder_counter_size * 1.2,
            &["folder_counter.text.size"],
            keys::Q_STYLE_WHY_COUNTER,
        );
        let tab = (self.folder_tabs_size * TAB_LINE).max(self.folder_counter_height)
            + AROUND_TAB.max(self.folder_tabs_mark_height + 7.);
        if let Some(height) = &mut self.folder_tabs_height {
            changes.grow(
                "folder_tabs.height",
                height,
                tab,
                &[
                    "folder_tabs.text.size",
                    "folder_counter.height",
                    "folder_tabs.mark.height",
                ],
                keys::Q_STYLE_WHY_FOLDER,
            );
        }
    }
}

/// The message field with one line, and a button with a name.
const FIELD: f32 = 32.;
