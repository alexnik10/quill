//! Whether reaction chips show photos or counts (Telegram Desktop
//! `InlineListDataFromMessage`).
#![deny(clippy::indexing_slicing)]

use crate::telegram::envelope::{MessageReaction, MessageSender};

/// `kMaxRecentUserpics`.
const MAX_PHOTOS: i64 = 3;

/// Whose photos each of `chips` shows instead of its count, in the same
/// order; `None` where it shows the count.
///
/// A private chat (`private` is its other user and you) always knows who
/// reacted. Elsewhere photos show only when the whole message has at most
/// three reactions and every one of their senders is known, never with
/// Stars (`has_stars`) or in a channel.
pub fn chip_photos(
    chips: &[&MessageReaction],
    private: Option<(i64, i64)>,
    in_channel: bool,
    has_stars: bool,
) -> Vec<Option<Vec<MessageSender>>> {
    if let Some((peer, me)) = private {
        return chips
            .iter()
            .map(|chip| {
                let mut senders = Vec::new();
                if !chip.is_chosen || chip.total_count > 1 {
                    senders.push(MessageSender::User { user_id: peer });
                }
                if chip.is_chosen {
                    senders.push(MessageSender::User { user_id: me });
                }
                Some(senders)
            })
            .collect();
    }
    let total: i64 = chips.iter().map(|c| i64::from(c.total_count)).sum();
    let all_known = !in_channel
        && !has_stars
        && total <= MAX_PHOTOS
        && chips
            .iter()
            .all(|c| usize::try_from(c.total_count).ok() == Some(c.recent_senders.len()));
    chips
        .iter()
        .map(|chip| all_known.then(|| chip.recent_senders.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::envelope::ReactionType;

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

    #[test]
    fn a_private_chat_names_who_could_have() {
        let mine = chip("👍", 1, true);
        let both = chip("❤", 2, true);
        let theirs = chip("🔥", 1, false);
        let photos = chip_photos(&[&mine, &both, &theirs], Some((7, 1)), false, false);
        let user = |id| MessageSender::User { user_id: id };
        assert_eq!(
            photos,
            [
                Some(vec![user(1)]),
                Some(vec![user(7), user(1)]),
                Some(vec![user(7)])
            ]
        );
        let stars = chip_photos(&[&theirs], None, false, true);
        assert_eq!(stars, [None]);
    }
}
