//! What the "Clear history" confirmation offers for a chat. tdesktop
//! `boxes/delete_messages_box.cpp` (`DeleteMessagesBox` with
//! `_wipeHistoryJustClear`): one box whose text depends on the kind of chat
//! (`lng_sure_delete_history`, `lng_sure_delete_group_history`,
//! `lng_sure_delete_channel_history`, `lng_sure_delete_saved_messages`) and
//! whose "revoke" checkbox is offered only where the history can be removed
//! for the other side too (`PeerData::canRevokeFullHistory`: here TDLib's
//! `can_be_deleted_for_all_users`). A channel has no checkbox: clearing it
//! always removes it for everyone.
#![deny(clippy::indexing_slicing)]

use crate::state::ChatSummary;
use crate::telegram::envelope::ChatKind;

/// Which question the box asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearTarget {
    /// The user's own Saved Messages.
    SavedMessages,
    /// A private or secret chat.
    Contact,
    /// A basic group or supergroup.
    Group,
    /// A broadcast channel.
    Channel,
}

/// Who the history is removed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revoke {
    /// No choice: this value is sent (`false` clears for the user only).
    Fixed(bool),
    /// A checkbox, unchecked at first ("Also delete for {user}" /
    /// "Delete for everyone").
    Choose,
}

/// The confirmation for one chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClearHistoryPlan {
    pub target: ClearTarget,
    pub revoke: Revoke,
    /// A group that can only be cleared for the user says so
    /// (`lng_delete_clear_for_me`).
    pub for_me_note: bool,
}

/// The box for `chat`, or `None` when TDLib allows no clearing at all.
/// `is_saved` marks the user's own chat.
pub fn plan(chat: &ChatSummary, is_saved: bool) -> Option<ClearHistoryPlan> {
    plan_for(
        &chat.kind,
        is_saved,
        chat.can_be_deleted_only_for_self,
        chat.can_be_deleted_for_all_users,
        chat.is_channel(),
    )
}

fn plan_for(
    kind: &ChatKind,
    is_saved: bool,
    only_for_self: bool,
    for_all: bool,
    is_channel: bool,
) -> Option<ClearHistoryPlan> {
    if !only_for_self && !for_all {
        return None;
    }
    let target = if is_saved {
        ClearTarget::SavedMessages
    } else if is_channel {
        ClearTarget::Channel
    } else if matches!(kind, ChatKind::Private { .. } | ChatKind::Secret { .. }) {
        ClearTarget::Contact
    } else {
        ClearTarget::Group
    };
    let revoke = match target {
        // `_revokeJustClearForChannel`: no checkbox, removed for everyone.
        ClearTarget::Channel => Revoke::Fixed(for_all),
        ClearTarget::SavedMessages => Revoke::Fixed(false),
        _ if !for_all => Revoke::Fixed(false),
        // The server accepts only the everyone variant here; tdesktop would
        // offer a checkbox that could not be unchecked.
        _ if !only_for_self => Revoke::Fixed(true),
        _ => Revoke::Choose,
    };
    Some(ClearHistoryPlan {
        target,
        revoke,
        for_me_note: target == ClearTarget::Group && revoke == Revoke::Fixed(false),
    })
}

/// Capabilities for `deleteChatMessagesByDate` (`schema/td_api.tl:14157`):
/// supported ONLY for private chats and basic groups; `revoke` is private
/// chats only (Saved Messages never revokes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteByDatePlan {
    pub allow_revoke: bool,
}

/// Plan for "Clear History by Date…", or `None` when TDLib forbids it
/// (secret chats, supergroups/channels, or chats where history cannot be deleted).
pub fn delete_by_date_plan(chat: &ChatSummary, is_saved: bool) -> Option<DeleteByDatePlan> {
    delete_by_date_plan_for(
        &chat.kind,
        is_saved,
        chat.can_be_deleted_only_for_self,
        chat.can_be_deleted_for_all_users,
    )
}

fn delete_by_date_plan_for(
    kind: &ChatKind,
    is_saved: bool,
    only_for_self: bool,
    for_all: bool,
) -> Option<DeleteByDatePlan> {
    if !only_for_self && !for_all {
        return None;
    }
    match kind {
        ChatKind::Private { .. } => Some(DeleteByDatePlan {
            allow_revoke: !is_saved && for_all,
        }),
        ChatKind::BasicGroup { .. } => Some(DeleteByDatePlan {
            allow_revoke: false,
        }),
        ChatKind::Secret { .. } | ChatKind::Supergroup { .. } | ChatKind::Unknown => None,
    }
}

