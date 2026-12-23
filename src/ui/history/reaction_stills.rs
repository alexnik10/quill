//! The first frame of each reaction, kept for the session (Telegram Desktop
//! `Reactions::_images`): a chip at rest is this picture, so it costs no
//! clip, no tick and no layer draw, and it is there in the first frame when
//! its chat opens again.
#![deny(clippy::indexing_slicing)]

use crate::ui::lru::Lru;
use gpui_kit::RenderImage;
use quill::ids::{AccountKey, FileId};
use std::sync::Arc;

/// Frames kept at most. The largest a chip draws is 32px, 64 KB at 2x.
const CAP: usize = 256;

/// A sticker file of one account at one pixel size.
pub(in crate::ui) type StillKey = (AccountKey, FileId, u32);

pub(crate) struct ReactionStills(Lru<StillKey, Arc<RenderImage>>);

impl Default for ReactionStills {
    fn default() -> Self {
        Self(Lru::new(CAP))
    }
}

impl ReactionStills {
    pub(in crate::ui) fn get(&mut self, key: &StillKey) -> Option<Arc<RenderImage>> {
        self.0.get(key)
    }

    pub(in crate::ui) fn keep(&mut self, key: StillKey, frame: Arc<RenderImage>) {
        if let Some(evicted) = self.0.insert(key, frame) {
            crate::ui::image_budget::retire_all(vec![evicted]);
        }
    }
}
