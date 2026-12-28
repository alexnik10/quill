//! The counters at the trailing edge of a chat row: ♥ reactions, @ mentions,
//! then the unread counter (or the pin mark), in TGX's order.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::chat_list::pictures::{PictureMarks, mark_scale, two_spots_fit};

/// `id` keys the unread pill; `pinned` shows the pin mark when nothing is
/// counted. Chat rows and forum topic rows share it.
#[allow(clippy::too_many_arguments)]
pub(in crate::ui) fn row_badges(
    id: ElementId,
    pinned: bool,
    ink: BadgeInk,
    muted_fg: Hsla,
    muted: bool,
    unread_indicator: Option<(i32, bool)>,
    has_reactions: bool,
    has_mentions: bool,
    badge_scale: f32,
    m: &quill::style::Shape,
    cx: &App,
) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .when(has_reactions, |this| this.child(reaction_badge(muted, ink)))
        .when(has_mentions, |this| {
            this.child(mention_badge(ink, m.chat_row_mention_size))
        })
        .map(|this| match unread_indicator {
            Some((count, dot)) => {
                this.child(unread_pill(id, count, dot, muted, ink, badge_scale, m, cx))
            }
            None if pinned && !has_mentions && !has_reactions => {
                this.child(row_glyph(IconName::Pin, muted_fg))
            }
            None => this,
        })
}

/// A folder tag of the row; on a solid row inverted like the counter.
pub(super) fn row_tag(tag: FolderTag, ink: BadgeInk) -> Div {
    let chip = crate::ui::folder_extras::tag_chip(tag.text, tag.color_id);
    match ink {
        BadgeInk::Own => chip,
        BadgeInk::OnFill { fill, text } => chip.bg(text).text_color(fill),
    }
}

/// What a chat in the narrow list has to mark.
pub(super) struct PictureCounts {
    pub(super) id: ElementId,
    pub(super) unread: Option<(i32, bool)>,
    pub(super) muted: bool,
    pub(super) reactions: bool,
    pub(super) mentions: bool,
    pub(super) pin: Option<Hsla>,
    /// The width the bottom right corner's mark takes.
    pub(super) taken: f32,
    pub(super) scale: f32,
}

/// The marks of a picture `photo` wide, each on its own, smaller on a
/// smaller picture. Where a mention and a reaction do not both fit, the
/// mention is the one shown.
pub(super) fn picture_marks(
    of: PictureCounts,
    ink: BadgeInk,
    photo: f32,
    m: &quill::style::Shape,
    cx: &App,
) -> PictureMarks {
    let k = mark_scale(photo);
    let mut small = m.clone();
    small.chat_row_counter_height *= k;
    small.chat_row_counter_side_padding *= k;
    small.chat_row_counter_size = (small.chat_row_counter_size * k).max(9.);
    let size = m.chat_row_mention_size * k;
    let counter = of
        .unread
        .map(|(count, dot)| unread_pill(of.id, count, dot, of.muted, ink, of.scale, &small, cx));
    let mut low = Vec::new();
    if of.mentions {
        low.push(mention_badge(ink, size).into_any_element());
    }
    if of.reactions && (!of.mentions || two_spots_fit(photo, size + 2., of.taken)) {
        low.push(reaction_mark(of.muted, ink, size));
    }
    PictureMarks {
        counter,
        low,
        pin: of.pin,
    }
}
