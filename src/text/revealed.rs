//! What the reader has opened in message text: spoilers shown and
//! collapsed quotes expanded. Two sets with their own keys, so a spoiler
//! and a quote that start at the same run never share an entry.
#![deny(clippy::indexing_slicing)]

use std::collections::{HashSet, VecDeque};

/// `(chat id, message id, run index, is-caption block)`. Message ids are
/// only unique within a chat, so the chat id is part of the key.
pub type RunKey = (i64, u64, u64, bool);

/// Maximum revealed spoiler (or expanded quote) entries kept per window.
pub const REVEALED_MAX: usize = 2048;

/// The low bits of a run index count runs within one text of a rich message.
#[cfg(target_pointer_width = "32")]
pub const RICH_PART_RUN_BITS: u32 = 12;
#[cfg(not(target_pointer_width = "32"))]
pub const RICH_PART_RUN_BITS: u32 = 20;

/// The first run index of part `part` inside block `block` of a `RichMessage`
/// (or a fact-check block at `(0, 0)` with `is_caption = true`).
///
/// Offset by `(block + 1)` so rich-message run keys never collide with plain
/// message text starting at run `0`.
pub fn rich_part_first_run(block: usize, part: usize) -> usize {
    #[cfg(target_pointer_width = "32")]
    {
        ((block + 1) << 22) | (part << RICH_PART_RUN_BITS)
    }
    #[cfg(not(target_pointer_width = "32"))]
    {
        ((block + 1) << 40) | (part << RICH_PART_RUN_BITS)
    }
}

/// Shared `(first_run, is_caption)` run-key scope for a message's fact-check
/// text, used by both `fact_check_text` and `message_a11y` so spoiler and
/// collapsed-quote reveal keys never drift apart.
pub fn fact_check_run_scope() -> (usize, bool) {
    (rich_part_first_run(0, 0), true)
}

#[derive(Debug)]
struct BoundedKeySet {
    set: HashSet<RunKey>,
    order: VecDeque<RunKey>,
    cap: usize,
}

impl Default for BoundedKeySet {
    fn default() -> Self {
        Self::with_cap(REVEALED_MAX)
    }
}

impl BoundedKeySet {
    fn with_cap(cap: usize) -> Self {
        Self {
            set: HashSet::new(),
            order: VecDeque::new(),
            cap,
        }
    }

    fn contains(&self, key: &RunKey) -> bool {
        self.set.contains(key)
    }

    fn insert(&mut self, key: RunKey) {
        if self.cap == 0 || !self.set.insert(key) {
            return;
        }
        self.order.push_back(key);
        while self.order.len() > self.cap {
            if let Some(evicted) = self.order.pop_front() {
                self.set.remove(&evicted);
            }
        }
    }

    fn remove(&mut self, key: &RunKey) -> bool {
        if !self.set.remove(key) {
            return false;
        }
        if let Some(pos) = self.order.iter().position(|existing| existing == key) {
            self.order.remove(pos);
        }
        true
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.set.len()
    }
}

#[derive(Debug, Default)]
pub struct Revealed {
    spoilers: BoundedKeySet,
    quotes: BoundedKeySet,
}

impl Revealed {
    pub fn spoiler_shown(&self, key: &RunKey) -> bool {
        self.spoilers.contains(key)
    }

    pub fn reveal_spoiler(&mut self, key: RunKey) {
        self.spoilers.insert(key);
    }

    /// The quote starting at run `key.2` is expanded.
    pub fn quote_expanded(&self, key: &RunKey) -> bool {
        self.quotes.contains(key)
    }

    pub fn toggle_quote(&mut self, key: RunKey) {
        if !self.quotes.remove(&key) {
            self.quotes.insert(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spoiler_and_a_quote_at_the_same_run_are_separate() {
        let mut revealed = Revealed::default();
        let key = (1, 2, 0, false);
        revealed.reveal_spoiler(key);
        assert!(revealed.spoiler_shown(&key) && !revealed.quote_expanded(&key));
        revealed.toggle_quote(key);
        assert!(revealed.quote_expanded(&key));
        revealed.toggle_quote(key);
        assert!(!revealed.quote_expanded(&key) && revealed.spoiler_shown(&key));
    }

    #[test]
    fn rich_part_first_run_separates_blocks_and_parts() {
        assert_ne!(rich_part_first_run(0, 0), 0);
        assert_ne!(rich_part_first_run(0, 0), rich_part_first_run(1, 0));
        assert_ne!(rich_part_first_run(0, 0), rich_part_first_run(0, 1));
        assert_ne!(rich_part_first_run(1, 0), rich_part_first_run(0, 1));
    }

    #[test]
    fn revealed_spoilers_stay_bounded_with_fifo_eviction() {
        let mut revealed = Revealed::default();
        let total = REVEALED_MAX as u64 + 128;
        for msg in 1..=total {
            revealed.reveal_spoiler((7, msg, 0, false));
        }
        assert_eq!(revealed.spoilers.len(), REVEALED_MAX);
        assert!(!revealed.spoiler_shown(&(7, 1, 0, false)));
        assert!(!revealed.spoiler_shown(&(7, 128, 0, false)));
        assert!(revealed.spoiler_shown(&(7, 129, 0, false)));
        assert!(revealed.spoiler_shown(&(7, total, 0, false)));
        // Re-revealing an existing key does not evict the oldest kept entry.
        revealed.reveal_spoiler((7, total, 0, false));
        assert!(revealed.spoiler_shown(&(7, 129, 0, false)));
    }

    #[test]
    fn toggling_a_quote_off_and_on_keeps_fifo_order_consistent() {
        let mut revealed = Revealed {
            spoilers: BoundedKeySet::with_cap(3),
            quotes: BoundedKeySet::with_cap(3),
        };
        let k1 = (1, 1, 0, false);
        let k2 = (1, 2, 0, false);
        let k3 = (1, 3, 0, false);
        let k4 = (1, 4, 0, false);
        revealed.toggle_quote(k1);
        revealed.toggle_quote(k2);
        revealed.toggle_quote(k3);
        // Collapse k1 and re-expand it so it moves to the newest slot.
        revealed.toggle_quote(k1);
        assert!(!revealed.quote_expanded(&k1));
        revealed.toggle_quote(k1);
        assert!(revealed.quote_expanded(&k1));
        // Inserting k4 now evicts k2 (oldest), not k1.
        revealed.toggle_quote(k4);
        assert_eq!(revealed.quotes.len(), 3);
        assert!(!revealed.quote_expanded(&k2));
        assert!(revealed.quote_expanded(&k1));
        assert!(revealed.quote_expanded(&k3));
        assert!(revealed.quote_expanded(&k4));
    }
}
