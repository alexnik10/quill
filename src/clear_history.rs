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
use crate::telegram::envelope::{ChatKind, SecretChatState};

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

/// Which kind of chat a delete/leave confirmation box targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteChatTarget {
    /// The user's own Saved Messages.
    SavedMessages,
    /// A private chat, bot chat, or secret chat.
    Private,
    /// A basic group ("Delete and leave" / "Delete for everyone").
    BasicGroup,
    /// A supergroup ("Leave group" / "Delete for everyone").
    Supergroup,
    /// A broadcast channel ("Leave channel" / "Delete for everyone").
    Channel,
}

/// Inputs needed to decide what a delete-chat / leave-chat dialog shows and sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteChatFacts<'a> {
    pub kind: &'a ChatKind,
    pub is_self_chat: bool,
    pub is_bot: bool,
    pub is_direct_messages: bool,
    pub secret_state: Option<&'a SecretChatState>,
    pub can_be_deleted_only_for_self: bool,
    pub can_be_deleted_for_all_users: bool,
}

/// The delete/leave confirmation plan for a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteChatPlan {
    pub target: DeleteChatTarget,
    pub revoke: Revoke,
}

impl DeleteChatPlan {
    /// Effective `revoke` flag given the checkbox state (`checked`).
    pub fn effective_revoke(self, checked: bool) -> bool {
        match self.revoke {
            Revoke::Choose => checked,
            Revoke::Fixed(revoke) => revoke,
        }
    }
}

fn revoke_choice(only_for_self: bool, for_all: bool) -> Revoke {
    if !for_all {
        Revoke::Fixed(false)
    } else if !only_for_self {
        Revoke::Fixed(true)
    } else {
        Revoke::Choose
    }
}

/// TDLib (`MessagesManager::can_delete_dialog`) returns
/// `(can_be_deleted_only_for_self: false, can_be_deleted_for_all_users: true)`
/// for active (`Pending` and `Ready`) secret chats and `(true, false)` for
/// `Closed` ones. In the delete-chat dialog, `Ready` secret chats offer an
/// unchecked "Also delete for <Name>" checkbox (matching Telegram X
/// `TdlibUi.showDeleteChatConfirm`), sending
/// `deleteChatHistory(remove_from_chat_list=true, revoke=true)` before
/// `closeSecretChat` when checked, or `closeSecretChat` before
/// `deleteChatHistory(remove_from_chat_list=true, revoke=false)` when unchecked.
/// `Pending`, `Closed`, and unknown-state secret chats never offer or silently
/// trigger revoke from delete-chat.
fn secret_chat_delete_revoke(secret_state: Option<&SecretChatState>) -> Revoke {
    match secret_state {
        Some(SecretChatState::Ready) => Revoke::Choose,
        Some(SecretChatState::Pending | SecretChatState::Closed | SecretChatState::Unknown(_))
        | None => Revoke::Fixed(false),
    }
}

