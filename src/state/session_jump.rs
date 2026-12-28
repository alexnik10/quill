//! Which view a jump to a message belongs in, and getting there (issue
//! 1689). A message of a forum or bot topic, a comment thread or a Saved
//! Messages sublist is shown by that view, not by the chat's own history.
//!
//! Telegram Desktop `MainWidget::showMessage`: a jump that names where it
//! came from (a reply header, the gallery's "Go To Message") stays in a view
//! that can show the message; one that does not (the media viewer, search,
//! links, notifications) opens the message's topic
//! (`SessionController::showTopic`), else the chat's history.
use super::*;
use crate::telegram::envelope::{MessageTopic, ParsedMessage};

/// A view of one chat's messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpView {
    /// The chat's own history.
    History,
    /// A forum or bot chat topic.
    Topic(i32),
    /// A comment / reply thread.
    Thread(i64),
    /// A Saved Messages sublist.
    Sublist(i64),
    /// A Saved Messages tag filter.
    Tagged,
}

/// Where a jump was asked from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpOrigin {
    /// A control of the open view: a reply header, the pinned bar, in-chat
    /// search, the date box, the corner buttons, the gallery.
    View,
    /// Anywhere else.
    Outside,
}

/// `Data::ForumTopic::kGeneralId`.
const GENERAL_TOPIC: i32 = 1;

/// The size of the page asked around a jump's target, and how much of it
/// is newer than the target (`getChatHistory` offset of the main history).
pub const JUMP_PAGE: i32 = 50;
pub const JUMP_OFFSET: i32 = -25;

impl Session {
    /// The view of `chat_id` in place.
    pub(crate) fn current_jump_view(&self, chat_id: ChatId) -> JumpView {
        if self.open_chat_id() != Some(chat_id) {
            return JumpView::History;
        }
        if let Some(thread) = self
            .thread_for_chat(chat_id)
            .filter(|thread| !matches!(thread.status, ThreadStatus::Failed(_)))
        {
            return JumpView::Thread(thread.thread_id);
        }
        if let Some(topic) = self.open_forum_topic() {
            return JumpView::Topic(topic);
        }
        if self.is_saved_messages(chat_id) {
            if self.threads.saved.tag_search.is_some() {
                return JumpView::Tagged;
            }
            if let Some(sublist) = self.threads.saved.sublist.as_ref() {
                return JumpView::Sublist(sublist.topic_id);
            }
        }
        JumpView::History
    }

    /// The unread messages of a topic, as its badge counts them.
    pub fn topic_unread(&self, chat_id: ChatId, topic: i32) -> i32 {
        self.threads
            .forum_topics
            .get(&chat_id.0)
            .and_then(|topics| topics.iter().find(|t| t.forum_topic_id == topic))
            .filter(|t| t.last_read_inbox_message_id > 0)
            .map_or(0, |t| t.unread_count)
    }

    /// The read position of a topic with unread messages.
    pub fn topic_unread_anchor(&self, chat_id: ChatId, topic: i32) -> Option<MessageId> {
        if self.topic_unread(chat_id, topic) <= 0 {
            return None;
        }
        self.threads
            .forum_topics
            .get(&chat_id.0)
            .and_then(|topics| topics.iter().find(|t| t.forum_topic_id == topic))
            .map(|t| MessageId(t.last_read_inbox_message_id))
    }

    /// The forum topic the corner buttons count and walk: the open one.
    pub fn corner_topic(&self, chat_id: ChatId) -> Option<i32> {
        match self.current_jump_view(chat_id) {
            JumpView::Topic(topic) => Some(topic),
            _ => None,
        }
    }

    /// Unread mentions, reactions and poll votes of what the view shows:
    /// the open topic's, none in a comment thread, else the chat's.
    pub fn corner_counts(&self, chat_id: ChatId) -> (i32, i32, i32) {
        match self.current_jump_view(chat_id) {
            JumpView::Topic(topic) => self
                .threads
                .forum_topics
                .get(&chat_id.0)
                .and_then(|topics| topics.iter().find(|t| t.forum_topic_id == topic))
                .map_or((0, 0, 0), |t| {
                    (
                        t.unread_mention_count,
                        t.unread_reaction_count,
                        t.unread_poll_vote_count,
                    )
                }),
            JumpView::Thread(_) => (0, 0, 0),
            _ => self.chats.get(&chat_id.0).map_or((0, 0, 0), |chat| {
                (
                    chat.unread_mention_count,
                    chat.unread_reaction_count,
                    chat.unread_poll_vote_count,
                )
            }),
        }
    }