/// Inclusive Unix second bounds `[min_date, max_date]` for one day or a day
/// range (unordered inputs are normalized).
pub fn date_range_timestamps(day_a: i64, day_b: i64) -> Option<(i32, i32)> {
    let first = day_a.min(day_b);
    let last = day_a.max(day_b);
    let start = crate::search_filters::local_midnight(first);
    let end = crate::search_filters::local_midnight(last.checked_add(1)?).checked_sub(1)?;
    let min_date = i32::try_from(start).ok()?;
    let max_date = i32::try_from(end).ok()?;
    Some((min_date, max_date))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::UserId;

    fn private() -> ChatKind {
        ChatKind::Private { user_id: UserId(5) }
    }

    fn group() -> ChatKind {
        ChatKind::BasicGroup { basic_group_id: 2 }
    }

    #[test]
    fn nothing_to_clear_without_a_flag() {
        assert_eq!(plan_for(&private(), false, false, false, false), None);
    }

    #[test]
    fn a_contact_offers_the_checkbox_when_the_other_side_can_be_cleared() {
        let plan = plan_for(&private(), false, true, true, false).unwrap();
        assert_eq!(plan.target, ClearTarget::Contact);
        assert_eq!(plan.revoke, Revoke::Choose);
        assert!(!plan.for_me_note);
    }

    #[test]
    fn a_contact_without_revoke_clears_for_me_only() {
        let plan = plan_for(&private(), false, true, false, false).unwrap();
        assert_eq!(plan.revoke, Revoke::Fixed(false));
    }

    #[test]
    fn a_group_without_revoke_says_it_clears_for_me() {
        let plan = plan_for(&group(), false, true, false, false).unwrap();
        assert_eq!(plan.target, ClearTarget::Group);
        assert_eq!(plan.revoke, Revoke::Fixed(false));
        assert!(plan.for_me_note);
        let owner = plan_for(&group(), false, true, true, false).unwrap();
        assert_eq!(owner.revoke, Revoke::Choose);
        assert!(!owner.for_me_note);
    }

    #[test]
    fn a_channel_has_no_checkbox() {
        let supergroup = ChatKind::Supergroup {
            supergroup_id: 3,
            is_channel: true,
        };
        let plan = plan_for(&supergroup, false, false, true, true).unwrap();
        assert_eq!(plan.target, ClearTarget::Channel);
        assert_eq!(plan.revoke, Revoke::Fixed(true));
    }

    #[test]
    fn saved_messages_clear_for_me() {
        let plan = plan_for(&private(), true, true, false, false).unwrap();
        assert_eq!(plan.target, ClearTarget::SavedMessages);
        assert_eq!(plan.revoke, Revoke::Fixed(false));
    }

    #[test]
    fn everyone_only_is_not_a_choice() {
        let plan = plan_for(&private(), false, false, true, false).unwrap();
        assert_eq!(plan.revoke, Revoke::Fixed(true));
    }

    #[test]
    fn delete_by_date_allows_only_private_and_basic_groups() {
        assert_eq!(
            delete_by_date_plan_for(&private(), false, true, true),
            Some(DeleteByDatePlan { allow_revoke: true })
        );
        assert_eq!(
            delete_by_date_plan_for(&private(), false, true, false),
            Some(DeleteByDatePlan {
                allow_revoke: false
            })
        );
        // Saved Messages and BasicGroup never offer revoke.
        assert_eq!(
            delete_by_date_plan_for(&private(), true, true, true),
            Some(DeleteByDatePlan {
                allow_revoke: false
            })
        );
        assert_eq!(
            delete_by_date_plan_for(&group(), false, true, true),
            Some(DeleteByDatePlan {
                allow_revoke: false
            })
        );
        // Secret chats and supergroups/channels are unsupported by TDLib.
        let secret = ChatKind::Secret {
            secret_chat_id: 9,
            user_id: UserId(5),
        };
        assert_eq!(delete_by_date_plan_for(&secret, false, true, true), None);
        let supergroup = ChatKind::Supergroup {
            supergroup_id: 3,
            is_channel: false,
        };
        assert_eq!(
            delete_by_date_plan_for(&supergroup, false, true, true),
            None
        );
        let channel = ChatKind::Supergroup {
            supergroup_id: 4,
            is_channel: true,
        };
        assert_eq!(delete_by_date_plan_for(&channel, false, true, true), None);
        assert_eq!(
            delete_by_date_plan_for(&private(), false, false, false),
            None
        );
    }

    #[test]
    fn date_range_timestamps_normalizes_order_and_covers_full_days() {
        let day_a = crate::search_filters::day_number(2026, 6, 10);
        let day_b = crate::search_filters::day_number(2026, 6, 12);
        let (min_1, max_1) = date_range_timestamps(day_a, day_b).unwrap();
        let (min_2, max_2) = date_range_timestamps(day_b, day_a).unwrap();
        assert_eq!((min_1, max_1), (min_2, max_2));
        assert!(min_1 < max_1);
        let (single_min, single_max) = date_range_timestamps(day_a, day_a).unwrap();
        assert!(single_max - single_min >= 86_399 - 3600);
        assert!(single_max - single_min <= 86_399 + 3600);
    }
}
