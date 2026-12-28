//! Chat-member and secret-chat acceptors.
use super::*;
use crate::telegram::envelope::ChatAvailableReactions;

impl From<crate::telegram::envelope::ChatAdminRights> for AdminRights {
    fn from(rights: crate::telegram::envelope::ChatAdminRights) -> Self {
        Self {
            post_messages: Some(rights.can_post_messages),
            invite_users: Some(rights.can_invite_users),
            change_info: Some(rights.can_change_info),
            send_welcome_messages: Some(rights.can_send_welcome_messages),
            promote_members: Some(rights.can_promote_members),
            restrict_members: Some(rights.can_restrict_members),
            pin_messages: Some(rights.can_pin_messages),
        }
    }
}

impl Session {
    /// Whether the current user has Telegram Premium (`user.is_premium`,
    /// schema 1.8.67 line 2403) — gates `premiumFeatureRichMessages`
    /// ("The ability to send rich messages"). False until our own user
    /// object arrives.
    /// The chat with yourself (TDLib: a private chat whose id is your user
    /// id), shown as "Saved Messages" with a bookmark.
    pub fn is_saved_messages(&self, chat_id: ChatId) -> bool {
        self.my_user_id == Some(chat_id.0)
    }

    /// Whether `kind` is a regular bot (non-support) private chat.
    pub fn is_regular_bot_chat(&self, kind: &ChatKind) -> bool {
        match kind {
            ChatKind::Private { user_id } => self
                .user(user_id.0)
                .is_some_and(|user| user.is_bot && !user.is_support),
            _ => false,
        }
    }

    /// Delete/leave confirmation plan for `chat` in this session.
    pub fn delete_chat_plan(
        &self,
        chat: &ChatSummary,
    ) -> Option<crate::clear_history::DeleteChatPlan> {
        crate::clear_history::delete_chat_plan(crate::clear_history::DeleteChatFacts {
            kind: &chat.kind,
            is_self_chat: self.is_saved_messages(chat.id),
            is_bot: self.is_regular_bot_chat(&chat.kind),
            is_direct_messages: self.direct_messages_role(chat.id).is_some(),
            secret_state: chat.secret_state.as_ref(),
            can_be_deleted_only_for_self: chat.can_be_deleted_only_for_self,
            can_be_deleted_for_all_users: chat.can_be_deleted_for_all_users,
        })
    }

    /// A secret chat: its messages stay between the two devices, so TDLib
    /// offers no reactions, forwards, edits, pins, links or reports there
    /// and a delete always reaches both sides.
    pub fn is_secret_chat(&self, chat_id: ChatId) -> bool {
        self.chats.get(&chat_id.0).is_some_and(|chat| {
            matches!(
                chat.kind,
                crate::telegram::envelope::ChatKind::Secret { .. }
            )
        })
    }

    /// TDLib's name of the standard reaction drawn as `shown` (which may
    /// carry U+FE0F): from `message`'s options, else the active reactions,
    /// else `shown` without it.
    pub fn reaction_name(&self, message: Option<(ChatId, MessageId)>, shown: &str) -> String {
        let bare = |emoji: &str| emoji.replace('\u{fe0f}', "");
        let wanted = bare(shown);
        let offered = message
            .and_then(|(chat, id)| self.stickers.message_reaction_options.ready_for(chat, id))
            .map(|options| options.all())
            .unwrap_or_default();
        offered
            .into_iter()
            .filter_map(|choice| match choice {
                ReactionChoice::Emoji(emoji) => Some(emoji),
                ReactionChoice::CustomEmoji(_) => None,
            })
            .chain(self.stickers.active_reactions.iter().cloned())
            .find(|name| bare(name) == wanted)
            .unwrap_or(wanted)
    }

    /// Whether the quick reaction `choice` can go on `message`, as far as is
    /// known (Telegram Desktop `toggleFavoriteReaction`: it must be among
    /// `LookupPossibleReactions`). `true` when the chat did not say.
    pub fn quick_reaction_possible(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        choice: &ReactionChoice,
    ) -> bool {
        // One already on the message can always be joined or taken back.
        let on_message = self
            .loaded_message(chat_id, message_id)
            .is_some_and(|message| {
                message.reaction_chips().iter().any(|chip| {
                    ReactionChoice::from_type(&chip.reaction_type).as_ref() == Some(choice)
                })
            });
        if on_message {
            return true;
        }
        if let Some(options) = self
            .stickers
            .message_reaction_options
            .ready_for(chat_id, message_id)
        {
            return options.all().contains(choice)
                || (options.allow_custom_emoji
                    && matches!(choice, ReactionChoice::CustomEmoji(_)));
        }
        match (self.chat_available_reactions(chat_id), choice) {
            (Some(ChatAvailableReactions::Some { reactions, .. }), _) => reactions
                .iter()
                .any(|one| ReactionChoice::from_type(one).as_ref() == Some(choice)),
            (Some(ChatAvailableReactions::All { .. }), ReactionChoice::Emoji(emoji)) => {
                let active = &self.stickers.active_reactions;
                active.is_empty() || active.contains(emoji)
            }
            _ => true,
        }
    }