    /// Whether the chat's own history is what a view with no topic draws: a
    /// forum viewed as topics, without tabs, draws its topic list instead.
    fn history_drawn(&self, chat_id: ChatId) -> bool {
        let forum = self
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.is_forum_chat());
        !forum || !self.chat_views_as_topics(chat_id) || self.subsection_tabs_used_for(chat_id)
    }

    /// The loaded rows of `view`.
    fn jump_rows(&self, chat_id: ChatId, view: JumpView) -> Option<&HistoryMessages> {
        match view {
            JumpView::History => self.histories.get(&chat_id.0).map(|h| &h.messages),
            JumpView::Topic(topic) => self
                .threads
                .topic_histories
                .get(&(chat_id.0, topic))
                .map(|h| &h.messages),
            JumpView::Thread(id) => self
                .thread_for_chat(chat_id)
                .filter(|thread| thread.thread_id == id)
                .map(|thread| &thread.history.messages),
            JumpView::Sublist(topic) => self
                .threads
                .saved
                .sublist
                .as_ref()
                .filter(|sublist| sublist.topic_id == topic)
                .map(|sublist| &sublist.history.messages),
            JumpView::Tagged => self
                .threads
                .saved
                .tag_search
                .as_ref()
                .map(|search| &search.history.messages),
        }
    }

    fn view_holds(&self, chat_id: ChatId, view: JumpView, id: MessageId) -> bool {
        self.jump_rows(chat_id, view)
            .is_some_and(|rows| rows.get(&id.0).is_some())
    }

    /// The topic of `id` as far as anything loaded says: `None` when
    /// nothing loaded is that message, `Some(None)` when it is in no topic.
    fn known_message_topic(&self, chat_id: ChatId, id: MessageId) -> Option<Option<MessageTopic>> {
        if let Some(message) = self.loaded_message(chat_id, id) {
            return Some(message.extras.topic);
        }
        if let Some(message) = self
            .threads
            .topic_histories
            .iter()
            .filter(|((chat, _), _)| *chat == chat_id.0)
            .find_map(|(_, history)| history.messages.get(&id.0))
        {
            return Some(message.extras.topic);
        }
        self.search
            .chat_search
            .hits()
            .iter()
            .find(|hit| hit.chat_id == chat_id && hit.message_id == id)
            .map(|hit| hit.extras.topic)
    }

    /// The view that shows `id`, or `None` when its topic has to be asked.
    fn jump_route(
        &self,
        chat_id: ChatId,
        id: MessageId,
        origin: JumpOrigin,
        topic: Option<Option<MessageTopic>>,
    ) -> Option<JumpView> {
        let current = self.current_jump_view(chat_id);
        let in_history = current == JumpView::History && self.history_drawn(chat_id);
        if origin == JumpOrigin::View {
            if self.view_holds(chat_id, current, id) && (current != JumpView::History || in_history)
            {
                return Some(current);
            }
            match (current, topic) {
                (JumpView::Thread(a), Some(Some(MessageTopic::Thread(b)))) if a == b => {
                    return Some(current);
                }
                (JumpView::Topic(a), Some(Some(MessageTopic::Forum(b)))) if a == b => {
                    return Some(current);
                }
                (JumpView::Sublist(a), Some(Some(MessageTopic::SavedMessages(b)))) if a == b => {
                    return Some(current);
                }
                _ => {}
            }
            if in_history {
                return Some(JumpView::History);
            }
        }
        if !self.chat_has_topics(chat_id) {
            // Only a thread or sublist has to be asked whether the message
            // is its own before it is left.
            let layered = matches!(current, JumpView::Thread(_) | JumpView::Sublist(_));
            if origin == JumpOrigin::View && layered && topic.is_none() {
                return None;
            }
            return Some(JumpView::History);
        }
        match topic? {
            Some(MessageTopic::Forum(topic)) => Some(JumpView::Topic(topic)),
            // TDLib names General for a forum's other messages
            // (`MessageTopic.cpp`); Telegram Desktop reads a missing one as
            // General too.
            _ if self
                .chats
                .get(&chat_id.0)
                .is_some_and(|chat| chat.is_forum_chat()) =>
            {
                Some(JumpView::Topic(GENERAL_TOPIC))
            }
            _ => Some(JumpView::History),
        }
    }

    /// Whether a jump to the search hit `id` would stay in what is on
    /// screen. Results arriving may scroll there; only a click on a result
    /// or the up and down buttons may change the topic, thread or list.
    pub(crate) fn chat_search_hit_on_screen(&self, id: MessageId) -> bool {
        let Some(chat_id) = self.search.chat_search.chat_id() else {
            return false;
        };
        if self.open_chat_id() != Some(chat_id) || self.chat_search_left_its_topic() {
            return false;
        }
        let current = self.current_jump_view(chat_id);
        let topic = self.known_message_topic(chat_id, id);
        self.jump_route(chat_id, id, JumpOrigin::View, topic) == Some(current)
            && (current != JumpView::History || self.history_drawn(chat_id))
    }

    /// Start a jump to `message_id` of the open chat.
    pub fn begin_jump_from(
        &mut self,
        message_id: MessageId,
        origin: JumpOrigin,
    ) -> ChatSearchJumpNeed {
        self.begin_jump(message_id, JumpLanding::Message, origin)
    }

    pub(crate) fn begin_jump(
        &mut self,
        message_id: MessageId,
        then: JumpLanding,
        origin: JumpOrigin,
    ) -> ChatSearchJumpNeed {
        self.search.chat_search.jump_serial += 1;
        let Some(chat_id) = self.search.chat_search.chat_id().or(self.open_chat_id()) else {
            self.search.chat_search.jump = ChatSearchJump::Missing { message_id };
            return ChatSearchJumpNeed::Missing;
        };
        self.search.chat_search.select_message(message_id);
        let from = self.current_jump_view(chat_id);
        // A date picked in a topic, a thread or a sublist is a date of it.
        let route = match (from, then) {
            (
                JumpView::Topic(_) | JumpView::Thread(_) | JumpView::Sublist(_),
                JumpLanding::Date { .. },
            ) => Some(from),
            _ => self.jump_route(
                chat_id,
                message_id,
                origin,
                self.known_message_topic(chat_id, message_id),
            ),
        };
        match route {
            Some(to) if to == from && (to != JumpView::History || self.history_drawn(chat_id)) => {
                self.jump_in(chat_id, message_id, to, then)
            }
            Some(to) => {
                self.search.chat_search.jump = ChatSearchJump::Move {
                    message_id,
                    from,
                    to,
                    then,
                };
                ChatSearchJumpNeed::Move
            }
            None => {
                let request = self.request(
                    RequestPurpose::Messages(MessagesPurpose::LocateJump),
                    Some(chat_id),
                );
                self.search.chat_search.jump = ChatSearchJump::Locating {
                    request,
                    message_id,
                    from,
                    then,
                };
                ChatSearchJumpNeed::Locate { request, chat_id }
            }
        }
    }

    /// Jump within `view`, which is the one in place.
    fn jump_in(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        view: JumpView,
        then: JumpLanding,
    ) -> ChatSearchJumpNeed {
        let gone = match view {
            JumpView::History => self
                .histories
                .get(&chat_id.0)
                .is_some_and(|history| history.is_tombstone(message_id)),
            JumpView::Topic(topic) => self
                .threads
                .topic_histories
                .get(&(chat_id.0, topic))
                .is_some_and(|history| history.tombstones.contains(&message_id.0)),
            _ => false,
        };
        if gone {
            return self.jump_missing(message_id);
        }
        if let Some(landed) = self.sublist_date_landing(view, message_id, then) {
            return self.land_on(landed);
        }
        if self.view_holds(chat_id, view, message_id) {
            self.search.chat_search.jump = ChatSearchJump::Ready { message_id };
            return ChatSearchJumpNeed::AlreadyReady;
        }
        // A topic or thread keeps its rows until the page lands, which then
        // replaces them. The chat's own history clears first, as it always
        // has: its page handling and Retry row depend on that.
        let (request, need) = match view {
            JumpView::History => {
                self.reset_history_window(chat_id);
                let request = self.request_history_around(chat_id, message_id);
                (request, ChatSearchJumpNeed::LoadAround { request, chat_id })
            }
            JumpView::Topic(topic) => {
                let request = self.request_for_topic(
                    RequestPurpose::Threads(ThreadsPurpose::GetViewAround),
                    Some(chat_id),
                    topic,
                );
                (
                    request,
                    ChatSearchJumpNeed::LoadTopic {
                        request,
                        chat_id,
                        topic,
                    },
                )
            }
            JumpView::Thread(_) => {
                let Some(thread) = self.threads.thread.as_ref() else {
                    return self.jump_missing(message_id);
                };
                let (origin_chat_id, origin_message_id) =
                    (thread.origin_chat_id, thread.origin_message_id);
                let (chat, root) = thread.history_target();
                let request = self.request(
                    RequestPurpose::Threads(ThreadsPurpose::GetThreadAround {
                        message_id: origin_message_id.0,
                    }),
                    Some(origin_chat_id),
                );
                (
                    request,
                    ChatSearchJumpNeed::LoadThread {
                        request,
                        chat_id: chat,
                        message_id: root,
                    },
                )
            }
            JumpView::Sublist(topic_id) => {
                let Some(sublist) = self.threads.saved.sublist.as_ref() else {
                    return self.jump_missing(message_id);
                };
                // Sublists page from the newest only: seek older pages
                // until the target is in or has been passed.
                let passed = sublist
                    .history
                    .messages
                    .keys()
                    .next()
                    .is_some_and(|oldest| *oldest <= message_id.0);
                let from = sublist.history.next_from_message_id;
                match sublist.history.older {
                    // The page already out may hold it.
                    OlderEnd::Asking(request) => (request, ChatSearchJumpNeed::Move),
                    _ if passed || sublist.history.older == OlderEnd::Complete => {
                        return self.jump_missing(message_id);
                    }
                    _ => {
                        let request = self.request(
                            RequestPurpose::GetSavedMessagesTopicHistory { topic_id },
                            None,
                        );
                        if let Some(sublist) = self.threads.saved.sublist.as_mut() {
                            sublist.history.reopen_older();
                            sublist.history.ask_older(request);
                        }
                        (
                            request,
                            ChatSearchJumpNeed::SeekSublist {
                                request,
                                topic_id,
                                from,
                            },
                        )
                    }
                }
            }
            JumpView::Tagged => return self.jump_missing(message_id),
        };
        self.search.chat_search.jump = ChatSearchJump::Loading {
            request,
            message_id,
            then,
        };
        need
    }

    /// Where a date picked in a sublist lands. `getChatMessageByDate`
    /// knows no topic, so `found` is often another's: once the loaded rows
    /// reach back past it, that is the sublist's next message, else its
    /// newest.
    fn sublist_date_landing(
        &self,
        view: JumpView,
        found: MessageId,
        then: JumpLanding,
    ) -> Option<MessageId> {
        let (JumpView::Sublist(topic), JumpLanding::Date { .. }) = (view, then) else {
            return None;
        };
        let sublist = self.threads.saved.sublist.as_ref()?;
        if sublist.topic_id != topic {
            return None;
        }
        let history = &sublist.history;
        let reached = history
            .messages
            .keys()
            .next()
            .is_some_and(|oldest| *oldest <= found.0)
            || history.older == OlderEnd::Complete;
        if !reached {
            return None;
        }
        history
            .messages
            .range(found.0.saturating_add(1)..)
            .next()
            .map(|(id, _)| *id)
            .or_else(|| history.messages.keys().next_back().copied())
            .map(MessageId)
    }

    fn land_on(&mut self, message_id: MessageId) -> ChatSearchJumpNeed {
        self.search.chat_search.jump = ChatSearchJump::Ready { message_id };
        self.search.chat_search.jump_serial += 1;
        ChatSearchJumpNeed::AlreadyReady
    }

    fn jump_missing(&mut self, message_id: MessageId) -> ChatSearchJumpNeed {
        self.search.chat_search.jump = ChatSearchJump::Missing { message_id };
        ChatSearchJumpNeed::Missing
    }

    /// Whether the view has to move for the jump in the making: the UI saves
    /// the composer's draft first, then calls [`Self::move_to_jump`].
    pub fn jump_move(&self) -> Option<(JumpView, JumpView)> {
        match self.search.chat_search.jump {
            ChatSearchJump::Move { from, to, .. } => Some((from, to)),
            _ => None,
        }
    }

    /// Bring the view to where the jump's message is, and jump there. A jump
    /// whose view the person has left meanwhile is dropped.
    pub fn move_to_jump(&mut self) -> ChatSearchJumpNeed {
        let ChatSearchJump::Move {
            message_id,
            from,
            to,
            then,
        } = self.search.chat_search.jump
        else {
            return ChatSearchJumpNeed::Missing;
        };
        let Some(chat_id) = self.search.chat_search.chat_id().or(self.open_chat_id()) else {
            return self.jump_missing(message_id);
        };
        if self.current_jump_view(chat_id) != from {
            self.search.chat_search.jump = ChatSearchJump::None;
            return ChatSearchJumpNeed::Missing;
        }
        if to != from {
            self.switch_jump_view(chat_id, to);
            // The landing is new to the view it now shows.
            self.search.chat_search.jump_serial += 1;
        }
        self.jump_in(chat_id, message_id, to, then)
    }

    /// The down button is a newer wish than a jump still on its way, or one
    /// this window is still looking up ("@", a reaction, a date).
    pub fn cancel_jump(&mut self) {
        self.search.chat_search.jump = ChatSearchJump::None;
        let window = self.view_in_place();
        self.search.jump_lookups.cancel(window);
    }

    fn switch_jump_view(&mut self, chat_id: ChatId, to: JumpView) {
        if !matches!(to, JumpView::Thread(_)) && self.thread_for_chat(chat_id).is_some() {
            self.close_thread();
        }
        if matches!(to, JumpView::History | JumpView::Topic(_)) && self.is_saved_messages(chat_id) {
            self.close_saved_sublist();
        }
        match to {
            JumpView::Topic(topic) => {
                if self.open_forum_topic() != Some(topic) {
                    self.select_topic(chat_id, topic);
                }
            }
            JumpView::History => {
                if self.open_forum_topic().is_some() {
                    self.deselect_topic();
                }
            }
            JumpView::Thread(_) | JumpView::Sublist(_) | JumpView::Tagged => {}
        }
    }

    /// `getMessage` answered where the jump's target is.
    pub(crate) fn accept_located_jump(
        &mut self,
        message: &ParsedMessage,
        pending: &PendingRequest,
    ) {
        let ChatSearchJump::Locating {
            request,
            message_id,
            from,
            then,
        } = self.search.chat_search.jump
        else {
            return;
        };
        if request != pending.id {
            return;
        }
        let chat_id = message.chat_id;
        if self.current_jump_view(chat_id) != from {
            self.search.chat_search.jump = ChatSearchJump::None;
            return;
        }
        let to = self
            .jump_route(
                chat_id,
                message_id,
                JumpOrigin::Outside,
                Some(message.extras.topic),
            )
            .unwrap_or(JumpView::History);
        // Inside a view that owns the message, stay in it.
        let own = matches!(
            (from, message.extras.topic),
            (JumpView::Thread(a), Some(MessageTopic::Thread(b))) if a == b
        ) || matches!(
            (from, message.extras.topic),
            (JumpView::Sublist(a), Some(MessageTopic::SavedMessages(b))) if a == b
        );
        self.search.chat_search.jump = ChatSearchJump::Move {
            message_id,
            from,
            to: if own { from } else { to },
            then,
        };
    }

    /// `getMessage` or the page around a jump's target failed or was lost.
    pub(crate) fn fail_jump_request(&mut self, request: RequestId) {
        match self.search.chat_search.jump {
            ChatSearchJump::Locating {
                request: asked,
                message_id,
                ..
            }
            | ChatSearchJump::Loading {
                request: asked,
                message_id,
                ..
            } if asked == request => {
                self.search.chat_search.jump = ChatSearchJump::Missing { message_id };
            }
            _ => {}
        }
    }

    /// The page around a jump's target in a topic or thread: it replaces the
    /// view's window when it holds the target. A view with no rows takes the
    /// page it asked for even once that jump is overtaken or cancelled.
    pub(crate) fn apply_view_around(
        &mut self,
        messages: Vec<ParsedMessage>,
        pending: &PendingRequest,
    ) {
        let waiting = match self.search.chat_search.jump {
            ChatSearchJump::Loading {
                request,
                message_id,
                then,
            } if request == pending.id => Some((message_id, then)),
            _ => None,
        };
        let Some((chat_id, view)) = self.view_asked_for(pending) else {
            // The topic or thread the page was asked for is not shown.
            if waiting.is_some() {
                self.search.chat_search.jump = ChatSearchJump::None;
            }
            return;
        };
        if waiting.is_none() && !self.view_is_empty(chat_id, view) {
            return;
        }
        for message in &messages {
            self.remember_message_files(&message.files);
            self.index_poll_parsed(message);
        }
        let mut ids: Vec<i64> = messages.iter().map(|m| m.id.0).collect();
        ids.sort_unstable();
        let target = waiting.and_then(|(message_id, then)| match then {
            JumpLanding::Date { .. } => ids
                .iter()
                .find(|id| **id > message_id.0)
                .or(ids.last())
                .copied(),
            JumpLanding::Message => ids.contains(&message_id.0).then_some(message_id.0),
        });
        if let Some((message_id, _)) = waiting
            && target.is_none()
        {
            self.search.chat_search.jump = ChatSearchJump::Missing { message_id };
            if !self.view_is_empty(chat_id, view) {
                return;
            }
        }
        let older_than = ids.iter().copied().find(|id| *id > 0);
        // The page is used from here on.
        for message in &messages {
            self.note_unread_reactions(message);
        }
        let rows: Vec<HistoryMessage> = messages
            .into_iter()
            .map(|message| history_message(message, false))
            .collect();
        let history = match view {
            JumpView::Topic(topic) => {
                // Pages of the window being replaced would land across a gap.
                self.drop_topic_page_requests(
                    chat_id,
                    topic,
                    &[WindowEnd::Oldest, WindowEnd::Newest],
                );
                let history = self.topic_history_entry(chat_id, topic);
                history.reset_window();
                Some(history)
            }
            _ => {
                self.drop_thread_newer_requests();
                self.threads.thread.as_mut().map(|thread| {
                    thread.reset_window();
                    // The page is here: nothing else has to be asked.
                    thread.status = ThreadStatus::Ready;
                    &mut thread.history
                })
            }
        };
        let Some(history) = history else {
            return;
        };
        for row in rows {
            history.messages.insert(row.id.0, row);
        }
        if let Some(oldest) = older_than {
            history.next_from_message_id = MessageId(oldest);
        }
        // Where the newest message is stays unknown: newer pages are asked
        // until one brings nothing.
        history.latest_seen = 0;
        history.newer_exists(true);
        history.total_count = history.total_count.max(history.messages.len() as i32);
        if let Some(target) = target {
            self.search.chat_search.jump = ChatSearchJump::Ready {
                message_id: MessageId(target),
            };
        }
    }

    /// The topic or thread `pending` asked a page of, if the view in place
    /// still shows it.
    fn view_asked_for(&self, pending: &PendingRequest) -> Option<(ChatId, JumpView)> {
        match pending.purpose {
            RequestPurpose::Threads(ThreadsPurpose::GetViewAround) => {
                let chat_id = pending.chat_id?;
                let topic = pending.forum_topic_id()?;
                (self.current_jump_view(chat_id) == JumpView::Topic(topic))
                    .then_some((chat_id, JumpView::Topic(topic)))
            }
            RequestPurpose::Threads(ThreadsPurpose::GetThreadAround { message_id }) => {
                let thread = self.threads.thread.as_ref().filter(|thread| {
                    thread.origin_message_id.0 == message_id
                        && Some(thread.origin_chat_id) == pending.chat_id
                })?;
                let view = JumpView::Thread(thread.thread_id);
                (self.current_jump_view(thread.chat_id) == view).then_some((thread.chat_id, view))
            }
            _ => None,
        }
    }

    /// Whether `view` holds no server message; local sends stay through a
    /// window reset and do not fill one.
    fn view_is_empty(&self, chat_id: ChatId, view: JumpView) -> bool {
        self.jump_rows(chat_id, view)
            .is_none_or(|rows| rows.values().all(super::history_trim::is_local))
    }

    /// A page around a jump's target failed or was lost: a topic it leaves
    /// with no rows offers Retry, unless its own jump reports the miss (and
    /// then loads the latest page).
    pub(crate) fn fail_view_around(&mut self, pending: &PendingRequest) {
        let waiting = matches!(
            self.search.chat_search.jump,
            ChatSearchJump::Loading { request, .. } if request == pending.id
        );
        if !waiting
            && let Some((chat_id, view @ JumpView::Topic(topic))) = self.view_asked_for(pending)
            && self.view_is_empty(chat_id, view)
        {
            self.topic_history_entry(chat_id, topic).fail_older();
        }
        self.fail_jump_request(pending.id);
    }

    fn drop_thread_newer_requests(&mut self) {
        let Some(thread) = self.threads.thread.as_ref() else {
            return;
        };
        let (chat_id, message_id) = (thread.origin_chat_id, thread.origin_message_id.0);
        let purpose =
            RequestPurpose::Threads(ThreadsPurpose::GetMessageThreadHistoryNewer { message_id });
        for id in self.requests.ids_for_chat(&[purpose], chat_id) {
            drop(self.requests.take(id));
        }
    }

    /// An older sublist page landed while a jump was seeking in it.
    pub(crate) fn advance_sublist_seek(&mut self, request: RequestId, topic_id: i64) {
        let ChatSearchJump::Loading {
            request: asked,
            message_id,
            then,
        } = self.search.chat_search.jump
        else {
            return;
        };
        if asked != request {
            return;
        }
        let open = self.threads.saved.sublist.as_ref();
        if open.is_none_or(|sublist| sublist.topic_id != topic_id) {
            // The sublist was left: the jump into it is over.
            self.search.chat_search.jump = ChatSearchJump::None;
            return;
        }
        let view = JumpView::Sublist(topic_id);
        if let Some(landed) = self.sublist_date_landing(view, message_id, then) {
            self.land_on(landed);
            return;
        }
        let Some(sublist) = self.threads.saved.sublist.as_ref() else {
            return;
        };
        self.search.chat_search.jump = if sublist.history.messages.get(&message_id.0).is_some() {
            ChatSearchJump::Ready { message_id }
        } else {
            // The next step asks for the next page, or gives up.
            ChatSearchJump::Move {
                message_id,
                from: view,
                to: view,
                then,
            }
        };
    }

    /// The request a jump waits on, for a history that has rows anyway (a
    /// message arrived meanwhile): no page of those rows failed.
    pub(crate) fn jump_failed_over_rows(&self, pending: &PendingRequest) -> bool {
        matches!(
            self.search.chat_search.jump,
            ChatSearchJump::Loading { request, .. } if request == pending.id
        ) && pending.chat_id.is_some_and(|chat| {
            self.histories
                .get(&chat.0)
                .is_some_and(|history| history.messages.keys().next().is_some())
        })
    }

    /// The jump found nothing, once: the UI says so.
    pub fn take_missing_jump(&mut self) -> bool {
        let missing = matches!(self.search.chat_search.jump, ChatSearchJump::Missing { .. });
        if missing {
            self.search.chat_search.jump = ChatSearchJump::None;
        }
        missing
    }
}
