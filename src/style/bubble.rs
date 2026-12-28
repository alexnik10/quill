//! The sizes of a message's bubble: what draws it, what measures the text in
//! it and what lays media out in it all read this one value.

use super::value::device_pixels;
use super::{
    AlbumEdge, BubbleShade, BubbleTail, CodeFill, Corner, MetaColor, Paddings, PreviewFill,
    ReactionPlace, RowText, Shape, Shown, SmallCorners, TimePlace,
};
use crate::density::Density;

/// The clear line the kit draws around a bubble's content.
const BORDER: f32 = 1.;
/// Between the text and the time that shares its last line.
const BEFORE_TIME: f32 = 8.;

/// Beside a caption under a picture in the built-in styles.
const BESIDE_PICTURE: f32 = 8.;
/// Beside the time on a picture in the built-in styles.
const BESIDE_TIME_ON_PICTURE: f32 = 24.;
/// The largest "Message text size".
pub const LARGEST_SETTING: f32 = 20.;
/// The setting "Message text size" at which a style's text has its own size.
const PLAIN_SETTING: f32 = 14.;
/// Text of messages is never smaller.
const LEAST_TEXT: f32 = 12.;
/// A line's height for each pixel of its text where the style names none.
const NATURAL_LINE: f32 = 1.4;
/// The kit's gap between a sender's photo and the bubble beside it.
const PHOTO_GAP: f32 = 8.;
/// What a tail keeps free before the edge or the photo beside it.
pub(super) const BEFORE_TAIL: f32 = 2.;

/// A tail: how far it reaches out of the bubble, and how high it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TailSize {
    pub width: f32,
    pub height: f32,
}

/// The strip of a reply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReplySizes {
    pub line: f32,
    pub corner: Corner,
    /// From the strip's edge to its text, the line included.
    pub padding: Paddings,
    pub text: f32,
}

/// The soft line below a bubble.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BubbleShadow {
    /// How far it reaches below.
    pub size: f32,
    /// 0 to 1.
    pub strength: f32,
}

/// A bubble's sizes, finished for one style and one text size setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BubbleSizes {
    /// Size of the text.
    pub font: f32,
    /// A line's height for each pixel of its text.
    pub line: f32,
    pub name: RowText,
    /// Size of the time.
    pub time: f32,
    /// From the bubble's edge to its text, left and right.
    pub side: f32,
    /// From the bubble's edge to its text, above and below.
    pub vertical: f32,
    pub corner: Corner,
    /// The corner where bubbles of one sender join.
    pub small_corner: Corner,
    pub small_corners: SmallCorners,
    pub tail: Option<TailSize>,
    /// From the chat's edge to the row.
    pub margin: f32,
    /// Above and below the bubble in its row.
    pub row_padding: f32,
    pub reply: ReplySizes,
    pub time_color: MetaColor,
    pub checks_color: MetaColor,
    /// The time of a picture without a bubble.
    pub media_time: TimePlace,
    pub media_reactions: ReactionPlace,
    pub album_edge: AlbumEdge,
    pub code_fill: CodeFill,
    pub preview_fill: PreviewFill,
    pub shadow: Option<BubbleShadow>,
    /// Set where the file changes the padding beside the text.
    beside_picture: Option<f32>,
    /// The file changes a padding or the corner of the bubble.
    own_box: bool,
    /// The file changes the size of the text or of the time.
    own_time: bool,
    /// Where the base has the time ([`Self::time_place`]).
    base_time_place: (f32, f32),
}

/// The time in a bubble with these paddings, inside its line.
fn time_place(side: f32, vertical: f32) -> (f32, f32) {
    (side - BORDER, vertical - 2. * BORDER)
}

/// Half the height of a bubble with one line of text: its `round` corner.
fn half_a_bubble(line: f32, vertical: f32) -> f32 {
    line / 2. + vertical
}

