//! Forum topics.
use super::*;
use crate::wake::Signal;

impl Session {
    /// A topic change of ours was confirmed: the list is fetched again. A
    /// deleted topic leaves at once.
    pub(crate) fn forum_topics_changed(
        &mut self,
        chat_id: ChatId,
        purpose: Option<RequestPurpose>,
    ) {
        if let Some(RequestPurpose::Threads(ThreadsPurpose::DeleteForumTopic { forum_topic_id })) =
            purpose
        {
            self.threads
                .forum_topics
                .forget_topic(chat_id.0, forum_topic_id);
        }
        self.threads.forum_topics.outdate(chat_id.0);
    }

    /// Phase 5.1: enter a forum topic's view. Returns the topic's cached
    /// info, if the chat's topic list is already loaded.
    pub fn select_topic(&mut self, chat_id: ChatId, forum_topic_id: i32) -> Option<ForumTopic> {
        let previous = self.open.topic();
        if previous != Some(forum_topic_id) {
            self.leave_topic_media();
        }
        self.open = OpenView::Topic {
            chat: chat_id,
            topic: forum_topic_id,
        };
        self.reclaim_topic_history(chat_id, forum_topic_id);
        // A topic opened anew has no unread bar left from before.
        if previous != Some(forum_topic_id)
            && let Some(history) = self
                .threads
                .topic_histories
                .get_mut(&(chat_id.0, forum_topic_id))
        {
            history.unread_anchor = None;
        }
        if let Some(previous) = previous.filter(|previous| *previous != forum_topic_id) {
            self.release_topic_history(chat_id, previous);
        }
        self.clear_topic_load_failed(chat_id, forum_topic_id);
        self.close_topic_thread_unless(Some(forum_topic_id));
        self.view_generation.bump();
        // Subsection tabs: rows seen in "All" were read as chat history;
        // seen again in the topic they are read as topic history
        // (`messageSourceForumTopicHistory`), which is what moves the
        // topic's own read position in TDLib.
        if let Some(history) = self.histories.get_mut(&chat_id.0) {
            history.views.forget_settled();
        }
        self.open_topic_info(chat_id)
    }

