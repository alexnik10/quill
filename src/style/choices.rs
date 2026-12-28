//! The values that are a choice from a list, with their words in a file.

use super::value::choices;

choices! {
    /// The kit component size (`gpui_kit::Size`) of buttons, tabs and fields.
    /// Core has no kit types; the UI maps it.
    pub enum ControlSize {
        Medium = "medium",
        Small = "small",
    }
}

choices! {
    /// The fill of the open chat's row.
    pub enum OpenFill {
        /// The accent over the list, thin enough for the list's own text.
        Tint = "tint",
        /// The accent itself, with the text the theme has for it.
        Solid = "solid",
    }
}

choices! {
    /// Where the lines of text stand in a list row.
    pub enum RowLines {
        /// Together in the middle of the row.
        Centred = "centred",
        /// Each at its own distance from the top of the row.
        Fixed = "fixed",
    }
}

choices! {
    /// Where a bubble has its small corners, on the side it hangs on.
    pub enum SmallCorners {
        /// Below always, above where it joins the bubble above.
        AlwaysBelow = "always_below",
        /// Only where it joins another bubble.
        WhereJoined = "where_joined",
    }
}

choices! {
    /// The tail of a bubble.
    pub enum BubbleTail {
        None = "none",
        /// On the last bubble of a sender's run.
        LastInRun = "last_in_run",
    }
}

choices! {
    /// The fill of a search field.
    pub enum FieldFill {
        /// The theme's field, with a line around it.
        Outlined = "outlined",
        /// A neutral fill; the line comes with the focus.
        Filled = "filled",
    }
}

choices! {
    /// The mark of the open folder in the column beside the chat list.
    pub enum RailMark {
        /// A bar at the column's edge.
        Bar = "bar",
        /// A tint behind the whole entry.
        Tile = "tile",
    }
}

choices! {
    /// The mark of the open folder in the strip over the chat list.
    pub enum TabMarkShape {
        /// A line under it.
        Line = "line",
        /// The accent behind it.
        Pill = "pill",
    }
}

choices! {
    /// What the line under the open folder is as wide as.
    pub enum MarkWidth {
        /// The folder's name with its picture and counter.
        Tab = "tab",
        /// The folder's name.
        Label = "label",
    }
}

choices! {
    /// Where the emoji button stands in the message field's bar.
    pub enum EmojiPlace {
        /// Before the field, beside the attach button.
        First = "first",
        /// After the field, before Send.
        Last = "last",
    }
}

choices! {
    /// Whether a button that has other ways to it is drawn.
    pub enum Shown {
        Shown = "shown",
        Hidden = "hidden",
    }
}

choices! {
    /// The look of Send.
    pub enum SendShape {
        /// A picture on a filled circle.
        Circle = "circle",
        /// The picture alone, in the accent.
        Picture = "picture",
    }
}

choices! {
    /// What the bar in the message field's place is.
    pub enum BottomAction {
        /// A bar with a button in it.
        Button = "button",
        /// One button from edge to edge.
        Bar = "bar",
    }
}

choices! {
    /// The color of a word that says what a picture or file is.
    pub enum LabelColor {
        /// As the text around it.
        Muted = "muted",
        Accent = "accent",
    }
}

choices! {
    /// What an album's line in the chat list shows.
    pub enum AlbumLine {
        /// The picture of its last message.
        One = "one",
        /// Up to three pictures and the album's caption.
        Three = "three",
    }
}

choices! {
    /// The color of the time and of the checks in a bubble.
    pub enum MetaColor {
        /// The bubble's text, softened in an incoming one.
        Quiet = "quiet",
        /// The bubble's text.
        Text = "text",
        /// The theme's accent.
        Accent = "accent",
        /// The theme's green.
        Green = "green",
    }
}

choices! {
    /// Where the time of a picture without a bubble stands.
    #[derive(Default)]
    pub enum TimePlace {
        #[default]
        OnPicture = "on_picture",
        Beside = "beside",
    }
}

choices! {
    /// Where the reactions to a picture stand.
    #[derive(Default)]
    pub enum ReactionPlace {
        #[default]
        Under = "under",
        OnPicture = "on_picture",
    }
}

choices! {
    /// How far an album goes in a bubble that has more than the album.
    pub enum AlbumEdge {
        /// Inside the bubble's paddings.
        Padded = "padded",
        /// To the bubble's edges.
        ToEdge = "to_edge",
    }
}

choices! {
    /// What is behind code in a message.
    pub enum CodeFill {
        Filled = "filled",
        None = "none",
    }
}

choices! {
    /// The color behind a link's preview.
    pub enum PreviewFill {
        /// One color for all bubbles.
        Own = "own",
        /// A tint of the bubble it is in.
        Bubble = "bubble",
    }
}

choices! {
    /// The color of the message in the pinned bar.
    pub enum PinnedText {
        Text = "text",
        Muted = "muted",
    }
}

choices! {
    /// The buttons at the foot of a dialog.
    pub enum DialogButtons {
        Filled = "filled",
        /// Words alone.
        Text = "text",
    }
}

choices! {
    /// What a press shows.
    pub enum PressEffect {
        /// Another fill while it is held.
        Fill = "fill",
        /// A wave from the pointer.
        Ripple = "ripple",
    }
}

choices! {
    /// The set the icons are from.
    pub enum IconSet {
        /// Lucide.
        Outlined = "outlined",
        /// Material Symbols (`crate::filled_icons`).
        Filled = "filled",
    }
}

choices! {
    /// What is under a message bubble.
    pub enum BubbleShade {
        None = "none",
        /// A soft line below it.
        Soft = "soft",
    }
}

choices! {
    /// How a menu opens.
    pub enum MenuOpening {
        /// Fading in as it rises a little.
        Rise = "rise",
        /// Growing out of the corner it opens at.
        Pop = "pop",
        AtOnce = "at_once",
    }
}
