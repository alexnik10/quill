//! Connect driver: shared media, in-chat search, the history calendar and message jumps.
use super::*;
use crate::state::ChatSearchCursor;
use crate::state::{JUMP_OFFSET, JUMP_PAGE, JumpOrigin};
use crate::telegram::requests::{
    get_forum_topic_history, get_message, get_message_thread_history,
    get_saved_messages_topic_history, search_secret_messages,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// tdesktop `searchInChat` when history is focused (`Command::Search` / Ctrl+F).
    pub fn open_chat_search(&mut self) -> Result<bool, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        Ok(self.session.open_chat_search())
    }

    pub fn close_chat_search(&mut self) {
        self.clear_chat_search_debounce();
        self.session.close_chat_search();
    }

    /// Slice media-shared-gallery: open the gallery for the open chat and
    /// fetch the active tab's first page. Returns `false` when there is no
    /// open chat to gallery-ize.
    pub fn open_shared_media(&mut self) -> Result<bool, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            if !self.chats_path_active() {
                return Err(ConnectSendError::InvalidRequest);
            }
            return Ok(false);
        };
        let initial = self.session.main_profile_gallery_tab(chat_id);
        self.open_shared_media_on(initial)
    }

    /// Open the shared-media gallery directly on `initial` (e.g. Photos or
    /// Videos from the chat info media list) without first fetching another
    /// tab's page.
    pub fn open_shared_media_on(
        &mut self,
        initial: SharedMediaTab,
    ) -> Result<bool, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(chat_id) = self.session.open_chat_id() else {
            return Ok(false);
        };
        let topic = self.session.view_media_scope(chat_id);
        self.open_gallery(chat_id, topic, initial)
    }

    /// The gallery a media row of the info panel opens: the panel's own
    /// chat and topic.
    pub fn open_panel_media(&mut self, initial: SharedMediaTab) -> Result<bool, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(chat_id) = self.session.panel_chat() else {
            return Ok(false);
        };
        let topic = self.session.media_scope(chat_id);
        self.open_gallery(chat_id, topic, initial)
    }

    fn open_gallery(
        &mut self,
        chat_id: ChatId,
        topic: TopicId,
        initial: SharedMediaTab,
    ) -> Result<bool, ConnectSendError> {
        // Reopening the gallery for the same chat keeps the already-fetched
        // tabs (`SharedMediaState::open_for`); only a fresh open fetches the
        // profile counts/tabs, and `select_tab_dropping_search` fetches `tab`
        // when it is not cached yet.
        let reopening = self.session.media.shared_media.chat_id() == Some(chat_id)
            && self.session.media.shared_media.topic == topic;
        let (tab, needs_fetch) = if reopening {
            let needs_fetch = self
                .session
                .media
                .shared_media
                .select_tab_dropping_search(initial);
            (initial, needs_fetch)
        } else {
            let (tab, _) = self
                .session
                .media
                .shared_media
                .open_scoped(chat_id, topic, initial);
            (tab, true)
        };
        if needs_fetch {
            self.fetch_shared_media(tab)?;
        }
        // The tab bar goes by the counts of the list it is over. Stories,
        // gifts and the like are the chat's own: a topic has none.
        if !reopening {
            if topic == TopicId::None {
                self.fetch_profile_tabs()?;
            } else {
                self.fetch_gallery_counts(chat_id, topic)?;
            }
        }
        Ok(true)
    }

    pub fn close_shared_media(&mut self) {
        self.session.media.shared_media.close();
    }

    /// Slice media-shared-gallery: switch tabs; fetch only tabs that were
    /// never fetched (each tab caches its first page).
    pub fn select_shared_media_tab(&mut self, tab: SharedMediaTab) -> Result<(), ConnectSendError> {
        if self
            .session
            .media
            .shared_media
            .select_tab_dropping_search(tab)
        {
            self.fetch_shared_media(tab)?;
        }
        Ok(())
    }

    /// Slice media-shared-gallery: one `searchChatMessages` page with the
    /// tab's `searchMessagesFilter*` filter (`schema/td_api.tl:11864`).
    pub fn fetch_shared_media(&mut self, tab: SharedMediaTab) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(filter) = tab.filter_constructor() else {
            return self.fetch_profile_tab(tab, false);
        };
        let Some(chat_id) = self.session.media.shared_media.chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let query = self.shared_media_query(tab);
        let topic = self.session.media.shared_media.topic;
        let extra = self
            .session
            .request(RequestPurpose::GetSharedMedia { tab }, Some(chat_id));
        self.session.media.shared_media.begin_fetch(tab, extra);
        let filter = search_messages_filter_json(filter);
        match self.sender.send_json(&search_chat_messages(
            extra,
            chat_id,
            &topic,
            &query,
            MessageId(0),
            0,
            SHARED_MEDIA_PAGE_SIZE,
            Some(filter),
        )) {
            Ok(()) => Ok(()),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.media.shared_media.fail(
                    chat_id,
                    tab,
                    extra,
                    "Could not send the shared-media request.".to_string(),
                );
                Err(err)
            }
        }
    }

    /// The media viewer paged toward the end of a gallery tab: fetch the
    /// next older `searchChatMessages` page (tdesktop loads more of
    /// `SharedMediaWithLastSlice` as the viewer nears an edge). A no-op
    /// when the list is complete or a page is already in flight.
    pub fn fetch_more_shared_media(&mut self, tab: SharedMediaTab) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(filter) = tab.filter_constructor() else {
            return self.fetch_profile_tab(tab, true);
        };
        let Some(chat_id) = self.session.media.shared_media.chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let Some(from_message_id) = self.session.media.shared_media.more_from(tab) else {
            return Ok(());
        };
        let query = self.shared_media_query(tab);
        let topic = self.session.media.shared_media.topic;
        let extra = self.session.request(
            RequestPurpose::Media(MediaPurpose::GetSharedMediaMore { tab }),
            Some(chat_id),
        );
        self.session.media.shared_media.begin_fetch_more(tab, extra);
        let filter = search_messages_filter_json(filter);
        match self.sender.send_json(&search_chat_messages(
            extra,
            chat_id,
            &topic,
            &query,
            from_message_id,
            0,
            SHARED_MEDIA_PAGE_SIZE,
            Some(filter),
        )) {
            Ok(()) => Ok(()),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.media.shared_media.fail_more(
                    chat_id,
                    tab,
                    extra,
                    crate::lang::tr(crate::lang::keys::Q_MEDIA_COULD_NOT_LOAD_MORE_MEDIA)
                        .to_string(),
                );
                Err(err)
            }
        }
    }

    /// Slice media-shared-gallery: gallery row click — close the gallery and
    /// jump to the message with the same history-around pipeline in-chat
    /// search jumps use (`jump_to_replied_message` does the same).
    pub fn jump_to_shared_media_item(
        &mut self,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.session.media.shared_media.close();
        // The gallery's "Go To Message" keeps a list that can show the
        // message (tdesktop `JumpToMessageClickHandler` names an origin, so
        // `MainWidget::showMessage` stays in the shown history or topic):
        // a forum read as one list stays one list.
        self.jump_to_chat_search_message(message_id)
    }

    /// Empty query: clear immediately (tdesktop ComposeSearch skips empty).
    /// Non-empty: debounce `AutoSearchTimeout` (900 ms), then `searchChatMessages`.
    pub fn set_chat_search_query(
        &mut self,
        query: &str,
    ) -> Result<ChatSearchQueryOutcome, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.search.chat_search.is_open() && !self.session.open_chat_search() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let trimmed = query.trim();
        if trimmed.is_empty() && self.session.search.chat_search.has_criteria() {
            // A chosen sender or media tab keeps the search going without
            // text (tdesktop lists the member's messages on their own).
            self.clear_chat_search_debounce();
            let state = &self.session.search.chat_search;
            if state.query().is_empty()
                && matches!(
                    state.status(),
                    SearchStateView::Searching
                        | SearchStateView::Ready
                        | SearchStateView::Empty
                        | SearchStateView::Failed
                )
            {
                return Ok(ChatSearchQueryOutcome::Unchanged);
            }
            return self.restart_chat_search("");
        }
        if trimmed.is_empty() {
            self.clear_chat_search_debounce();
            if self.session.search.chat_search.query().is_empty()
                && matches!(
                    self.session.search.chat_search.status(),
                    SearchStateView::Idle | SearchStateView::Closed
                )
            {
                return Ok(ChatSearchQueryOutcome::Unchanged);
            }
            self.session.search.chat_search.clear_query();
            return Ok(ChatSearchQueryOutcome::Unchanged);
        }
        if self
            .session
            .search
            .chat_search
            .typed
            .armed()
            .is_some_and(|q| q == trimmed)
            && self.session.search.chat_search.query() == trimmed
        {
            return Ok(ChatSearchQueryOutcome::Unchanged);
        }
        if self.session.search.chat_search.typed.is_idle()
            && self.session.search.chat_search.query() == trimmed
            && matches!(
                self.session.search.chat_search.status(),
                SearchStateView::Searching
                    | SearchStateView::Ready
                    | SearchStateView::Empty
                    | SearchStateView::Failed
            )
        {
            return Ok(ChatSearchQueryOutcome::Unchanged);
        }
        self.session.search.chat_search.begin_query(trimmed);
        let token = self
            .session
            .search
            .chat_search
            .typed
            .arm(trimmed.to_string());
        Ok(ChatSearchQueryOutcome::Debounced { token })
    }

    /// Re-run the search at once with the current sender / media criteria.
    fn restart_chat_search(
        &mut self,
        query: &str,
    ) -> Result<ChatSearchQueryOutcome, ConnectSendError> {
        self.clear_chat_search_debounce();
        self.session.search.chat_search.begin_query(query);
        Ok(match self.send_chat_search(query)? {
            Some(flight) => ChatSearchQueryOutcome::Sent(flight),
            None => ChatSearchQueryOutcome::Unchanged,
        })
    }

    /// Choose (or clear with `None`) the "From:" member; the search reruns.
    pub fn set_chat_search_sender(
        &mut self,
        sender: Option<MessageSender>,
    ) -> Result<ChatSearchQueryOutcome, ConnectSendError> {
        if !self.chats_path_active() || !self.session.search.chat_search.is_open() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.search.chat_search.set_sender(sender);
        self.session.close_from_picker();
        let query = self.session.search.chat_search.query().to_owned();
        if query.is_empty() && !self.session.search.chat_search.has_criteria() {
            self.clear_chat_search_debounce();
            self.session.search.chat_search.clear_query();
            return Ok(ChatSearchQueryOutcome::Unchanged);
        }
        self.restart_chat_search(&query)
    }

    /// Pick the media tab of the in-chat search; the search reruns.
    pub fn set_chat_search_media(
        &mut self,
        media: SearchMediaKind,
    ) -> Result<ChatSearchQueryOutcome, ConnectSendError> {
        if !self.chats_path_active() || !self.session.search.chat_search.is_open() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.search.chat_search.set_media(media);
        let query = self.session.search.chat_search.query().to_owned();
        if query.is_empty() && !self.session.search.chat_search.has_criteria() {
            self.clear_chat_search_debounce();
            self.session.search.chat_search.clear_query();
            return Ok(ChatSearchQueryOutcome::Unchanged);
        }
        self.restart_chat_search(&query)
    }

    /// Open the "From:" picker and list the group's members.
    pub fn open_chat_search_from_picker(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || !self.session.chat_search_can_pick_sender() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.open_from_picker();
        self.search_from_members("")
    }

    /// `searchChatMembers` for the picker's field text (empty = everyone).
    pub fn search_from_members(
        &mut self,
        query: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self
            .session
            .search
            .chat_search
            .chat_id()
            .or(self.session.open_chat_id())
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let Some(picker) = self.session.search.chat_search.from_picker() else {
            return Ok(None);
        };
        // Asked for this text already: the answer is in flight or in.
        if picker.query == query && !picker.members.can_ask() {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::SearchFromMembers, Some(chat_id));
        if let Some(picker) = self
            .session
            .search
            .chat_search
            .open_mut()
            .and_then(|open| open.from_picker.as_mut())
        {
            picker.query = query.to_string();
            picker.members.begin_with(extra);
        }
        match self.sender.send_json(&search_chat_members(
            extra,
            chat_id,
            query,
            FROM_MEMBERS_LIMIT,
        )) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                if let Some(picker) = self
                    .session
                    .search
                    .chat_search
                    .open_mut()
                    .and_then(|open| open.from_picker.as_mut())
                {
                    picker.members.failed(Some(extra), "not sent", false);
                }
                Err(err)
            }
        }
    }

    /// Fetch the next older page of hits (the first page holds
    /// [`CHAT_SEARCH_LIMIT`]; "N of M" counts the server's total). Also the
    /// Retry of a page that failed.
    pub fn load_more_chat_search(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(None);
        }
        let Some(cursor) = self.session.search.chat_search.page_to_ask() else {
            return Ok(None);
        };
        let Some(chat_id) = self
            .session
            .search
            .chat_search
            .chat_id()
            .or(self.session.open_chat_id())
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let state = &self.session.search.chat_search;
        let (query, sender, media) = (state.query().to_owned(), state.sender(), state.media());
        let filter = media.constructor().map(search_messages_filter_json);
        let (extra, json) = match &cursor {
            ChatSearchCursor::MessageId(from) => {
                let extra = self
                    .session
                    .request_chat_search(RequestPurpose::SearchChatMessagesMore, chat_id);
                let json = search_chat_messages_from(
                    extra,
                    chat_id,
                    &self.session.search.chat_search.topic(),
                    &query,
                    sender,
                    *from,
                    0,
                    CHAT_SEARCH_LIMIT,
                    filter,
                );
                (extra, json)
            }
            ChatSearchCursor::Offset(offset) => {
                let extra = self
                    .session
                    .request_chat_search(RequestPurpose::SearchSecretMessagesMore, chat_id);
                let json = search_secret_messages(
                    extra,
                    chat_id,
                    &query,
                    offset,
                    CHAT_SEARCH_LIMIT,
                    filter,
                );
                (extra, json)
            }
        };
        match self.sender.send_json(&json) {
            Ok(()) => {
                // Only a page that went out is waited for.
                self.session.search.chat_search.begin_more(cursor, extra);
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                self.session.search.chat_search.more_unsent(cursor);
                Err(err)
            }
        }
    }

    /// Open the calendar box on the current month (media tabs highlight
    /// their days).
    pub fn open_history_calendar(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let now = crate::local_time::now_unix();
        if self.session.open_history_calendar(now).is_none() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.fetch_calendar_page()
    }

    pub fn show_calendar_month(&mut self, month: YearMonth) -> Result<(), ConnectSendError> {
        if let Some(calendar) = self.session.search.history_calendar.as_mut() {
            calendar.show_month(month);
        }
        self.fetch_calendar_page()
    }

    /// Page `getChatMessageCalendar` back until the displayed month is covered.
    pub fn fetch_calendar_page(&mut self) -> Result<(), ConnectSendError> {
        let Some(calendar) = self.session.search.history_calendar.as_ref() else {
            return Ok(());
        };
        if !calendar.needs_older_page() {
            return Ok(());
        }
        let Some(constructor) = calendar.media.constructor() else {
            return Ok(());
        };
        let (chat_id, from) = (calendar.chat_id, calendar.oldest_loaded);
        // The gallery's calendar counts the gallery's own list.
        let topic = match calendar.shared_tab {
            Some(_) => self.session.media.shared_media.topic,
            // TDLib counts days for a Saved sublist or a direct messages
            // topic, not for a forum topic or a thread.
            None => match self.session.open_topic_id(chat_id) {
                topic @ (TopicId::SavedMessages { .. } | TopicId::DirectMessages { .. }) => topic,
                _ => TopicId::None,
            },
        };
        let extra = self.session.request(
            RequestPurpose::Search(SearchPurpose::GetChatMessageCalendar),
            Some(chat_id),
        );
        match self.sender.send_json(&get_chat_message_calendar(
            extra,
            chat_id,
            &topic,
            constructor,
            from,
        )) {
            Ok(()) => {
                // Only a page that went out is waited for.
                if let Some(calendar) = self.session.search.history_calendar.as_mut() {
                    calendar.begin_page(extra);
                }
                Ok(())
            }
            Err(err) => {
                self.session.requests.take(extra);
                if let Some(calendar) = self.session.search.history_calendar.as_mut() {
                    calendar.unsent();
                }
                Err(err)
            }
        }
    }

    pub fn close_history_calendar(&mut self) {
        self.session.close_history_calendar();
    }

    /// A day was picked: a calendar day goes straight to its first message,
    /// any other asks TDLib for the last message before the day and lands
    /// on the one after it (`getChatMessageByDate`).
    pub fn jump_to_date(&mut self, day_number: i64) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if let Some(tab) = self
            .session
            .search
            .history_calendar
            .as_ref()
            .and_then(|c| c.shared_tab)
        {
            let window = self.session.view_in_place();
            self.session.search.clear_date_jump_note_for(window);
            self.jump_shared_media_to_day(tab, day_number)?;
            return Ok(None);
        }
        let Some(calendar) = self.session.search.history_calendar.take() else {
            return Ok(None);
        };
        let window = self.session.view_in_place();
        self.session.search.clear_date_jump_note_for(window);
        // The jump runs in the view in place: it must be the chat the box
        // was opened for (a box left over from a view that is gone has
        // nothing to jump in).
        if self.session.open_chat_id() != Some(calendar.chat_id) {
            return Ok(None);
        }
        if let Some(day) = calendar.day(day_number) {
            return self.jump_to_message_with(day.message_id, DateJumpMode::Exact);
        }
        let chat_id = calendar.chat_id;
        let extra = self
            .session
            .request(RequestPurpose::GetChatMessageByDate, Some(chat_id));
        match self.sender.send_json(&get_chat_message_by_date(
            extra,
            chat_id,
            crate::search_filters::before_day_date(day_number),
        )) {
            Ok(()) => {
                self.session.begin_jump_ask(extra);
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    pub fn commit_debounced_chat_search(
        &mut self,
        token: u64,
    ) -> Result<Option<ChatSearchFlight>, ConnectSendError> {
        let Some(query) = self.session.search.chat_search.typed.take_if(token) else {
            return Ok(None);
        };
        self.send_chat_search(&query)
    }

    fn clear_chat_search_debounce(&mut self) {
        self.session.search.chat_search.typed.cancel();
    }

    fn is_secret_chat(&self, chat_id: ChatId) -> bool {
        matches!(
            self.session.chats.get(&chat_id.0).map(|c| &c.kind),
            Some(crate::telegram::envelope::ChatKind::Secret { .. })
        )
    }

    fn send_chat_search(
        &mut self,
        trimmed: &str,
    ) -> Result<Option<ChatSearchFlight>, ConnectSendError> {
        let Some(chat_id) = self
            .session
            .search
            .chat_search
            .chat_id()
            .or(self.session.open_chat_id())
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let (sender, media) = (
            self.session.search.chat_search.sender(),
            self.session.search.chat_search.media(),
        );
        let filter = media.constructor().map(search_messages_filter_json);
        let secret_non_empty = self.is_secret_chat(chat_id) && !trimmed.is_empty();
        let purpose = if secret_non_empty {
            RequestPurpose::SearchSecretMessages
        } else {
            RequestPurpose::SearchChatMessages
        };
        let topic = self.session.search.chat_search.topic();
        let extra = self.session.request_chat_search(purpose, chat_id);
        let json = if secret_non_empty {
            search_secret_messages(extra, chat_id, trimmed, "", CHAT_SEARCH_LIMIT, filter)
        } else {
            search_chat_messages_from(
                extra,
                chat_id,
                &topic,
                trimmed,
                sender,
                MessageId(0),
                0,
                CHAT_SEARCH_LIMIT,
                filter,
            )
        };
        match self.sender.send_json(&json) {
            Ok(()) => {
                self.session.search.chat_search.searching(extra);
                Ok(Some(ChatSearchFlight::Query(extra)))
            }
            Err(err) => {
                self.session.requests.take(extra);
                self.session
                    .search
                    .chat_search
                    .accept_hits(Vec::new(), 0, MessageId(0), true);
                Err(err)
            }
        }
    }

    /// Jump from a control of the open view ([`JumpOrigin::View`]).
    pub fn jump_to_chat_search_message(
        &mut self,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.jump_to_message_with(message_id, DateJumpMode::Exact)
    }

    /// Jump from anywhere else: shared media, the media viewer, search,
    /// links, notifications ([`JumpOrigin::Outside`]).
    pub fn jump_to_message_from_outside(
        &mut self,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let need = self
            .session
            .begin_jump_from(message_id, JumpOrigin::Outside);
        self.send_jump(need, message_id)
    }

    /// The shared jump pipeline; `mode` retargets a date jump once the
    /// window around `message_id` is loaded.
    pub(crate) fn jump_to_message_with(
        &mut self,
        message_id: MessageId,
        mode: DateJumpMode,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let need = self.session.begin_date_jump(message_id, mode);
        self.send_jump(need, message_id)
    }

    /// Retry of a topic list that failed: asked again, once.
    pub fn retry_forum_topics(&mut self, chat_id: ChatId) -> Result<(), ConnectSendError> {
        self.session.threads.forum_topics.clear_failure(chat_id.0);
        self.load_forum_topics(chat_id)
    }

    /// The jump found nothing, once; true when the UI should say so. A view
    /// the jump left with no rows asks for its latest messages.
    pub fn settle_missed_jump(&mut self) -> bool {
        if !self.session.take_missing_jump() {
            return false;
        }
        let Some(chat_id) = self.session.open_chat_id() else {
            return true;
        };
        let empty = self
            .session
            .shown_history(chat_id)
            .is_none_or(|rows| rows.keys().next().is_none());
        if empty {
            if self.session.open_forum_topic().is_some() {
                let _ = self.fetch_topic_history();
            } else if self.session.thread_for_chat(chat_id).is_none() {
                let _ = self.fetch_history();
            }
        }
        true
    }

    /// Carry on a jump that waits for its view to move (or for the next
    /// page of a sublist). The UI saves the composer draft before this.
    pub fn advance_jump(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(message_id) = self.session.search.chat_search.jump.message_id() else {
            return Ok(None);
        };
        if self.session.jump_move().is_none() {
            return Ok(None);
        }
        let need = self.session.move_to_jump();
        // A topic the view just opened asks for what it shows beside its
        // rows; the page around the target goes below.
        let _ = self.maybe_download_open_thumbs();
        let _ = self.maybe_download_open_chat_media();
        // The topic list may not have reached the open topic.
        self.ask_unlisted_open_topics();
        self.send_jump(need, message_id)
    }

    fn send_jump(
        &mut self,
        need: ChatSearchJumpNeed,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let (request, json) = match need {
            ChatSearchJumpNeed::AlreadyReady
            | ChatSearchJumpNeed::Missing
            | ChatSearchJumpNeed::Move => return Ok(None),
            ChatSearchJumpNeed::LoadAround { request, chat_id } => {
                return self.send_history_around(request, chat_id, message_id);
            }
            ChatSearchJumpNeed::Locate { request, chat_id } => {
                (request, get_message(request, chat_id, message_id))
            }
            ChatSearchJumpNeed::LoadTopic {
                request,
                chat_id,
                topic,
            } => (
                request,
                get_forum_topic_history(
                    request,
                    chat_id,
                    topic,
                    message_id,
                    JUMP_OFFSET,
                    JUMP_PAGE,
                ),
            ),
            ChatSearchJumpNeed::LoadThread {
                request,
                chat_id,
                message_id: root,
            } => (
                request,
                get_message_thread_history(
                    request,
                    chat_id,
                    root,
                    message_id,
                    JUMP_OFFSET,
                    JUMP_PAGE,
                ),
            ),
            ChatSearchJumpNeed::SeekSublist {
                request,
                topic_id,
                from,
            } => (
                request,
                get_saved_messages_topic_history(request, topic_id, from.0, 0, 100),
            ),
        };
        match self.sender.send_json(&json) {
            Ok(()) => Ok(Some(request)),
            Err(err) => {
                self.session.requests.take(request);
                self.session.fail_jump_request(request);
                Err(err)
            }
        }
    }

    /// Quote-strip activation: same Unigram `LoadMessageSliceImpl` around-load
    /// + highlight pipeline as in-chat search jump (`getChatHistory` offset -25).
    pub fn jump_to_replied_message(
        &mut self,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.jump_to_chat_search_message(message_id)
    }

    /// The first results of a query arrived: scroll to the newest one when
    /// that stays in the view on screen.
    pub(crate) fn show_first_chat_search_hit(&mut self) -> Result<(), ConnectSendError> {
        let on_screen = self
            .session
            .search
            .chat_search
            .selected_hit()
            .is_some_and(|hit| self.session.chat_search_hit_on_screen(hit.message_id));
        if on_screen {
            self.jump_selected_chat_search_hit()?;
        }
        Ok(())
    }

    /// A topic was picked by hand: a search of the whole chat narrows to it
    /// and runs again there.
    pub(crate) fn narrow_chat_search(&mut self) {
        if !self.session.narrow_chat_search() {
            return;
        }
        let state = &self.session.search.chat_search;
        let query = state.query().to_owned();
        if !query.is_empty() || state.has_criteria() {
            // A request that cannot go out leaves the bar saying so.
            let _ = self.restart_chat_search(&query);
        }
    }

    pub fn jump_selected_chat_search_hit(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(message_id) = self
            .session
            .search
            .chat_search
            .selected_hit()
            .map(|hit| hit.message_id)
        else {
            return Ok(None);
        };
        self.jump_to_chat_search_message(message_id)
    }

    pub fn chat_search_newer(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(message_id) = self.session.search.chat_search.select_newer() else {
            return Ok(None);
        };
        self.jump_to_chat_search_message(message_id)
    }

    pub fn chat_search_older(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        // Prefetch the next page before the last loaded hit is reached.
        let state = &self.session.search.chat_search;
        if state
            .selected()
            .is_some_and(|i| i + CHAT_SEARCH_PREFETCH >= state.hits().len())
        {
            let _ = self.load_more_chat_search();
        }
        let Some(message_id) = self.session.search.chat_search.select_older() else {
            return Ok(None);
        };
        self.jump_to_chat_search_message(message_id)
    }

    /// Unigram `GetChatHistory(chatId, maxId, -25, 50)` around the jump target.
    fn send_history_around(
        &mut self,
        extra: RequestId,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        match self.sender.send_json(&self.main_history_request(
            extra,
            chat_id,
            message_id,
            HISTORY_AROUND_OFFSET,
            HISTORY_AROUND_LIMIT,
        )) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.search.chat_search.jump =
                    crate::state::ChatSearchJump::Missing { message_id };
                Err(err)
            }
        }
    }
}