    /// Where the forum's topic list sits (tdesktop `Dialogs::Widget::showForum`
    /// puts the topics where the chat list was). `window_width` is the
    /// window's width in pixels; `peek_chats` is the user's "show the chat
    /// list again" choice on a narrow window.
    pub fn forum_column(&self, window_width: f32, peek_chats: bool) -> ForumColumn {
        let Some(chat_id) = self.open_chat_id() else {
            return ForumColumn::Hidden;
        };
        let is_forum = self
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.is_forum_chat());
        if !is_forum
            || !self.chat_views_as_topics(chat_id)
            || self.subsection_tabs_used_for(chat_id)
        {
            return ForumColumn::Hidden;
        }
        if window_width >= FORUM_COLUMN_COLLAPSE_BELOW {
            ForumColumn::Beside
        } else if peek_chats {
            ForumColumn::Hidden
        } else {
            ForumColumn::Replacing
        }
    }

    /// Phase 5.1: leave the topic view, back to the forum's topic list.
    pub fn deselect_topic(&mut self) {
        if let OpenView::Topic { chat, topic } = self.open {
            self.leave_topic_media();
            self.open = OpenView::Chat { chat };
            self.release_topic_history(chat, topic);
        }
        self.close_topic_thread_unless(None);
        self.view_generation.bump();
    }

    /// A thread opened inside a forum topic belongs to that topic: leaving
    /// the topic (or choosing another) closes it.
    fn close_topic_thread_unless(&mut self, topic: Option<i32>) {
        if self
            .threads
            .thread
            .as_ref()
            .is_some_and(|thread| thread.forum_topic_id.is_some() && thread.forum_topic_id != topic)
        {
            self.threads.thread = None;
        }
    }

    /// `topic` is closed and the viewer may not write in it: those who can
    /// reopen it still can (tdesktop `Data::CanSendAnyOf`:
    /// `!topic->closed() || topic->canToggleClosed()`), its creator and
    /// whoever manages topics.
    pub fn topic_closed_to_viewer(&self, chat_id: ChatId, topic: &ForumTopic) -> bool {
        topic.is_closed && !topic.is_outgoing && !self.chat_can_manage_topics(chat_id)
    }

    /// Phase 5.1: cached info for the open topic, if any.
    pub fn open_topic_info(&self, chat_id: ChatId) -> Option<ForumTopic> {
        let topic_id = self.open_forum_topic()?;
        self.threads
            .forum_topics
            .get(&chat_id.0)?
            .iter()
            .find(|t| t.forum_topic_id == topic_id)
            .cloned()
    }

    /// Phase 5.1: topics for a forum chat, sorted by `order` descending
    /// (schema: "Topics must be sorted by the order in descending order").
    pub fn ordered_forum_topics(&self, chat_id: ChatId) -> Vec<ForumTopic> {
        self.ordered_forum_topic_refs(chat_id)
            .into_iter()
            .cloned()
            .collect()
    }

    /// [`Self::ordered_forum_topics`] without cloning the topics.
    pub fn ordered_forum_topic_refs(&self, chat_id: ChatId) -> Vec<&ForumTopic> {
        let mut topics: Vec<&ForumTopic> = self
            .threads
            .forum_topics
            .get(&chat_id.0)
            .map(|topics| topics.iter().collect())
            .unwrap_or_default();
        topics.sort_by(|a, b| b.order.cmp(&a.order).then(a.name.cmp(&b.name)));
        topics
    }

    /// The chat backed by `supergroup_id`, found by its id rather than a
    /// walk over every chat. A chat no `updateNewChat` named yet has the id
    /// TDLib derives from the supergroup.
    pub(crate) fn supergroup_chat_mut(&mut self, supergroup_id: i64) -> Option<&mut ChatSummary> {
        let chat_id = self
            .groups
            .supergroup_chat_ids
            .get(&supergroup_id)
            .copied()
            .unwrap_or(ChatId::from_supergroup(supergroup_id).0);
        self.chats
            .get_mut(&chat_id)
            .filter(|chat| {
                matches!(chat.kind, ChatKind::Supergroup { supergroup_id: id, .. } if id == supergroup_id)
            })
    }

    /// Phase 5.1: record `supergroup.is_forum` for the chat backed by this
    /// supergroup (via `updateSupergroup` or the `getSupergroup` response).
    /// Returns true when a chat was updated.
    pub fn set_supergroup_forum(&mut self, supergroup_id: i64, is_forum: bool) -> bool {
        self.groups
            .supergroup_is_forum
            .insert(supergroup_id, is_forum);
        let Some(chat) = self.supergroup_chat_mut(supergroup_id) else {
            return false;
        };
        let changed = chat.is_forum != Some(is_forum);
        chat.is_forum = Some(is_forum);
        changed
    }

    /// `updateNewChat`: take on the forum flag `updateSupergroup` sent ahead
    /// of the chat.
    pub(crate) fn adopt_supergroup_forum_for_chat(&mut self, chat_id: ChatId) {
        if let Some(chat) = self.chats.get_mut(&chat_id.0)
            && let ChatKind::Supergroup { supergroup_id, .. } = chat.kind
            && let Some(is_forum) = self.groups.supergroup_is_forum.get(&supergroup_id)
        {
            chat.is_forum = Some(*is_forum);
        }
    }

    /// Before `status` is recorded: the account just became a member, so a
    /// topic list TDLib refused it before is owed again. Only the change asks:
    /// a list refused to a member waits, like any failed one.
    pub(crate) fn note_supergroup_joined(
        &mut self,
        supergroup_id: i64,
        status: ChannelMemberStatus,
    ) {
        let was_joined = self
            .groups
            .supergroup_member_status
            .get(&supergroup_id)
            .is_some_and(|before| before.is_joined());
        if was_joined || !status.is_joined() {
            return;
        }
        if let Some(chat_id) = self.supergroup_chat_mut(supergroup_id).map(|chat| chat.id) {
            self.threads.forum_topics.clear_failure(chat_id.0);
        }
    }

    /// Parity slice: cache the first active username for a supergroup
    /// (`updateSupergroup` / `getSupergroup` response). An empty username is
    /// stored as an empty sentinel (not removed) so `maybe_fetch_supergroup_profile`
    /// doesn't re-send `getSupergroup` on every re-open of a username-less
    /// supergroup; server-pushed `updateSupergroup` still refreshes it.
    /// Render sites must filter empty before display.
    pub fn set_supergroup_username(&mut self, supergroup_id: i64, username: String) {
        self.groups
            .supergroup_usernames
            .insert(supergroup_id, username);
    }

    /// Parity slice: cached first active username for a supergroup, if any.
    /// May be an empty sentinel when the supergroup has no username —
    /// callers should filter empty before rendering.
    pub fn supergroup_username(&self, supergroup_id: i64) -> Option<&str> {
        self.groups
            .supergroup_usernames
            .get(&supergroup_id)
            .map(String::as_str)
    }

    /// Parity slice: the cached `chat.photo.small` file for a chat, if it
    /// has been marked downloaded (its `local.path` usable). `None` when
    /// the chat has no photo or the file is not local yet.
    pub fn chat_photo_path(&self, chat_id: ChatId) -> Option<&str> {
        let file_id = self.chats.get(&chat_id.0)?.photo_file_id?;
        self.media.files.get(&file_id)?.usable_path()
    }

    /// The user's downloaded small avatar. A missing one is claimed for
    /// download, the way tdesktop loads a userpic when it paints it.
    pub fn user_photo_path(&self, user_id: i64) -> Option<&str> {
        self.user_photo_path_waking(user_id, &crate::wake::UPDATES)
    }

    /// [`Self::user_photo_path`], poking `wake` for a claim the next pass
    /// will send: the view that claimed draws nothing new, so no other
    /// pass may come for the poll loop's whole rest. A claim it would not
    /// send stays quiet, or a list with a stuck download pokes every frame.
    pub(crate) fn user_photo_path_waking(&self, user_id: i64, wake: &Signal) -> Option<&str> {
        let file_id = self.users.get(&user_id)?.photo_small_file_id;
        self.claimed_avatar_path(file_id, wake)
    }

    /// The downloaded community userpic (`community.photo.small`),
    /// claimed for download when missing, as a user's avatar is.
    pub fn community_photo_path(&self, community_id: i64) -> Option<&str> {
        let file_id = self
            .groups
            .communities
            .get(&community_id)?
            .photo
            .as_ref()?
            .id
            .0;
        self.claimed_avatar_path(file_id, &crate::wake::UPDATES)
    }

    /// The local path of the avatar `file_id`, or a download claim for it
    /// that pokes `wake` when the next pass will send it.
    fn claimed_avatar_path(&self, file_id: i32, wake: &Signal) -> Option<&str> {
        let path = self
            .media
            .files
            .get(&file_id)
            .and_then(ParsedFile::usable_path);
        if path.is_none() && file_id != 0 {
            let claimed = self
                .media
                .avatar_claims
                .try_borrow_mut()
                .is_ok_and(|mut claims| claims.insert(file_id));
            if claimed && self.avatar_claim_sends(FileId(file_id)) {
                wake.poke();
            }
        }
        path
    }

    /// `should_download` alone still accepts a failed file, which no
    /// automatic download sends again.
    fn avatar_claim_sends(&self, file_id: FileId) -> bool {
        // Avatars are display chrome: "Download media automatically" is
        // about message media and never holds them back (tdesktop always
        // loads userpics).
        self.should_download(file_id) && !self.media.downloads.is_stalled_auto(file_id.0)
    }

    /// The claimed user avatars to send now; drains the claims.
    pub fn take_avatar_claims(&mut self) -> Vec<FileId> {
        let claims = std::mem::take(self.media.avatar_claims.get_mut());
        claims
            .into_iter()
            .map(FileId)
            .filter(|id| self.avatar_claim_sends(*id))
            .collect()
    }

    /// Parity slice: `chat.photo.small` file ids for every known chat that
    /// still needs a download — the driver's chat-list avatar hook. Like
    /// the history-thumb hook, this is deduped by `should_download`
    /// (in-flight + local), and the `small` variant is the cheap 160px
    /// thumbnail, so one pass over all chats stays cheap. Users' avatars
    /// are claimed by the views that show them (`user_photo_path`).
    pub fn chat_list_photo_file_ids(&self) -> Vec<FileId> {
        self.chats
            .values()
            .filter_map(|chat| chat.photo_file_id)
            .filter(|id| self.should_download(FileId(*id)))
            .map(FileId)
            .collect()
    }

    /// Avatar file ids that may need an automatic download now — the same
    /// answer as `chat_list_photo_file_ids`, but only for avatars whose
    /// owner or download state changed since the last call (plus one full
    /// pass after a new session or an auth change). Drains the due set.
    pub fn take_due_chat_list_photos(&mut self) -> Vec<FileId> {
        let due = match self.media.avatar_due.take() {
            AvatarDue::Everything => {
                let mut ids = self.chat_list_photo_file_ids();
                ids.sort_by_key(|id| id.0);
                ids.dedup();
                return ids;
            }
            AvatarDue::Some(due) => due,
        };
        due.into_iter()
            .filter(|id| self.media.avatar_file_refs.contains_key(id))
            .map(FileId)
            .filter(|id| self.should_download(*id))
            .collect()
    }

    /// A chat avatar changed from `old` to `new` (0 / `None` =
    /// no photo): keep `avatar_file_refs` and queue the new one.
    pub(crate) fn replace_avatar(&mut self, old: Option<i32>, new: Option<i32>) {
        let old = old.filter(|id| *id != 0);
        let new = new.filter(|id| *id != 0);
        if old == new {
            return;
        }
        if let Some(old) = old
            && let Some(refs) = self.media.avatar_file_refs.get_mut(&old)
        {
            *refs -= 1;
            if *refs == 0 {
                self.media.avatar_file_refs.remove(&old);
            }
        }
        if let Some(new) = new {
            *self.media.avatar_file_refs.entry(new).or_default() += 1;
            self.media.avatar_due.insert(new);
        }
    }

    /// A file's download state changed; queue it if it is an avatar.
    pub(crate) fn note_avatar_file_changed(&mut self, file_id: i32) {
        if self.media.avatar_file_refs.contains_key(&file_id) {
            self.media.avatar_due.insert(file_id);
        }
    }

    /// Parity slice: the discussion-group chat id for a channel's
    /// "Discuss" affordance — `supergroupFullInfo.linked_chat_id` (0 =
    /// none). Only meaningful for channels.
    pub fn discussion_chat_id(&self, chat_id: ChatId) -> Option<i64> {
        let supergroup_id = match self.chats.get(&chat_id.0)?.kind {
            ChatKind::Supergroup {
                supergroup_id,
                is_channel: true,
            } => supergroup_id,
            _ => return None,
        };
        let linked = self
            .groups
            .supergroup_full_infos
            .get(&supergroup_id)?
            .linked_chat_id;
        // Only offer Discuss when the linked chat is actually known —
        // unknown ids degrade poorly (no history, no title), so hide it.
        (linked != 0 && self.chats.contains_key(&linked)).then_some(linked)
    }
}

/// Below this window width the topic column takes the chat list's place.
pub const FORUM_COLUMN_COLLAPSE_BELOW: f32 = 1100.;

/// Layout of the forum topic list next to the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForumColumn {
    /// No forum column: the topics, if any, fill the conversation pane.
    Hidden,
    /// A second column between the chat list and the conversation.
    Beside,
    /// The chat list collapses and the topics take its place.
    Replacing,
}