impl Shape {
    /// The sizes of a bubble while "Message text size" is `setting`.
    pub fn bubble_sizes(&self, setting: f32) -> BubbleSizes {
        let scaled = |size: f32| size * setting / PLAIN_SETTING;
        let base = self.base();
        let font = scaled(self.message_text_size).max(LEAST_TEXT);
        BubbleSizes {
            font: match self.scale {
                Some(scale) if self.message_text_size != base.message_text_size => {
                    device_pixels(font, scale) / scale
                }
                _ => font,
            },
            line: self
                .message_line_height
                .map_or(NATURAL_LINE, |line| line / self.message_text_size),
            name: RowText {
                size: scaled(self.message_name_size),
                weight: self.message_name_weight,
            },
            time: self.message_time_size,
            side: self.bubble_side_padding,
            vertical: self.bubble_vertical_padding,
            corner: self.bubble_corner,
            small_corner: self.bubble_small_corner,
            small_corners: self.bubble_small_corners,
            tail: match self.bubble_tail {
                BubbleTail::None => None,
                BubbleTail::LastInRun => Some(TailSize {
                    width: self.bubble_tail_width,
                    height: self.bubble_tail_height,
                }),
            },
            margin: self.message_side_margin,
            row_padding: self.message_vertical_padding,
            reply: ReplySizes {
                line: self.reply_line_width,
                corner: self.reply_corner,
                padding: self.reply_padding,
                text: self.reply_text_size,
            },
            time_color: self.message_time_color,
            checks_color: self.message_checks_color,
            media_time: self.message_media_time,
            media_reactions: self.message_media_reactions,
            album_edge: self.message_album_edge,
            code_fill: self.message_code_fill,
            preview_fill: self.message_preview_fill,
            shadow: match self.bubble_shadow {
                BubbleShade::None => None,
                BubbleShade::Soft => Some(BubbleShadow {
                    size: self.bubble_shadow_size,
                    strength: self.bubble_shadow_strength,
                }),
            },
            beside_picture: (self.bubble_side_padding != base.bubble_side_padding)
                .then_some(self.bubble_side_padding - BORDER),
            own_box: self.bubble_side_padding != base.bubble_side_padding
                || self.bubble_vertical_padding != base.bubble_vertical_padding
                || self.bubble_corner != base.bubble_corner,
            own_time: self.message_time_size != base.message_time_size
                || self.message_text_size != base.message_text_size,
            base_time_place: time_place(base.bubble_side_padding, base.bubble_vertical_padding),
        }
    }

    /// The largest corner `round` gives at any text size setting, with this
    /// padding above and below the text.
    pub(super) fn round_corner(&self, vertical: f32) -> f32 {
        half_a_bubble(
            self.message_line() * LARGEST_SETTING / PLAIN_SETTING,
            vertical,
        )
    }

    /// The least height of a line that holds the messages' text and the time
    /// on it.
    pub(super) fn least_message_line(&self) -> f32 {
        self.message_text_size.max(self.message_time_size) * 1.2
    }

    /// The height of a line of messages' text at the setting's 14.
    pub(super) fn message_line(&self) -> f32 {
        self.message_line_height
            .unwrap_or(self.message_text_size * NATURAL_LINE)
    }
}

impl BubbleSizes {
    /// Classic's, at the text size every new Quill has.
    pub fn built_in() -> Self {
        super::classic(Density::Standard).bubble_sizes(PLAIN_SETTING)
    }

    /// The corner of a bubble in a theme whose own is `theme`.
    pub fn corner_in(&self, theme: f32) -> f32 {
        self.radius(self.corner, theme)
    }

    /// The small corner, in the same way.
    pub fn small_corner_in(&self, theme: f32) -> f32 {
        self.radius(self.small_corner, theme)
    }

    fn radius(&self, corner: Corner, theme: f32) -> f32 {
        match corner {
            Corner::Auto => theme,
            Corner::Pixels(corner) => corner,
            Corner::Round => half_a_bubble((self.font * self.line).round(), self.vertical),
        }
    }

    /// What a sender's photo keeps from the bubble beyond the kit's gap, so
    /// that a tail fits between them.
    pub fn beyond_photo_gap(&self) -> f32 {
        self.tail
            .map_or(0., |tail| (tail.width + BEFORE_TAIL - PHOTO_GAP).max(0.))
    }

    /// What a padded bubble adds to the width of its content.
    pub fn chrome(&self) -> f32 {
        2. * self.side
    }

    /// The same in whole pixels, never less.
    pub fn whole_chrome(&self) -> i32 {
        self.chrome().ceil() as i32
    }

    /// What a bubble led by a picture adds to the picture's width.
    pub fn led_chrome(&self) -> f32 {
        2. * BORDER
    }

    /// Padding inside the bubble's line: left and right, above and below.
    pub fn padding(&self) -> (f32, f32) {
        (self.side - BORDER, self.vertical - BORDER)
    }

    /// Left and right of a caption, reactions and other text under a
    /// picture that fills the bubble.
    pub fn beside_picture(&self) -> f32 {
        self.beside_picture.unwrap_or(BESIDE_PICTURE)
    }

    /// Where the time stands, from the inside of the bubble's line: the
    /// text's right edge, a little under the text's last line. A row without
    /// a bubble (`plain`) has no paddings of its own and keeps the base's place.
    pub fn time_place(&self, plain: bool) -> (f32, f32) {
        if plain {
            self.base_time_place
        } else {
            time_place(self.side, self.vertical)
        }
    }