    /// `message` may get a reaction: it is sent, and its chat has them
    /// (TDLib `get_dialog_active_reactions` is empty for a secret chat).
    pub fn can_react_to(&self, message: &HistoryMessage) -> bool {
        message.can_react() && !self.is_secret_chat(message.chat_id)
    }

    /// Who wrote a chat's last message, for group previews ("Dad: hi",
    /// "You: hi"), as Telegram Desktop shows them. `None` for private
    /// chats and channels, which show the text alone.
    pub fn chat_preview_sender(&self, chat: &ChatSummary) -> Option<String> {
        if chat.last_preview_style().service {
            return None;
        }
        let group = matches!(
            chat.kind,
            ChatKind::BasicGroup { .. }
                | ChatKind::Supergroup {
                    is_channel: false,
                    ..
                }
        );
        let last = chat.last_message().copied().filter(|_| group)?;
        self.preview_sender(last.is_outgoing, last.sender)
    }

    /// Who wrote a forum topic's last message, by the same rule as
    /// [`Self::chat_preview_sender`]: `None` for a service message, which
    /// names its actor itself.
    pub fn topic_preview_sender(
        &self,
        last: &crate::telegram::envelope::TopicLastMessage,
    ) -> Option<String> {
        if last.style.service {
            return None;
        }
        self.preview_sender(last.is_outgoing, last.sender)
    }

    /// "You" for your own message, else the sender's first name (the full
    /// name when it has none) or the sending chat's title; `None` when the
    /// sender isn't known yet.
    fn preview_sender(&self, is_outgoing: bool, sender: Option<MessageSender>) -> Option<String> {
        if is_outgoing {
            return Some("You".to_string());
        }
        match sender? {
            MessageSender::User { user_id } => self.users.get(&user_id).map(|user| {
                if user.first_name.trim().is_empty() {
                    user.display_name()
                } else {
                    user.first_name.clone()
                }
            }),
            MessageSender::Chat { chat_id } => self.chats.get(&chat_id).map(|c| c.title.clone()),
        }
    }

    /// First name of a user (or title of a sender chat), for the
    /// "Dana is typing" line; empty when unknown.
    pub fn sender_first_name(&self, sender: MessageSender) -> String {
        match sender {
            MessageSender::User { user_id } => self
                .users
                .get(&user_id)
                .map(|user| {
                    if user.first_name.trim().is_empty() {
                        user.display_name()
                    } else {
                        user.first_name.clone()
                    }
                })
                .unwrap_or_default(),
            MessageSender::Chat { chat_id } => self
                .chats
                .get(&chat_id)
                .map(|c| c.title.clone())
                .unwrap_or_default(),
        }
    }

    /// The display name of a message's author: you, the sending user or
    /// chat, else the chat's title (channel posts).
    pub fn message_author_name(&self, message: &HistoryMessage) -> String {
        let user_name = |user_id: i64| self.users.get(&user_id).map(|user| user.display_name());
        let name = if message.is_outgoing {
            self.my_user_id.and_then(user_name)
        } else {
            match message.sender {
                Some(MessageSender::User { user_id }) => user_name(user_id),
                Some(MessageSender::Chat { chat_id }) => {
                    self.chats.get(&chat_id).map(|chat| chat.title.clone())
                }
                None => None,
            }
        };
        name.or_else(|| {
            self.chats
                .get(&message.chat_id.0)
                .map(|chat| chat.title.clone())
        })
        .unwrap_or_default()
    }

    /// TDLib's `is_premium` option when known, else the own user record.
    pub fn my_is_premium(&self) -> bool {
        self.payments.premium_option.unwrap_or_else(|| {
            self.my_user_id
                .and_then(|me| self.users.get(&me))
                .is_some_and(|user| user.is_premium)
        })
    }

