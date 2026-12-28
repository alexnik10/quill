//! The small pictures before the line under a chat's name: the last
//! message's own, or the first of its album (`chat_row.album`).
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::image_budget::{SizedSource, sized_image};
use quill::telegram::envelope::MiniThumbnail;
use std::sync::Arc;

/// Between two pictures of an album.
const BETWEEN: f32 = 2.;

/// One picture, `side` wide and high.
pub(super) fn picture(
    chat: ChatId,
    index: usize,
    mini: &Arc<MiniThumbnail>,
    side: f32,
) -> AnyElement {
    img(sized_image(SizedSource::Mini(mini.clone()), px(side)))
        .id(match index {
            0 => ElementId::from(("preview-thumb", chat.0 as u64)),
            _ => ElementId::from(SharedString::from(format!(
                "preview-thumb-{}-{index}",
                chat.0
            ))),
        })
        .size(px(side))
        .aspect_square()
        .flex_none()
        .mr_1()
        .rounded_sm()
        .object_fit(ObjectFit::Cover)
        .into_any_element()
}

/// The pictures of an album in one row; `None` without any.
pub(super) fn pictures(
    chat: ChatId,
    minis: &[Arc<MiniThumbnail>],
    side: f32,
) -> Option<AnyElement> {
    if minis.is_empty() {
        return None;
    }
    let of = minis.iter().enumerate();
    Some(
        div()
            .id(("preview-album", chat.0 as u64))
            .test_support()
            .flex()
            .flex_none()
            .gap(px(BETWEEN))
            .mr_1()
            .children(of.map(|(index, mini)| {
                div()
                    .size(px(side))
                    .flex_none()
                    .child(picture(chat, index, mini, side))
            }))
            .into_any_element(),
    )
}