    /// The same for a time on a line of its own under pictures that fill the
    /// bubble. The bases have it at the bubble's edge.
    pub fn time_place_under_picture(&self, plain: bool) -> (f32, f32) {
        if self.own_box && !plain {
            self.time_place(plain)
        } else {
            (0., 0.)
        }
    }

    /// The room the text leaves on its last line for its time, which is
    /// `drawn` wide. `usual` is what such a time takes at 12 with some space
    /// before it. The bases leave that wherever the time fits in it, so lines
    /// break where they always did; a long "edited", a long view count or a
    /// wide font gets what it needs. With a file's own text or time size it is
    /// the drawn width with its space, and never less than the usual.
    pub fn time_room(&self, usual: f32, drawn: f32) -> f32 {
        if self.own_time {
            (drawn + BEFORE_TIME).max(usual * self.time / 12.)
        } else if drawn > usual {
            drawn + BEFORE_TIME
        } else {
            usual
        }
    }

    /// The room a bubble led by a picture keeps for a time under the picture.
    /// The bases count the usual one there, whatever is drawn: the time has a
    /// line of its own or the caption's room.
    pub fn time_room_under_picture(&self, usual: f32, drawn: f32) -> f32 {
        if self.own_time {
            self.time_room(usual, drawn)
        } else {
            usual
        }
    }

    /// What a picture's width leaves beside [`Self::time_room_under_picture`];
    /// `drawn` is what the time's pill takes. The bases leave less than that.
    pub fn beside_time_on_picture(&self, drawn: f32) -> f32 {
        if self.own_time {
            drawn
        } else {
            BESIDE_TIME_ON_PICTURE
        }
    }

    /// The least width of a picture with the time on it: `room` is its
    /// [`Self::time_room`], and its pill takes `pill` more than the time's
    /// `drawn`. The bases leave less beside the room than a pill takes, which
    /// is enough while the time is shorter than its room.
    pub fn least_picture_with_time(&self, room: f32, drawn: f32, pill: f32) -> f32 {
        if self.own_time {
            (room + pill).max(drawn + pill)
        } else {
            (room + BESIDE_TIME_ON_PICTURE).max(drawn + pill)
        }
    }

    /// What a caption beside its paddings needs beyond the room of 22 the
    /// layout of pictures counts for them (`bubble_layout::CAPTION_CHROME`).
    pub fn beyond_caption_chrome(&self) -> i32 {
        let drawn = (2. * self.beside_picture()).ceil() as i32;
        (drawn - crate::bubble_layout::CAPTION_CHROME).max(0)
    }

    /// A corner of the bubble as a picture filling it has it.
    pub fn picture_corner(corner: f32) -> f32 {
        (corner - BORDER).max(0.)
    }
}

/// A menu's sizes, and those of its rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuSizes {
    pub corner: Corner,
    pub side: f32,
    pub vertical: f32,
    pub row_height: Option<f32>,
    pub row_corner: Corner,
    pub text: f32,
    icon_left: f32,
    text_left: f32,
    pub divider_gap: f32,
    /// A line under "Open in new window" in a chat's menu.
    pub line_under_new_window: bool,
}

/// The icon of a menu's row.
pub(super) const MENU_ICON: f32 = 16.;
/// Above and below the text of a row whose height a file gives.
pub(super) const IN_HIGH_ROW: f32 = 4.;
/// The same where the height is the text's.
const IN_ROW: f32 = 6.;

impl Shape {
    pub fn menu_sizes(&self) -> MenuSizes {
        MenuSizes {
            corner: self.menu_corner,
            side: self.menu_side_padding,
            vertical: self.menu_vertical_padding,
            row_height: self.menu_row_height,
            row_corner: self.menu_row_corner,
            text: self.menu_row_text_size,
            icon_left: self.menu_row_icon_left,
            text_left: self.menu_row_text_left,
            divider_gap: self.menu_divider_gap,
            line_under_new_window: self.menu_new_window_line == Shown::Shown,
        }
    }
}

impl MenuSizes {
    /// Left and right inside a row.
    pub fn row_side(&self) -> f32 {
        (self.icon_left - self.side).max(0.)
    }

    /// Between a row's icon and its text.
    pub fn row_gap(&self) -> f32 {
        (self.text_left - self.icon_left - MENU_ICON).max(0.)
    }

    /// Above and below a row's text. A row whose height is given is higher
    /// only when its text has more lines.
    pub fn row_vertical(&self) -> f32 {
        match self.row_height {
            Some(_) => IN_HIGH_ROW,
            None => IN_ROW,
        }
    }

    /// From the menu's outer edge to its rows, its line included.
    pub fn inset(&self) -> (f32, f32) {
        (self.side + BORDER, self.vertical + BORDER)
    }
}
