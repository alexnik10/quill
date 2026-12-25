//! The decoded-picture memory all inline players share, and what counts
//! against it: only pictures Quill decodes itself. The system's player
//! (macOS) decodes into buffers of its own, so its clips cost nothing and are
//! never refused; a clip it can't decode goes to Quill's decoder and counts
//! from then on.
#![deny(clippy::indexing_slicing)]

use super::*;

/// Decoded picture memory (queued pictures plus the one shown) all inline
/// players together may hold. Past it a further tile keeps its still until
/// a running clip stops; with tiles sized to the screen it takes a dozen
/// or more large clips on screen at once to get there.
pub(in crate::ui) const INLINE_DECODE_BUDGET: usize = 64 * 1024 * 1024;

/// Whether a player holding `more` bytes fits next to players holding `held`
/// ([`INLINE_DECODE_BUDGET`]). The first one always does, and so does one
/// that holds nothing of ours.
pub(super) fn admits(held: usize, more: usize) -> bool {
    more == 0 || held == 0 || held.saturating_add(more) <= INLINE_DECODE_BUDGET
}

/// Who decodes a slot's clip, as far as is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decoding {
    /// The system's player, into buffers of its own.
    System,
    /// Quill's decoder, into pictures that count against the budget.
    Quill,
}

impl Decoding {
    /// What a clip not tried yet opens on.
    pub(super) fn of_new_clips() -> Self {
        if super::super::video_player::decodes_in_process() {
            Self::Quill
        } else {
            Self::System
        }
    }

    /// What a player decoding this way counts, of the `decoded` bytes its
    /// tile takes.
    pub(super) fn bytes(self, decoded: usize) -> usize {
        match self {
            Self::System => 0,
            Self::Quill => decoded,
        }
    }
}

impl InlineVideos {
    /// Count the clips Quill's decoder has taken over since the last count,
    /// in the history and the panels. One that doesn't fit beside what is
    /// already counted sleeps (its last picture, or its still, shows) until
    /// there is room; one heard now is never cut short.
    pub(super) fn count_taken_over(&self) {
        let uncounted: Vec<(Key, VideoPlayer)> = self
            .with(|state| {
                state
                    .players
                    .iter()
                    .filter(|(_, slot)| {
                        slot.source.decoding == Decoding::System && slot.presence.is_awake()
                    })
                    .map(|(key, slot)| (*key, slot.player.clone()))
                    .collect()
            })
            .unwrap_or_default();
        // Asked outside the borrow (it reaches the backend).
        let mut taken: Vec<Key> = uncounted
            .into_iter()
            .filter(|(_, player)| player.fell_back())
            .map(|(key, _)| key)
            .collect();
        if taken.is_empty() {
            return;
        }
        // The same clips stay whatever order the map gave them in.
        taken.sort_unstable();
        let sleepers = self
            .with(|state| {
                let mut held: usize = state.players.values().map(|slot| slot.bytes).sum();
                let mut sleepers = Vec::new();
                for key in taken {
                    let Some(slot) = state.players.get_mut(&key) else {
                        continue;
                    };
                    slot.source.decoding = Decoding::Quill;
                    let more = slot.source.decoded_bytes;
                    if admits(held, more) || slot.audio.has_sound() {
                        slot.bytes = more;
                        held = held.saturating_add(more);
                    } else {
                        slot.presence = Presence::Asleep;
                        sleepers.push(slot.player.clone());
                    }
                }
                sleepers
            })
            .unwrap_or_default();
        for player in sleepers {
            player.hibernate_on_last_picture();
        }
    }

    /// A panel has no sweep to wake a clip that sleeps for want of room: its
    /// render asks.
    pub(super) fn wake_panel_clip(&self, key: Key, cx: &mut App) {
        if List::of(key) == List::History {
            return;
        }
        let source = self
            .with(|state| {
                state
                    .players
                    .get(&key)
                    .filter(|slot| slot.presence == Presence::Asleep)
                    .map(|slot| slot.source.clone())
            })
            .flatten();
        if let Some(source) = source {
            self.revive(key, source, cx);
        }
    }

    /// The decoded memory counted now, for tests.
    #[cfg(test)]
    #[cfg(target_os = "macos")]
    #[cfg(feature = "demo-capture")]
    pub(in crate::ui) fn held(&self) -> usize {
        self.with(|state| state.players.values().map(|slot| slot.bytes).sum())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::{INLINE_DECODE_BUDGET, admits};
    use crate::ui::inline_video::InlineTile;

    #[test]
    fn players_share_a_decoded_memory_budget() {
        use crate::ui::message_media::MediaFrameKind::Gif;
        // The first clip always plays, however large.
        assert!(admits(0, INLINE_DECODE_BUDGET * 2));
        // Players at 1x 720p-GIF size: dozens fit.
        let each = InlineTile::media(Gif, 1280, 720, 0).decode_bytes(360, 3);
        let fit = (1..).take_while(|n| admits(each * n, each)).count();
        assert!(fit >= 24, "{fit}");
        // At 2x they cost four times as much, still more than a few.
        let each = InlineTile::media(Gif, 1280, 720, 0).decode_bytes(720, 3);
        let fit = (1..).take_while(|n| admits(each * n, each)).count();
        assert!((6..24).contains(&fit), "{fit}");
        // AVPlayer players hold nothing of ours, so nothing refuses them.
        assert!(admits(INLINE_DECODE_BUDGET * 2, 0));
        assert!(!admits(INLINE_DECODE_BUDGET, 1));
    }

    #[test]
    fn the_budget_counts_the_queue_the_inline_decoder_keeps() {
        // `OpenOptions::inline` keeps three pictures ahead of the one shown,
        // and a BGRA pool three idle buffers, which NV12 surfaces let go.
        let queued = quill::video_decode::OpenOptions::inline(320).video_frames;
        assert_eq!(queued, 3);
        let gif = InlineTile::media(crate::ui::message_media::MediaFrameKind::Gif, 1280, 720, 0);
        let idle = if cfg!(target_os = "macos") { 3 } else { 0 };
        assert_eq!(
            gif.decode_bytes(320, queued),
            320 * 180 * 4 * (queued + 1 + idle)
        );
    }
}