/// What the delete/leave chat confirmation offers for `facts`, or `None` when
/// TDLib allows no deletion or leaving at all.
pub fn delete_chat_plan(facts: DeleteChatFacts<'_>) -> Option<DeleteChatPlan> {
    let only_for_self = facts.can_be_deleted_only_for_self;
    let for_all = facts.can_be_deleted_for_all_users;
    match facts.kind {
        ChatKind::Private { .. } => {
            if !only_for_self && !for_all {
                return None;
            }
            if facts.is_self_chat {
                return Some(DeleteChatPlan {
                    target: DeleteChatTarget::SavedMessages,
                    revoke: Revoke::Fixed(false),
                });
            }
            if facts.is_bot {
                return Some(DeleteChatPlan {
                    target: DeleteChatTarget::Private,
                    revoke: Revoke::Fixed(false),
                });
            }
            Some(DeleteChatPlan {
                target: DeleteChatTarget::Private,
                revoke: revoke_choice(only_for_self, for_all),
            })
        }
        ChatKind::Secret { .. } => {
            if !only_for_self && !for_all {
                return None;
            }
            Some(DeleteChatPlan {
                target: DeleteChatTarget::Private,
                revoke: secret_chat_delete_revoke(facts.secret_state),
            })
        }
        ChatKind::BasicGroup { .. } => {
            if !only_for_self && !for_all {
                return None;
            }
            Some(DeleteChatPlan {
                target: DeleteChatTarget::BasicGroup,
                revoke: revoke_choice(only_for_self, for_all),
            })
        }
        ChatKind::Supergroup { is_channel, .. } => {
            let target = if *is_channel {
                DeleteChatTarget::Channel
            } else {
                DeleteChatTarget::Supergroup
            };
            let revoke = if !facts.is_direct_messages && for_all {
                Revoke::Choose
            } else {
                Revoke::Fixed(false)
            };
            Some(DeleteChatPlan { target, revoke })
        }
        ChatKind::Unknown => None,
    }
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
    fn secret_chat_clear_history_follows_tdlib_flags() {
        let secret = ChatKind::Secret {
            secret_chat_id: 9,
            user_id: UserId(5),
        };
        // Active secret chats (Pending/Ready) report (only_for_self: false, for_all: true):
        // TDLib rejects revoke=false with 400 "Can't delete history ... only for self".
        let active = plan_for(&secret, false, false, true, false).unwrap();
        assert_eq!(active.target, ClearTarget::Contact);
        assert_eq!(active.revoke, Revoke::Fixed(true));
        // Closed secret chats report (only_for_self: true, for_all: false).
        let closed = plan_for(&secret, false, true, false, false).unwrap();
        assert_eq!(closed.target, ClearTarget::Contact);
        assert_eq!(closed.revoke, Revoke::Fixed(false));
        assert_eq!(plan_for(&secret, false, false, false, false), None);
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

    fn delete_facts<'a>(kind: &'a ChatKind) -> DeleteChatFacts<'a> {
        DeleteChatFacts {
            kind,
            is_self_chat: false,
            is_bot: false,
            is_direct_messages: false,
            secret_state: None,
            can_be_deleted_only_for_self: true,
            can_be_deleted_for_all_users: true,
        }
    }

    #[test]
    fn delete_chat_plan_private_flag_combinations() {
        let priv_kind = private();
        let both = delete_chat_plan(delete_facts(&priv_kind)).unwrap();
        assert_eq!(both.target, DeleteChatTarget::Private);
        assert_eq!(both.revoke, Revoke::Choose);
        assert!(!both.effective_revoke(false));
        assert!(both.effective_revoke(true));

        let mut self_only = delete_facts(&priv_kind);
        self_only.can_be_deleted_for_all_users = false;
        let plan_self = delete_chat_plan(self_only).unwrap();
        assert_eq!(plan_self.revoke, Revoke::Fixed(false));
        assert!(!plan_self.effective_revoke(true));

        let mut all_only = delete_facts(&priv_kind);
        all_only.can_be_deleted_only_for_self = false;
        let plan_all = delete_chat_plan(all_only).unwrap();
        assert_eq!(plan_all.revoke, Revoke::Fixed(true));
        assert!(plan_all.effective_revoke(false));

        let mut neither = delete_facts(&priv_kind);
        neither.can_be_deleted_only_for_self = false;
        neither.can_be_deleted_for_all_users = false;
        assert_eq!(delete_chat_plan(neither), None);
    }

    #[test]
    fn delete_chat_plan_saved_messages_and_bots_never_revoke() {
        let priv_kind = private();
        let mut saved = delete_facts(&priv_kind);
        saved.is_self_chat = true;
        let saved_plan = delete_chat_plan(saved).unwrap();
        assert_eq!(saved_plan.target, DeleteChatTarget::SavedMessages);
        assert_eq!(saved_plan.revoke, Revoke::Fixed(false));

        let mut bot = delete_facts(&priv_kind);
        bot.is_bot = true;
        let bot_plan = delete_chat_plan(bot).unwrap();
        assert_eq!(bot_plan.target, DeleteChatTarget::Private);
        assert_eq!(bot_plan.revoke, Revoke::Fixed(false));
    }

    #[test]
    fn delete_chat_plan_secret_and_basic_group() {
        let secret = ChatKind::Secret {
            secret_chat_id: 9,
            user_id: UserId(5),
        };
        // Ready secret chat offers Revoke::Choose with TDLib's real active flags
        // (only_for_self: false, for_all: true), and also for synthetic flag combos.
        for (only_for_self, for_all) in [(false, true), (true, false), (true, true)] {
            let mut ready_secret = delete_facts(&secret);
            ready_secret.secret_state = Some(&SecretChatState::Ready);
            ready_secret.can_be_deleted_only_for_self = only_for_self;
            ready_secret.can_be_deleted_for_all_users = for_all;
            assert_eq!(
                delete_chat_plan(ready_secret),
                Some(DeleteChatPlan {
                    target: DeleteChatTarget::Private,
                    revoke: Revoke::Choose,
                })
            );
        }
        let mut ready_none = delete_facts(&secret);
        ready_none.secret_state = Some(&SecretChatState::Ready);
        ready_none.can_be_deleted_only_for_self = false;
        ready_none.can_be_deleted_for_all_users = false;
        assert_eq!(delete_chat_plan(ready_none), None);

        // Pending, Closed, Unknown, and None never offer or force revoke in delete-chat.
        let unknown = SecretChatState::Unknown("future".to_string());
        for (state, only_for_self, for_all) in [
            (Some(&SecretChatState::Pending), false, true),
            (Some(&SecretChatState::Pending), true, true),
            (Some(&SecretChatState::Closed), true, false),
            (Some(&SecretChatState::Closed), true, true),
            (Some(&unknown), false, true),
            (None, false, true),
        ] {
            let mut non_ready = delete_facts(&secret);
            non_ready.secret_state = state;
            non_ready.can_be_deleted_only_for_self = only_for_self;
            non_ready.can_be_deleted_for_all_users = for_all;
            assert_eq!(
                delete_chat_plan(non_ready),
                Some(DeleteChatPlan {
                    target: DeleteChatTarget::Private,
                    revoke: Revoke::Fixed(false),
                })
            );
        }

        let grp = group();
        assert_eq!(
            delete_chat_plan(delete_facts(&grp)),
            Some(DeleteChatPlan {
                target: DeleteChatTarget::BasicGroup,
                revoke: Revoke::Choose,
            })
        );
        let mut member_group = delete_facts(&grp);
        member_group.can_be_deleted_for_all_users = false;
        assert_eq!(
            delete_chat_plan(member_group),
            Some(DeleteChatPlan {
                target: DeleteChatTarget::BasicGroup,
                revoke: Revoke::Fixed(false),
            })
        );
        let mut none_group = delete_facts(&grp);
        none_group.can_be_deleted_only_for_self = false;
        none_group.can_be_deleted_for_all_users = false;
        assert_eq!(delete_chat_plan(none_group), None);
    }

    #[test]
    fn delete_chat_plan_supergroups_channels_monoforum_and_unknown() {
        let sg = ChatKind::Supergroup {
            supergroup_id: 3,
            is_channel: false,
        };
        assert_eq!(
            delete_chat_plan(delete_facts(&sg)),
            Some(DeleteChatPlan {
                target: DeleteChatTarget::Supergroup,
                revoke: Revoke::Choose,
            })
        );
        let mut sg_member = delete_facts(&sg);
        sg_member.can_be_deleted_for_all_users = false;
        assert_eq!(
            delete_chat_plan(sg_member),
            Some(DeleteChatPlan {
                target: DeleteChatTarget::Supergroup,
                revoke: Revoke::Fixed(false),
            })
        );
        let mut dm_monoforum = delete_facts(&sg);
        dm_monoforum.is_direct_messages = true;
        assert_eq!(
            delete_chat_plan(dm_monoforum),
            Some(DeleteChatPlan {
                target: DeleteChatTarget::Supergroup,
                revoke: Revoke::Fixed(false),
            })
        );

        let ch = ChatKind::Supergroup {
            supergroup_id: 4,
            is_channel: true,
        };
        assert_eq!(
            delete_chat_plan(delete_facts(&ch)),
            Some(DeleteChatPlan {
                target: DeleteChatTarget::Channel,
                revoke: Revoke::Choose,
            })
        );
        let mut ch_member = delete_facts(&ch);
        ch_member.can_be_deleted_for_all_users = false;
        assert_eq!(
            delete_chat_plan(ch_member),
            Some(DeleteChatPlan {
                target: DeleteChatTarget::Channel,
                revoke: Revoke::Fixed(false),
            })
        );

        assert_eq!(delete_chat_plan(delete_facts(&ChatKind::Unknown)), None);
    }
}
