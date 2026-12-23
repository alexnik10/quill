//! The order of a message's reaction chips (Telegram Desktop
//! `InlineList::layoutButtons`).
#![deny(clippy::indexing_slicing)]

use crate::telegram::envelope::{MessageReaction, ReactionType};
use std::cmp::Reverse;

/// Most reacted first, not counting your own so that a click moves no chip;
/// equal ones in the order of the account's reactions, `known`, and those not
/// in it by their id or emoji, which no click changes.
pub fn sort_chips(chips: &mut [&MessageReaction], known: &[String]) {
    chips.sort_by(|a, b| key(a, known).cmp(&key(b, known)));
}

fn key<'a>(chip: &'a MessageReaction, known: &[String]) -> (Reverse<i64>, usize, i64, &'a str) {
    let others = i64::from(chip.total_count) - i64::from(chip.is_chosen);
    let (place, id, text) = match &chip.reaction_type {
        ReactionType::Emoji { emoji } => (known.iter().position(|k| k == emoji), 0, emoji.as_str()),
        ReactionType::CustomEmoji { custom_emoji_id } => (None, *custom_emoji_id, ""),
        ReactionType::Paid | ReactionType::Unknown => (None, 0, ""),
    };
    (Reverse(others), place.unwrap_or(known.len()), id, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(emoji: &str, count: i32, chosen: bool) -> MessageReaction {
        MessageReaction {
            reaction_type: ReactionType::Emoji {
                emoji: emoji.into(),
            },
            total_count: count,
            is_chosen: chosen,
            recent_senders: Vec::new(),
        }
    }

    fn order(chips: &[MessageReaction]) -> Vec<String> {
        let mut chips: Vec<&MessageReaction> = chips.iter().collect();
        sort_chips(&mut chips, &["👍".into(), "❤".into(), "🔥".into()]);
        chips
            .iter()
            .filter_map(|c| c.reaction_type.emoji_text().map(str::to_string))
            .collect()
    }

    fn custom(id: i64, count: i32, chosen: bool) -> MessageReaction {
        MessageReaction {
            reaction_type: ReactionType::CustomEmoji {
                custom_emoji_id: id,
            },
            ..chip("", count, chosen)
        }
    }

    fn sorted(chips: &[MessageReaction], known: &[String]) -> Vec<ReactionType> {
        let mut chips: Vec<&MessageReaction> = chips.iter().collect();
        sort_chips(&mut chips, known);
        chips.iter().map(|c| c.reaction_type.clone()).collect()
    }

    /// The second list is TDLib's order after you click the second chip.
    #[test]
    fn a_click_moves_no_chip_outside_the_reaction_list() {
        let before = [custom(10, 2, false), custom(20, 2, false)];
        let after = [custom(20, 3, true), custom(10, 2, false)];
        assert_eq!(sorted(&before, &[]), sorted(&after, &[]));
        let before = [chip("👍", 2, false), chip("❤", 2, false)];
        let after = [chip("❤", 3, true), chip("👍", 2, false)];
        assert_eq!(sorted(&before, &[]), sorted(&after, &[]));
    }

    #[test]
    fn your_own_reaction_moves_no_chip() {
        let before = [chip("👍", 2, false), chip("❤", 2, false)];
        let after = [chip("❤", 3, true), chip("👍", 2, false)];
        assert_eq!(order(&before), ["👍", "❤"]);
        assert_eq!(order(&after), ["👍", "❤"]);
        let more = [chip("👍", 1, false), chip("🔥", 4, false)];
        assert_eq!(order(&more), ["🔥", "👍"]);
    }
}