    /// `supergroup.status` carries the viewer's own membership for any chat
    /// TDLib has loaded, including a public channel opened from search or a
    /// `t.me` link that is not in the chat list. `getChatMember(me)` can fail
    /// for such a non-member, so the bar must not depend on it alone.
    /// Adopt the supergroup status for every channel chat of `supergroup_id`,
    /// with an administrator's rights.
    pub(crate) fn adopt_supergroup_status(&mut self, supergroup_id: i64) {
        let Some(status) = self
            .groups
            .supergroup_member_status
            .get(&supergroup_id)
            .copied()
        else {
            return;
        };
        if status == ChannelMemberStatus::Unknown {
            return;
        }
        let rights = self
            .groups
            .supergroup_own_rights
            .get(&supergroup_id)
            .copied();
        let restriction = self
            .groups
            .supergroup_own_restriction
            .get(&supergroup_id)
            .copied();
        let Some(chat) = self.supergroup_chat_mut(supergroup_id) else {
            return;
        };
        let chat_id = chat.id;
        // TDLib's supergroup status is the viewer's current standing: a
        // promotion, a demotion, a handover and a changed right all land here.
        let first_status = chat.member_status().is_none();
        chat.adopt_status_only(status);
        if status == ChannelMemberStatus::Administrator
            && let Some(rights) = rights
        {
            chat.record_own_member(status, AdminRights::from(rights), None);
        }
        // A change carries the new limits; the same restricted status can
        // too. The first status a chat learns leaves them to the own-member
        // probe.
        if !first_status && status == ChannelMemberStatus::Restricted && restriction.is_some() {
            chat.record_own_member(status, AdminRights::default(), restriction);
        }
        self.drop_similar_strip_if_not_member(chat_id);
    }

    /// `getChatMember(me)` failed (TDLib answers "Member not found" for a
    /// channel the viewer never joined): fall back to the supergroup status.
    pub(crate) fn adopt_supergroup_status_for_chat(&mut self, chat_id: ChatId) {
        let Some(ChatKind::Supergroup { supergroup_id, .. }) =
            self.chats.get(&chat_id.0).map(|chat| chat.kind.clone())
        else {
            return;
        };
        self.adopt_supergroup_status(supergroup_id);
    }

    /// Record own channel membership from `getChatMember` / `updateChatMember`.
    /// The member is only trusted when `member_id` is the current user.
    pub fn accept_own_chat_member(&mut self, chat_id: ChatId, member: ParsedChatMember) {
        let own = self
            .my_user_id
            .is_some_and(|me| member.member_id == MessageSender::User { user_id: me });
        if !own {
            self.diagnostics.record(Diagnostic {
                category: "reducer",
                type_name: Some("chatMember".into()),
                extra: Some(chat_id.0 as u64),
                seq: None,
                note: "foreign-member-ignored",
            });
            return;
        }
        if let Some(chat) = self.chats.get_mut(&chat_id.0) {
            // The status and the rights that belong to it land together, so
            // rights of an old status never outlive it.
            let rights = member
                .admin_rights()
                .map(AdminRights::from)
                .unwrap_or_default();
            chat.record_own_member(member.status(), rights, member.restriction());
        }
        self.drop_similar_strip_if_not_member(chat_id);
    }

    /// Phase B1: record a secret chat (`updateSecretChat` or a
    /// `getSecretChat` answer), fanning the state out to the chat
    /// summary when the chat is already known. `updateSecretChat` is
    /// guaranteed to arrive *before* the chat identifier is returned
    /// (schema 1.8.67, line 10740), hence the session-level map that
    /// `updateNewChat` hydrates from; a satisfied fetch leaves
    /// `secret_chat_fetch_queue`.
    pub(crate) fn accept_secret_chat(&mut self, secret_chat: &ParsedSecretChat) {
        let state = secret_chat.state.clone();
        self.users_state
            .secret_chat_states
            .insert(secret_chat.id, secret_chat.clone());
        self.users_state
            .secret_chat_fetch_queue
            .retain(|id| *id != secret_chat.id);
        for chat in self.chats.values_mut() {
            if let ChatKind::Secret { secret_chat_id, .. } = &chat.kind
                && *secret_chat_id == secret_chat.id
            {
                chat.secret_state = Some(state.clone());
                // TDLib (`MessagesManager::on_update_secret_chat_state`) does
                // not re-send `updateNewChat` when a secret chat closes, so
                // keep the delete flags aligned with `can_delete_dialog`.
                if state == SecretChatState::Closed {
                    chat.can_be_deleted_only_for_self = true;
                    chat.can_be_deleted_for_all_users = false;
                }
            }
        }
    }
}
