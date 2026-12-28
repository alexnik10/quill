//! The one table of values a style decides. Adding a value is one entry
//! here and the place that draws it.
//!
//! Sizes are pixels at the kit's fixed 16px rem; the interface scale zooms
//! whole windows after them.

use super::choices::*;
use super::rows::NATURAL_LINE;
use super::value::{Corner, FontName, Kind, Paddings, device_pixels, limits};
use crate::layout_style::LayoutStyle;

/// Declare a table of tokens: the struct drawing code reads, and beside
/// each field all a style file needs to know about it.
///
/// An entry is its help, the field and its type, the name in a file, the
/// kind with its limits, the Quill version that first had it, and
/// `standard | compact` for Classic and for Floating. Classic's are also
/// what a Floating window draws while it is too narrow for cards. Then,
/// where wanted, `only` for a value one base alone draws, `sum` for values
/// that are added up to one length, `standard_only` for a value whose `auto` is
/// the smaller one in Compact, and `was` for names it had before.
macro_rules! tokens {
    (
        $(#[$meta:meta])*
        pub struct $Table:ident;
        removed $removed:expr;
        settle $settle:expr;
        $(
            $(#[doc = $help:literal])+
            $field:ident: $ty:ty = $name:literal, $kind:expr, since $since:expr,
                classic $c:expr, $cc:expr; floating $f:expr, $fc:expr;
                $(only $only:expr;)? $(sum $sum:literal;)? $(standard_only $tight:literal;)? $(was $was:expr;)?
        )+
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $Table {
            /// The situation these values were finished for.
            pub at: $crate::style::Situation,
            /// Set when the values that differ from the base's are whole
            /// device pixels of a window drawn at this scale.
            pub scale: Option<f32>,
            $( $(#[doc = $help])+ pub $field: $ty, )+
        }

        impl $crate::style::resolve::Table for $Table {
            const TOKENS: &'static [$crate::style::resolve::Token<Self>] = &[$(
                $crate::style::resolve::Token {
                    name: $name,
                    old_names: { let _names: &'static [&'static str] = &[]; $(let _names: &'static [&'static str] = $was;)? _names },
                    kind: $kind,
                    help: &[$($help,)+],
                    since: $since,
                    only: { let _only: Option<$crate::layout_style::LayoutStyle> = None; $(let _only = Some($only);)? _only },
                    sum: { let _sum: Option<&'static str> = None; $(let _sum = Some($sum);)? _sum },
                    standard_only: { let _tight = false; $(let _tight = $tight;)? _tight },
                    read: |shape| $crate::style::value::Field::value(&shape.$field),
                    write: |shape, value| {
                        if let Some(value) = $crate::style::value::Field::from_value(value) {
                            shape.$field = value;
                        }
                    },
                },
            )+];

            const REMOVED: &'static [&'static str] = $removed;

            fn built_in(at: $crate::style::Situation) -> Self {
                use $crate::{density::Density, layout_style::Look};
                Self {
                    at,
                    scale: None,
                    $( $field: match (at.look, at.density) {
                        (Look::Lines, Density::Standard) => $c,
                        (Look::Lines, Density::Compact) => $cc,
                        (Look::Cards, Density::Standard) => $f,
                        (Look::Cards, Density::Compact) => $fc,
                    }, )+
                }
            }

            fn at_scale(&mut self, scale: f32) {
                self.scale = Some(scale);
            }

            fn settle(&mut self, changes: &mut $crate::style::resolve::Changes<'_>) {
                let settle: fn(&mut Self, &mut $crate::style::resolve::Changes<'_>) = $settle;
                settle(self, changes);
            }
        }
    };
}
#[cfg(test)]
pub(super) use tokens;

const fn length(least: f32, most: f32) -> Kind {
    Kind::Length(limits(least, most))
}

const fn line_height(least: f32, most: f32) -> Kind {
    Kind::LineHeight(limits(least, most))
}

const fn corner(least: f32, most: f32) -> Kind {
    Kind::Corner(limits(least, most))
}

/// The reply strip's paddings: 2 of line and 8 before the text at its left.
const REPLY_PADDING: Paddings = Paddings {
    top: 4.,
    right: 8.,
    bottom: 4.,
    left: 10.,
};

/// The Quill version style files came with.
const FIRST: &str = "2026.1227";
/// The controls, dialogs and what came with them.
pub(super) const CONTROLS: &str = "2026.1228.7571";
/// The press, the shade of a bubble, the movements, the font and the icons. A
/// release has its number only once it is built (its day and the count of
/// commits), so what is not in one yet names the last release without it, which
/// stays true.
pub(super) const MOTION: &str = "after 2026.1228.7571";

tokens! {
    /// The finished values of a style for one [`Situation`](super::Situation):
    /// what drawing code reads.
    pub struct Shape;
    removed &[];
    settle Shape::apply_rules;

    /// Buttons, tabs and fields of the side bar, the title bar and the message field.
    controls: ControlSize = "controls.size", Kind::Choice(ControlSize::NAMES), since FIRST,
        classic ControlSize::Medium, ControlSize::Small;
        floating ControlSize::Medium, ControlSize::Small;
    /// Height of every window's title bar.
    title_bar_height: f32 = "title_bar.height", length(24., 48.), since FIRST,
        classic 34., 26.; floating 34., 26.;

    /// Space left and right of everything in the side bar but the chats.
    sidebar_side_padding: f32 = "sidebar.side_padding", length(4., 20.), since FIRST,
        classic 12., 8.; floating 12., 8.;
    /// Space above and below everything in the side bar.
    sidebar_vertical_padding: f32 = "sidebar.vertical_padding", length(0., 24.), since FIRST,
        classic 12., 8.; floating 12., 8.;
    /// Space under everything in the side bar; as `sidebar.vertical_padding` unless the file sets it. At 0 the list goes down to the edge.
    sidebar_bottom_padding: f32 = "sidebar.bottom_padding", length(0., 24.), since CONTROLS,
        classic 12., 8.; floating 12., 8.;
    /// Space between the side bar's header, folder tabs, search field and list.
    sidebar_gap: f32 = "sidebar.gap", length(0., 24.), since FIRST,
        classic 8., 4.; floating 8., 4.;

    /// Space left and right of the chats' rows; at 0 they run from edge to edge.
    chat_list_side_padding: f32 = "chat_list.side_padding", length(0., 20.), since FIRST,
        classic 12., 8.; floating 12., 8.;
    /// Height of a chat's row with two lines of text.
    chat_row_height: f32 = "chat_row.height", length(32., 120.), since FIRST,
        classic 64., 40.; floating 72., 40.; sum "chat row";
    /// What each line of text past the second adds to the row.
    chat_row_extra_line: f32 = "chat_row.extra_line", length(12., 40.), since FIRST,
        classic 16., 20.; floating 16., 20.; sum "chat row";
    /// What the strip of folder tags adds to the row.
    chat_row_tags: f32 = "chat_row.tags", length(24., 48.), since FIRST,
        classic 24., 24.; floating 24., 24.; sum "chat row";
    /// The chat's picture in its row.
    chat_row_photo: f32 = "chat_row.photo", length(24., 72.), since FIRST,
        classic 46., 32.; floating 54., 32.;
    /// The thin line around profile pictures, here and everywhere.
    avatar_line: Shown = "avatar.line", Kind::Choice(Shown::NAMES), since CONTROLS,
        classic Shown::Shown, Shown::Shown; floating Shown::Shown, Shown::Shown;
    /// Space left and right inside a row.
    chat_row_side_padding: f32 = "chat_row.side_padding", length(0., 20.), since FIRST,
        classic 8., 4.; floating 8., 4.;
    /// Space between the picture and the text.
    chat_row_gap: f32 = "chat_row.gap", length(4., 20.), since FIRST,
        classic 12., 8.; floating 12., 8.;
    /// Space between the title and the line under it.
    chat_row_text_gap: f32 = "chat_row.text.gap", length(0., 12.), since FIRST,
        classic 2., 0.; floating 2., 0.;
    /// Height of one line of a row's text; auto is the font's own.
    chat_row_line_height: Option<f32> = "chat_row.text.line_height", line_height(16., 32.), since FIRST,
        classic None, Some(18.); floating None, Some(18.);
    /// Corners of the rows in the chat list, in Contacts, in search results and in Saved Messages; auto is the theme's in Classic and follows the card in Floating.
    chat_row_corner: Corner = "chat_row.corner", corner(0., 36.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;
    /// The open chat's row: a tint of the accent, or the accent itself. On glass cards the open row is glass.
    chat_row_open_fill: OpenFill = "chat_row.open.fill", Kind::Choice(OpenFill::NAMES), since FIRST,
        classic OpenFill::Tint, OpenFill::Tint; floating OpenFill::Solid, OpenFill::Solid;
    /// Where a row's lines of text stand: together in its middle, or each at its own place from the top.
    chat_row_lines: RowLines = "chat_row.lines", Kind::Choice(RowLines::NAMES), since FIRST,
        classic RowLines::Centred, RowLines::Centred; floating RowLines::Centred, RowLines::Centred;
    /// From the top of the row to the top of the name's line, when the lines are fixed.
    chat_row_name_top: f32 = "chat_row.name.top", length(0., 60.), since FIRST,
        classic 10., 2.; floating 14., 2.;
    /// From the top of the row to the top of the second line, when the lines are fixed. A third line stands `chat_row.extra_line` under it.
    chat_row_preview_top: f32 = "chat_row.preview.top", length(12., 100.), since FIRST,
        classic 34., 21.; floating 38., 21.;
    /// Size of the name.
    chat_row_name_size: f32 = "chat_row.name.text.size", length(10., 18.), since FIRST,
        classic 14., 14.; floating 14., 14.;
    /// Weight of the name; 400 is regular, 600 semibold, 700 bold.
    chat_row_name_weight: f32 = "chat_row.name.text.weight", Kind::Weight, since FIRST,
        classic 600., 600.; floating 600., 600.;
    /// Size of the emoji a person has set behind their name.
    chat_row_name_emoji: f32 = "chat_row.name.emoji.size", length(10., 24.), since CONTROLS,
        classic 14., 14.; floating 14., 14.;
    /// The bell behind the name of a muted chat. Without it a screen reader still says that the chat is muted.
    chat_row_muted_bell: Shown = "chat_row.muted.bell", Kind::Choice(Shown::NAMES), since CONTROLS,
        classic Shown::Shown, Shown::Shown; floating Shown::Shown, Shown::Shown;
    /// Size of the lines under the name: message, draft, typing, topics.
    chat_row_preview_size: f32 = "chat_row.preview.text.size", length(10., 18.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Weight of the lines under the name.
    chat_row_preview_weight: f32 = "chat_row.preview.text.weight", Kind::Weight, since FIRST,
        classic 400., 400.; floating 400., 400.;
    /// Color of the word that stands for a picture or file without a text, such as Photo.
    chat_row_label_color: LabelColor = "chat_row.label.color", Kind::Choice(LabelColor::NAMES), since CONTROLS,
        classic LabelColor::Muted, LabelColor::Muted; floating LabelColor::Muted, LabelColor::Muted;
    /// An album under the name: the picture of its last message, or up to three pictures and its caption. Quill shows those that came while it was running or are in a chat you opened.
    chat_row_album: AlbumLine = "chat_row.album", Kind::Choice(AlbumLine::NAMES), since CONTROLS,
        classic AlbumLine::One, AlbumLine::One; floating AlbumLine::One, AlbumLine::One;
    /// Size of the time.
    chat_row_time_size: f32 = "chat_row.time.text.size", length(10., 16.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Weight of the time.
    chat_row_time_weight: f32 = "chat_row.time.text.weight", Kind::Weight, since FIRST,
        classic 400., 400.; floating 400., 400.;
    /// Height of the unread counter, and its least width. The dot of a chat marked as unread is 0.6 of it.
    chat_row_counter_height: f32 = "chat_row.counter.height", length(14., 28.), since FIRST,
        classic 20., 20.; floating 20., 20.;
    /// Space left and right of the number in the counter.
    chat_row_counter_side_padding: f32 = "chat_row.counter.side_padding", length(0., 12.), since FIRST,
        classic 6., 6.; floating 6., 6.;
    /// Size of the number in the counter.
    chat_row_counter_size: f32 = "chat_row.counter.text.size", length(8., 16.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Weight of the number in the counter.
    chat_row_counter_weight: f32 = "chat_row.counter.text.weight", Kind::Weight, since FIRST,
        classic 600., 600.; floating 600., 600.;
    /// The green dot of someone who is online, without the ring around it.
    chat_row_online_size: f32 = "chat_row.online.size", length(5., 20.), since FIRST,
        classic 9., 9.; floating 9., 9.;
    /// The mark of a running voice chat on the picture, without the ring around it.
    chat_row_call_size: f32 = "chat_row.call.size", length(10., 20.), since FIRST,
        classic 14., 14.; floating 14., 14.;
    /// The @ of an unread mention beside the counter.
    chat_row_mention_size: f32 = "chat_row.mention.size", length(10., 24.), since FIRST,
        classic 16., 16.; floating 16., 16.;
    /// The picture of the Archived chats row and of a community shown as one chat.
    archive_row_photo: f32 = "archive_row.photo", length(24., 72.), since FIRST,
        classic 46., 32.; floating 46., 32.;

    /// Height of a topic's row in a forum's list of topics.
    topic_row_height: f32 = "topic_row.height", length(32., 120.), since FIRST,
        classic 64., 40.; floating 64., 40.;
    /// The topic's icon in its row.
    topic_row_photo: f32 = "topic_row.photo", length(24., 72.), since FIRST,
        classic 46., 32.; floating 46., 32.;

    /// Space left and right in the bar above a chat.
    header_side_padding: f32 = "header.side_padding", length(0., 40.), since FIRST,
        classic 16., 12.; floating 16., 12.;
    /// Space above and below the title and buttons in that bar.
    header_vertical_padding: f32 = "header.vertical_padding", length(0., 24.), since FIRST,
        classic 8., 4.; floating 8., 4.;
    /// Height of one line of the title and status; auto is the font's own.
    header_line_height: Option<f32> = "header.text.line_height", line_height(16., 32.), since FIRST,
        classic None, Some(18.); floating None, Some(18.);

    /// Height of the bar above a chat, with the line under it; auto fits the title and the status with header.vertical_padding around them. In Compact it is auto unless the file has a value for Compact.
    header_height: Option<f32> = "header.height", line_height(36., 96.), since FIRST,
        classic None, None; floating None, None; standard_only true;
    /// Size of the title in that bar.
    header_name_size: f32 = "header.name.text.size", length(10., 20.), since FIRST,
        classic 14., 14.; floating 14., 14.;
    /// Weight of the title; 400 is regular, 600 semibold, 700 bold.
    header_name_weight: f32 = "header.name.text.weight", Kind::Weight, since FIRST,
        classic 600., 600.; floating 600., 600.;
    /// Size of the status under the title.
    header_status_size: f32 = "header.status.text.size", length(10., 18.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Width of each button in that bar.
    header_button_width: f32 = "header.button.width", length(24., 56.), since FIRST,
        classic 32., 32.; floating 32., 32.;
    /// The square in such a button that lights under the pointer and takes the click.
    header_button_press: f32 = "header.button.press_area", length(24., 56.), since FIRST,
        classic 32., 32.; floating 32., 32.;
    /// Corners of that square; auto is the theme's, round makes it a circle.
    header_button_corner: Corner = "header.button.corner", corner(0., 28.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;
    /// Space between these buttons.
    header_gap: f32 = "header.gap", length(0., 16.), since FIRST,
        classic 4., 4.; floating 4., 4.;
    /// The chat's picture before its title while the window shows one column, the list or the chat.
    header_narrow_photo: Shown = "header.narrow_photo", Kind::Choice(Shown::NAMES), since CONTROLS,
        classic Shown::Hidden, Shown::Hidden; floating Shown::Hidden, Shown::Hidden;

    /// Height of the pinned message bar, with the line under it. In Floating it has no line and 4 more under the text.
    pinned_bar_height: f32 = "pinned_bar.height", length(33., 80.), since FIRST,
        classic 55., 37.; floating 55., 37.;
    /// Height of the stripe that shows which pinned message is on.
    pinned_bar_stripe: f32 = "pinned_bar.stripe", length(16., 64.), since FIRST,
        classic 34., 32.; floating 34., 32.;
    /// Height of one line of text in the pinned bar; auto is the font's own.
    pinned_bar_line_height: Option<f32> = "pinned_bar.text.line_height", line_height(16., 32.), since FIRST,
        classic None, Some(16.); floating None, Some(16.);

    /// Size of the label in the pinned bar.
    pinned_bar_label_size: f32 = "pinned_bar.label.text.size", length(10., 18.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Weight of the label; 400 is regular, 500 medium, 600 semibold.
    pinned_bar_label_weight: f32 = "pinned_bar.label.text.weight", Kind::Weight, since FIRST,
        classic 500., 500.; floating 500., 500.;
    /// Size of the message under the label.
    pinned_bar_preview_size: f32 = "pinned_bar.preview.text.size", length(10., 18.), since FIRST,
        classic 14., 14.; floating 14., 14.;
    /// Color of that message.
    pinned_bar_preview_color: PinnedText = "pinned_bar.preview.color", Kind::Choice(PinnedText::NAMES), since CONTROLS,
        classic PinnedText::Text, PinnedText::Text; floating PinnedText::Text, PinnedText::Text;
    /// A small picture before the text when the pinned message has one.
    pinned_bar_picture: Shown = "pinned_bar.picture", Kind::Choice(Shown::NAMES), since CONTROLS,
        classic Shown::Hidden, Shown::Hidden; floating Shown::Hidden, Shown::Hidden;
    /// The square of the pinned bar's button that lights under the pointer and takes the click.
    pinned_bar_button_press: f32 = "pinned_bar.button.press_area", length(24., 56.), since FIRST,
        classic 24., 24.; floating 24., 24.;
    /// Corners of that square; auto is the theme's, round makes it a circle.
    pinned_bar_button_corner: Corner = "pinned_bar.button.corner", corner(0., 28.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;

    /// Width of the column of folders beside the chat list.
    folder_rail_width: f32 = "folder_rail.width", length(60., 120.), since FIRST,
        classic 68., 68.; floating 68., 68.;
    /// Width of that column when it shows the folders' pictures alone.
    folder_rail_icons_width: f32 = "folder_rail.icons.width", length(44., 120.), since FIRST,
        classic 52., 52.; floating 52., 52.;
    /// Least height of a folder in the column; auto fits its picture and name with 8 above and below. A long name makes it higher. In Compact it is auto unless the file has a value for Compact.
    folder_rail_item_height: Option<f32> = "folder_rail.item.height", line_height(32., 120.), since FIRST,
        classic None, None; floating None, None; standard_only true;
    /// Size of the folders' names in the column.
    folder_rail_item_size: f32 = "folder_rail.item.text.size", length(10., 16.), since FIRST,
        classic 10., 10.; floating 10., 10.;
    /// Weight of these names; 400 is regular, 600 semibold.
    folder_rail_item_weight: f32 = "folder_rail.item.text.weight", Kind::Weight, since FIRST,
        classic 400., 400.; floating 400., 400.;
    /// The open folder in the column: a bar at its edge, or a tint behind all of it.
    folder_rail_mark: RailMark = "folder_rail.mark", Kind::Choice(RailMark::NAMES), since FIRST,
        classic RailMark::Bar, RailMark::Bar; floating RailMark::Bar, RailMark::Bar;
    /// The ring in the column's color around a counter, which counts for nothing in its height.
    folder_rail_counter_ring: f32 = "folder_rail.counter.ring", length(0., 4.), since FIRST,
        classic 0., 0.; floating 0., 0.;

    /// Height of a folder in the strip over the chat list; auto is the strip's own. In Compact it is auto unless the file has a value for Compact.
    folder_tabs_height: Option<f32> = "folder_tabs.height", line_height(24., 56.), since FIRST,
        classic None, None; floating None, None; standard_only true;
    /// Size of the folders' names in the strip.
    folder_tabs_size: f32 = "folder_tabs.text.size", length(10., 18.), since FIRST,
        classic 14., 14.; floating 14., 14.;
    /// Weight of these names; 400 is regular, 600 semibold.
    folder_tabs_weight: f32 = "folder_tabs.text.weight", Kind::Weight, since FIRST,
        classic 400., 400.; floating 400., 400.;
    /// The open folder in the strip: a line under it, or a pill in the accent behind it.
    folder_tabs_mark: TabMarkShape = "folder_tabs.mark", Kind::Choice(TabMarkShape::NAMES), since FIRST,
        classic TabMarkShape::Line, TabMarkShape::Line; floating TabMarkShape::Pill, TabMarkShape::Pill;
    /// The line is as wide as the folder with its picture and counter, or as its name.
    folder_tabs_mark_width: MarkWidth = "folder_tabs.mark.width", Kind::Choice(MarkWidth::NAMES), since FIRST,
        classic MarkWidth::Tab, MarkWidth::Tab; floating MarkWidth::Tab, MarkWidth::Tab;
    /// Height of the line.
    folder_tabs_mark_height: f32 = "folder_tabs.mark.height", length(1., 6.), since FIRST,
        classic 2., 2.; floating 2., 2.;
    /// Ends of the line; round makes them half circles.
    folder_tabs_mark_corner: Corner = "folder_tabs.mark.corner", corner(0., 3.), since FIRST,
        classic Corner::Pixels(0.), Corner::Pixels(0.); floating Corner::Pixels(0.), Corner::Pixels(0.);

    /// Height of the unread counter on a folder, in the column and in the strip, and its least width.
    folder_counter_height: f32 = "folder_counter.height", length(12., 24.), since FIRST,
        classic 16., 16.; floating 16., 16.;
    /// Space left and right of the number in that counter.
    folder_counter_side_padding: f32 = "folder_counter.side_padding", length(0., 10.), since FIRST,
        classic 4., 4.; floating 4., 4.;
    /// Size of the number.
    folder_counter_size: f32 = "folder_counter.text.size", length(8., 16.), since FIRST,
        classic 10., 10.; floating 10., 10.;
    /// Weight of the number.
    folder_counter_weight: f32 = "folder_counter.text.weight", Kind::Weight, since FIRST,
        classic 600., 600.; floating 600., 600.;

    /// Height of the message field's bar while the message has one line, without the line above it.
    composer_height: f32 = "composer.height", length(32., 80.), since FIRST,
        classic 56., 40.; floating 56., 40.;
    /// Space between the message field and the buttons beside it.
    composer_gap: f32 = "composer.gap", length(0., 24.), since FIRST,
        classic 8., 4.; floating 8., 4.;
    /// Space left and right in the message field's bar.
    composer_side_padding: f32 = "composer.side_padding", length(0., 40.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Width of each button beside the message field.
    composer_button_width: f32 = "composer.button.width", length(24., 56.), since FIRST,
        classic 32., 32.; floating 32., 32.;
    /// The square in such a button that lights under the pointer and takes the click; for Send it is the size of the circle.
    composer_button_press: f32 = "composer.button.press_area", length(24., 56.), since FIRST,
        classic 32., 32.; floating 32., 32.;
    /// Corners of that square; auto is the theme's, round makes it a circle. Send and the microphone are always round.
    composer_button_corner: Corner = "composer.button.corner", corner(0., 28.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;
    /// The emoji button stands before the message field, or after it beside Send.
    composer_emoji_place: EmojiPlace = "composer.emoji.place", Kind::Choice(EmojiPlace::NAMES), since FIRST,
        classic EmojiPlace::First, EmojiPlace::First; floating EmojiPlace::First, EmojiPlace::First;
    /// The Aa button with the text formats. Without it they are in the field's own menu under Formatting and on the keyboard.
    composer_format_button: Shown = "composer.format.button", Kind::Choice(Shown::NAMES), since FIRST,
        classic Shown::Shown, Shown::Shown; floating Shown::Shown, Shown::Shown;
    /// Send as a picture on a filled circle, or as the picture alone in the accent.
    composer_send_shape: SendShape = "composer.send.shape", Kind::Choice(SendShape::NAMES), since FIRST,
        classic SendShape::Circle, SendShape::Circle; floating SendShape::Circle, SendShape::Circle;
    /// Height of the bar over the message field for a reply, an edit or a forward; auto fits its text. With a height the options of a forward are in a menu on that bar. In Compact it is auto unless the file has a value for Compact.
    composer_bar_height: Option<f32> = "composer_bar.height", line_height(46., 80.), since FIRST,
        classic None, None; floating None, None; standard_only true;
    /// Height of a channel's bar with Mute in place of the message field, with the line above it. The bar with Join has the same height.
    channel_bar_height: f32 = "channel_bar.height", length(32., 80.), since FIRST,
        classic 52., 36.; floating 52., 36.;

    /// Height of the bar with Start, Join, Unblock or Restart in place of the message field, with the line above it; auto is the button with 12 around it. In Compact it is auto unless the file has a value for Compact.
    bottom_bar_height: Option<f32> = "bottom_bar.height", line_height(36., 80.), since FIRST,
        classic None, None; floating None, None; standard_only true;
    /// The bars with Join, Start, Unblock and the like hold a button, or are one from edge to edge.
    bottom_bar_action: BottomAction = "bottom_bar.action", Kind::Choice(BottomAction::NAMES), since FIRST,
        classic BottomAction::Button, BottomAction::Button; floating BottomAction::Button, BottomAction::Button;

    /// Space under each message.
    message_gap: f32 = "message.gap", length(0., 24.), since FIRST,
        classic 4., 0.; floating 4., 0.;
    /// Extra space above the first message of another sender.
    message_run_gap: f32 = "message.run_gap", length(0., 40.), since FIRST,
        classic 8., 4.; floating 8., 4.;

    /// Space above and below each bubble in its row. Two bubbles are twice this and `message.gap` apart.
    message_vertical_padding: f32 = "message.vertical_padding", length(0., 12.), since FIRST,
        classic 2., 2.; floating 2., 2.;
    /// From the edge of the chat to the bubbles, or to the pictures beside them.
    message_side_margin: f32 = "message.side_margin", length(4., 24.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Size of the messages' text while Message text size in Settings is 14; other sizes there make it larger or smaller by as much.
    message_text_size: f32 = "message.text.size", length(12., 20.), since FIRST,
        classic 14., 14.; floating 14., 14.;
    /// Height of one line of the messages' text at that size; auto is 1.4 times the size.
    message_line_height: Option<f32> = "message.text.line_height", line_height(14., 40.), since FIRST,
        classic None, None; floating None, None;
    /// Size of the sender's name in a bubble. It follows Message text size in Settings as the text does.
    message_name_size: f32 = "message.name.text.size", length(10., 20.), since FIRST,
        classic 13.02, 13.02; floating 13.02, 13.02;
    /// Weight of the sender's name; 400 is regular, 600 semibold, 700 bold.
    message_name_weight: f32 = "message.name.text.weight", Kind::Weight, since FIRST,
        classic 600., 600.; floating 600., 600.;
    /// Size of the time in a bubble and of what stands beside it.
    message_time_size: f32 = "message.time.text.size", length(10., 16.), since FIRST,
        classic 12., 12.; floating 12., 12.;
    /// Color of the time in a bubble and of what stands beside it. Where a color of the theme could not be read on a bubble it is made darker or lighter.
    message_time_color: MetaColor = "message.time.color", Kind::Choice(MetaColor::NAMES), since CONTROLS,
        classic MetaColor::Quiet, MetaColor::Quiet; floating MetaColor::Quiet, MetaColor::Quiet;
    /// Color of the checks that say a message was sent and read; quiet is the time's own.
    message_checks_color: MetaColor = "message.checks.color", Kind::Choice(MetaColor::NAMES), since CONTROLS,
        classic MetaColor::Quiet, MetaColor::Quiet; floating MetaColor::Quiet, MetaColor::Quiet;
    /// The time of a photo, video or sticker without a bubble: on it, or beside it.
    message_media_time: TimePlace = "message.media.time", Kind::Choice(TimePlace::NAMES), since CONTROLS,
        classic TimePlace::OnPicture, TimePlace::OnPicture; floating TimePlace::OnPicture, TimePlace::OnPicture;
    /// The reactions to a photo or video: under it, or on it where there is room.
    message_media_reactions: ReactionPlace = "message.media.reactions", Kind::Choice(ReactionPlace::NAMES), since CONTROLS,
        classic ReactionPlace::Under, ReactionPlace::Under; floating ReactionPlace::Under, ReactionPlace::Under;
    /// An album under a reply or a forward: inside the bubble's paddings, or from edge to edge.
    message_album_edge: AlbumEdge = "message.album.edge", Kind::Choice(AlbumEdge::NAMES), since CONTROLS,
        classic AlbumEdge::Padded, AlbumEdge::Padded; floating AlbumEdge::Padded, AlbumEdge::Padded;
    /// Code in a message, on a fill of its own or on the bubble.
    message_code_fill: CodeFill = "message.code.fill", Kind::Choice(CodeFill::NAMES), since CONTROLS,
        classic CodeFill::Filled, CodeFill::Filled; floating CodeFill::Filled, CodeFill::Filled;
    /// What is behind a link's preview: one color for all, or a tint of the bubble.
    message_preview_fill: PreviewFill = "message.link_preview.fill", Kind::Choice(PreviewFill::NAMES), since CONTROLS,
        classic PreviewFill::Own, PreviewFill::Own; floating PreviewFill::Own, PreviewFill::Own;

    /// From the bubble's edge to its text, left and right.
    bubble_side_padding: f32 = "bubble.side_padding", length(4., 24.), since FIRST,
        classic 13., 13.; floating 13., 13.;
    /// From the bubble's edge to its text, above and below.
    bubble_vertical_padding: f32 = "bubble.vertical_padding", length(3., 20.), since FIRST,
        classic 9., 9.; floating 9., 9.;
    /// Corners of a bubble; auto is the theme's, round is half the height of a bubble with one line. The paddings grow so that text stays inside a number or round, but not for auto.
    bubble_corner: Corner = "bubble.corner", corner(0., 30.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;
    /// The small corners, on the side the bubble hangs on.
    bubble_small_corner: Corner = "bubble.small_corner", corner(0., 30.), since FIRST,
        classic Corner::Pixels(5.), Corner::Pixels(5.); floating Corner::Pixels(5.), Corner::Pixels(5.);
    /// Which corners are small: the lower one always and the upper one where a bubble joins the one above, or both only where bubbles join.
    bubble_small_corners: SmallCorners = "bubble.small_corner.where", Kind::Choice(SmallCorners::NAMES), since FIRST,
        classic SmallCorners::AlwaysBelow, SmallCorners::AlwaysBelow; floating SmallCorners::AlwaysBelow, SmallCorners::AlwaysBelow;
    /// A tail outside the last bubble of a run, at the sender's side. Pictures and stickers without a bubble have none.
    bubble_tail: BubbleTail = "bubble.tail", Kind::Choice(BubbleTail::NAMES), since FIRST,
        classic BubbleTail::None, BubbleTail::None; floating BubbleTail::None, BubbleTail::None;
    /// How far the tail reaches out of the bubble.
    bubble_tail_width: f32 = "bubble.tail.width", length(2., 16.), since FIRST,
        classic 6., 6.; floating 6., 6.;
    /// Height of the tail.
    bubble_tail_height: f32 = "bubble.tail.height", length(4., 20.), since FIRST,
        classic 10., 10.; floating 10., 10.;

    /// Width of the line at the left of a reply's strip.
    reply_line_width: f32 = "reply.line.width", length(1., 6.), since FIRST,
        classic 2., 2.; floating 2., 2.;
    /// Corners of a reply's strip; auto is the theme's, round makes its ends half circles.
    reply_corner: Corner = "reply.corner", corner(0., 24.), since FIRST,
        classic Corner::Pixels(6.), Corner::Pixels(6.); floating Corner::Pixels(6.), Corner::Pixels(6.);
    /// From the edge of a reply's strip to its text; the line at its left counts.
    reply_padding: Paddings = "reply.padding", Kind::Paddings(limits(0., 24.)), since FIRST,
        classic REPLY_PADDING, REPLY_PADDING; floating REPLY_PADDING, REPLY_PADDING;
    /// Size of the name and the text in a reply's strip.
    reply_text_size: f32 = "reply.text.size", length(10., 18.), since FIRST,
        classic 14., 14.; floating 14., 14.;

    /// Under a message bubble: nothing, or a soft line below it. High contrast has none.
    bubble_shadow: BubbleShade = "bubble.shadow", Kind::Choice(BubbleShade::NAMES), since MOTION,
        classic BubbleShade::None, BubbleShade::None; floating BubbleShade::None, BubbleShade::None;
    /// How far that line reaches below the bubble.
    bubble_shadow_size: f32 = "bubble.shadow.size", length(1., 6.), since MOTION,
        classic 2., 2.; floating 2., 2.;
    /// How dark it is: 0.05 can hardly be seen, 0.5 is strong.
    bubble_shadow_strength: f32 = "bubble.shadow.strength", Kind::Ratio(limits(0.05, 0.5)), since MOTION,
        classic 0.2, 0.2; floating 0.2, 0.2;

    /// Corners of the menus of messages, chats and links; auto is the theme's, round is the largest corner a file can write.
    menu_corner: Corner = "menu.corner", corner(0., 24.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Pixels(16.), Corner::Pixels(16.);
    /// Space left and right of a menu's rows; at 0 they run from edge to edge.
    menu_side_padding: f32 = "menu.side_padding", length(0., 16.), since FIRST,
        classic 4., 4.; floating 4., 4.;
    /// Space above the first and below the last row of a menu.
    menu_vertical_padding: f32 = "menu.vertical_padding", length(0., 24.), since FIRST,
        classic 4., 4.; floating 4., 4.;
    /// Height of a menu's row; auto is its text with 6 above and below. A row with more lines is higher.
    menu_row_height: Option<f32> = "menu.row.height", line_height(24., 56.), since FIRST,
        classic None, None; floating None, None;
    /// Corners of a row's fill under the pointer; auto fits the menu's corners.
    menu_row_corner: Corner = "menu.row.corner", corner(0., 24.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;
    /// Size of a row's text.
    menu_row_text_size: f32 = "menu.row.text.size", length(10., 18.), since FIRST,
        classic 14., 14.; floating 14., 14.;
    /// From the menu's edge to a row's icon.
    menu_row_icon_left: f32 = "menu.row.icon.left", length(4., 40.), since FIRST,
        classic 16., 16.; floating 16., 16.;
    /// From the menu's edge to a row's text.
    menu_row_text_left: f32 = "menu.row.text.left", length(24., 90.), since FIRST,
        classic 44., 44.; floating 44., 44.;
    /// Space above and below a dividing line.
    menu_divider_gap: f32 = "menu.divider.gap", length(0., 16.), since FIRST,
        classic 4., 4.; floating 4., 4.;
    /// How the menus of messages, chats and links open, and the lists of choices: rising a little, growing out of their corner, or at once.
    menu_opening: MenuOpening = "menu.opening", Kind::Choice(MenuOpening::NAMES), since MOTION,
        classic MenuOpening::Rise, MenuOpening::Rise; floating MenuOpening::Pop, MenuOpening::Pop;
    /// A line under Open in new window in a chat's menu.
    menu_new_window_line: Shown = "menu.new_window.line", Kind::Choice(Shown::NAMES), since CONTROLS,
        classic Shown::Hidden, Shown::Hidden; floating Shown::Hidden, Shown::Hidden;

    /// The font of the whole interface, by its name in quotes: one that is installed, or "Open Sans", which Quill brings along. "" is Quill's usual one. A font chosen in Settings wins.
    font_family: FontName = "font.family", Kind::Font, since MOTION,
        classic FontName::default(), FontName::default(); floating FontName::default(), FontName::default();
    /// The icons: Quill's usual ones, drawn in lines, or filled ones. Each means the same in both and is as large.
    icon_set: IconSet = "icon.set", Kind::Choice(IconSet::NAMES), since MOTION,
        classic IconSet::Outlined, IconSet::Outlined; floating IconSet::Outlined, IconSet::Outlined;
    /// What a press on a button, a chat or a row of a menu shows: a fill, or a wave that starts at the pointer.
    press_effect: PressEffect = "press.effect", Kind::Choice(PressEffect::NAMES), since MOTION,
        classic PressEffect::Fill, PressEffect::Fill; floating PressEffect::Fill, PressEffect::Fill;
    /// How long short movements take, against the usual: 0.5 is half as long, 2 twice. Menus, bars, buttons that come and go, new messages.
    motion_length: f32 = "motion.length", Kind::Ratio(limits(0.5, 2.)), since MOTION,
        classic 1., 1.; floating 1., 1.;

    /// Corners of buttons; auto is the theme's, round is half the height. Buttons in the bars around a chat have their own.
    button_corner: Corner = "button.corner", corner(0., 24.), since CONTROLS,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;
    /// Height of a button with a text, in dialogs and Settings. Small ones keep theirs.
    button_height: f32 = "button.height", length(24., 48.), since CONTROLS,
        classic 32., 32.; floating 32., 32.;
    /// Space left and right of that text. At the foot of a narrow dialog it is less.
    button_side_padding: f32 = "button.side_padding", length(4., 20.), since CONTROLS,
        classic 10., 10.; floating 10., 10.;
    /// Size of that text.
    button_text_size: f32 = "button.text.size", length(10., 16.), since CONTROLS,
        classic 14., 14.; floating 14., 14.;
    /// Weight of the text of buttons; 400 is regular, 600 semibold.
    button_text_weight: f32 = "button.text.weight", Kind::Weight, since CONTROLS,
        classic 400., 400.; floating 400., 400.;

    /// Corners of fields with one line; auto is the theme's, round is half the height. Search fields have their own, `search.corner`; no value is the message field's own, though in Floating the card it stands in follows `card.corner`.
    field_corner: Corner = "field.corner", corner(0., 24.), since CONTROLS,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;
    /// Height of these fields.
    field_height: f32 = "field.height", length(24., 48.), since CONTROLS,
        classic 32., 32.; floating 32., 32.;
    /// Space left and right of the text in them.
    field_side_padding: f32 = "field.side_padding", length(4., 24.), since CONTROLS,
        classic 10., 10.; floating 10., 10.;

    /// Width of a switch.
    switch_width: f32 = "switch.width", length(28., 52.), since CONTROLS,
        classic 36., 36.; floating 36., 36.;
    /// Height of a switch.
    switch_height: f32 = "switch.height", length(16., 28.), since CONTROLS,
        classic 20., 20.; floating 20., 20.;
    /// The square of a check mark.
    check_size: f32 = "check.size", length(14., 24.), since CONTROLS,
        classic 16., 16.; floating 16., 16.;
    /// Corners of that square; auto is the theme's, at most 4.
    check_corner: Option<f32> = "check.corner", line_height(0., 8.), since CONTROLS,
        classic None, None; floating None, None;
    /// The circle of a radio button.
    radio_size: f32 = "radio.size", length(14., 24.), since CONTROLS,
        classic 16., 16.; floating 16., 16.;
    /// Height of a slider's line.
    slider_track_height: f32 = "slider.track.height", length(2., 12.), since CONTROLS,
        classic 6., 6.; floating 6., 6.;
    /// The knob of a slider.
    slider_thumb_size: f32 = "slider.thumb.size", length(12., 28.), since CONTROLS,
        classic 16., 16.; floating 16., 16.;

    /// Corners of dialogs; auto is the theme's in Classic and the cards' in Floating.
    dialog_corner: Option<f32> = "dialog.corner", line_height(0., 36.), since CONTROLS,
        classic None, None; floating None, None;
    /// Space between a dialog's edge and what is in it.
    dialog_padding: f32 = "dialog.padding", length(8., 24.), since CONTROLS,
        classic 16., 16.; floating 16., 16.;
    /// Size of a dialog's title.
    dialog_title_size: f32 = "dialog.title.text.size", length(12., 22.), since CONTROLS,
        classic 16., 16.; floating 16., 16.;
    /// Weight of a dialog's title.
    dialog_title_weight: f32 = "dialog.title.text.weight", Kind::Weight, since CONTROLS,
        classic 600., 600.; floating 600., 600.;
    /// The buttons at the foot of a dialog: with a fill, or words alone. With high contrast they keep the fill.
    dialog_buttons: DialogButtons = "dialog.buttons", Kind::Choice(DialogButtons::NAMES), since CONTROLS,
        classic DialogButtons::Filled, DialogButtons::Filled; floating DialogButtons::Filled, DialogButtons::Filled;

    /// Corners of the note that names what is under the pointer; auto is the theme's.
    tooltip_corner: Option<f32> = "tooltip.corner", line_height(0., 16.), since CONTROLS,
        classic None, None; floating None, None;
    /// Space left and right in that note.
    tooltip_side_padding: f32 = "tooltip.side_padding", length(2., 20.), since CONTROLS,
        classic 8., 8.; floating 8., 8.;
    /// Space above and below its text.
    tooltip_vertical_padding: f32 = "tooltip.vertical_padding", length(0., 12.), since CONTROLS,
        classic 2., 2.; floating 2., 2.;
    /// Size of its text.
    tooltip_text_size: f32 = "tooltip.text.size", length(10., 18.), since CONTROLS,
        classic 14., 14.; floating 14., 14.;

    /// Width of the bar that shows how far a list is scrolled. Under the pointer it is 2 wider.
    scrollbar_width: f32 = "scrollbar.width", length(2., 14.), since CONTROLS,
        classic 6., 6.; floating 6., 6.;
    /// Space between that bar and the edge.
    scrollbar_inset: f32 = "scrollbar.inset", length(0., 8.), since CONTROLS,
        classic 4., 4.; floating 4., 4.;
    /// Ends of that bar; auto is the theme's.
    scrollbar_corner: Corner = "scrollbar.corner", corner(0., 8.), since CONTROLS,
        classic Corner::Auto, Corner::Auto; floating Corner::Auto, Corner::Auto;

    /// Corners of the menus a button opens, such as the one beside the message field; auto is the theme's in Classic and 16 in Floating. The menus of chats and messages are `menu`.
    dropdown_corner: Option<f32> = "dropdown.corner", line_height(0., 24.), since CONTROLS,
        classic None, None; floating None, None;
    /// Space between the edge of such a menu and its rows.
    dropdown_padding: f32 = "dropdown.padding", length(0., 16.), since CONTROLS,
        classic 4., 4.; floating 4., 4.;
    /// Height of its rows.
    dropdown_row_height: f32 = "dropdown.row.height", length(24., 56.), since CONTROLS,
        classic 26., 26.; floating 26., 26.;
    /// Corners of a row under the pointer; auto fits the menu's.
    dropdown_row_corner: Option<f32> = "dropdown.row.corner", line_height(0., 24.), since CONTROLS,
        classic None, None; floating None, None;
    /// Size of the text in its rows.
    dropdown_row_text_size: f32 = "dropdown.row.text.size", length(10., 18.), since CONTROLS,
        classic 14., 14.; floating 14., 14.;

    /// Height of the search field over the chat list.
    search_height: f32 = "search.height", length(24., 56.), since FIRST,
        classic 40., 24.; floating 44., 24.;
    /// Corners of the search fields over the chat list, in a chat, in Settings, and over forwards, emoji and stickers; auto is the theme's, round makes the ends half circles. The field in Contacts keeps the theme's.
    search_corner: Corner = "search.corner", corner(0., 36.), since FIRST,
        classic Corner::Auto, Corner::Auto; floating Corner::Round, Corner::Round;
    /// The look of the same search fields: a line around it, or a neutral fill without a line until it has the focus. High contrast keeps the line.
    search_fill: FieldFill = "search.fill", Kind::Choice(FieldFill::NAMES), since FIRST,
        classic FieldFill::Outlined, FieldFill::Outlined; floating FieldFill::Outlined, FieldFill::Outlined;
    /// The picture of a search result.
    search_result_photo: f32 = "search_result.photo", length(24., 64.), since FIRST,
        classic 40., 32.; floating 40., 32.;
    /// Space above and below in a search result.
    search_result_vertical_padding: f32 = "search_result.vertical_padding", length(0., 16.), since FIRST,
        classic 6., 2.; floating 6., 2.;
    /// Space between search results.
    search_result_gap: f32 = "search_result.gap", length(0., 16.), since FIRST,
        classic 4., 0.; floating 4., 0.;
    /// The picture of a frequent contact in the empty search.
    frequent_contact_photo: f32 = "frequent_contact.photo", length(24., 64.), since FIRST,
        classic 46., 32.; floating 46., 32.;

    /// Space around the cards.
    card_margin: f32 = "card.margin", length(4., 32.), since FIRST,
        classic 0., 0.; floating 16., 16.; only LayoutStyle::Floating;
    /// Space between bars that float one over another.
    card_gap: f32 = "card.gap", length(0., 24.), since FIRST,
        classic 0., 0.; floating 8., 8.; only LayoutStyle::Floating;
    /// Roundness of cards and bars, in multiples of the theme's own corner.
    card_corner: f32 = "card.corner", Kind::Ratio(limits(0., 6.)), since FIRST,
        classic 0., 0.; floating 4., 4.; only LayoutStyle::Floating;
}

/// The line under the pinned bar.
const PINNED_LINE: f32 = 1.;
/// Each side of a frequent contact's photo (tdesktop `topPeers.photoLeft`).
const FREQUENT_CONTACT_SIDE: f32 = 10.;
/// Above a frequent contact's photo and the name under it (tdesktop
/// `topPeers.height`, 78, less its photo, 46).
const FREQUENT_CONTACT_NAME: f32 = 32.;

/// One line of text at the font's own line height, whole pixels as laid out.
pub(super) fn natural_line(size: f32) -> f32 {
    (size * NATURAL_LINE).round()
}

impl ControlSize {
    /// Edge of a kit icon button of this size (`size_8`, `size_6`).
    pub fn icon_button(self) -> f32 {
        match self {
            Self::Medium => 32.,
            Self::Small => 24.,
        }
    }

    /// A labelled tab's horizontal padding plus its share of the segmented
    /// bar (`TabVariant::Segmented`).
    pub fn tab_padding(self) -> f32 {
        match self {
            Self::Medium => 34.,
            Self::Small => 30.,
        }
    }
}

impl Shape {
    /// The base's own values for the same situation.
    pub(super) fn base(&self) -> &'static Self {
        super::built_in(self.at.look, self.at.density)
    }

    /// The least height of the pinned bar: what it holds and its line.
    pub(super) fn pinned_bar_content(&self) -> f32 {
        let text = self.pinned_bar_line_height.map_or_else(
            || {
                natural_line(self.pinned_bar_label_size)
                    + natural_line(self.pinned_bar_preview_size)
            },
            |line| 2. * line,
        );
        text.max(self.pinned_bar_stripe)
            .max(self.pinned_bar_button_press)
            + PINNED_LINE
    }

    /// Above and below `content` in a bar `height` high. The base's own
    /// height splits evenly; one a file gives in whole device pixels stays
    /// that high, with an odd pixel under the content.
    pub(super) fn around(&self, height: f32, base: f32, content: f32) -> (f32, f32) {
        let Some(scale) = self.scale.filter(|_| height != base) else {
            let room = (height - content).max(0.);
            return (room / 2., room / 2.);
        };
        let room = (device_pixels(height, scale) - device_pixels(content, scale)).max(0.);
        let above = (room / 2.).floor();
        (above / scale, (room - above) / scale)
    }

    /// Above and below the pinned bar's text.
    pub fn pinned_bar_padding(&self) -> (f32, f32) {
        let base = self.base().pinned_bar_height;
        self.around(self.pinned_bar_height, base, self.pinned_bar_content())
    }

    /// The pinned bar's height for the frame before it was ever laid out.
    /// The built-in Standard bar always guessed 7 short.
    pub fn pinned_bar_first_guess(&self) -> f32 {
        let base = self.base();
        match base.pinned_bar_line_height {
            None if self.pinned_bar_height == base.pinned_bar_height => self.pinned_bar_height - 7.,
            _ => self.pinned_bar_height,
        }
    }

    /// Above and below what the message field's bar holds.
    pub fn composer_padding(&self) -> (f32, f32) {
        let base = self.base().composer_height;
        self.around(self.composer_height, base, self.composer_content())
    }

    /// A frequent contact's tile width: the photo with its side margins.
    pub fn frequent_contact_width(&self) -> f32 {
        self.frequent_contact_photo + 2. * FREQUENT_CONTACT_SIDE
    }

    /// One row of frequent contacts.
    pub fn frequent_contact_height(&self) -> f32 {
        self.frequent_contact_photo + FREQUENT_CONTACT_NAME
    }
}
