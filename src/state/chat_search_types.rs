//! In-chat search state: the bar's surface, its results and its pages.
use super::*;
use crate::ids::TopicId;

/// In-chat search (tdesktop `searchInChat` / ComposeSearch): `searchChatMessages`.
/// What survives closing the bar (the jump a hit starts, the quiet window of
/// a typed query) lives here; the requests the bar waits for live in its
/// stages, so closing it drops its late answers;
/// everything the open bar owns is replaced whole with its surface.
#[derive(Debug, Clone)]
pub struct ChatSearchState {
    pub surface: ChatSearchSurface,
    pub jump: ChatSearchJump,
    /// Bumped by every jump request, so the UI can restart its highlight
    /// fade when the same message is jumped to again.
    pub jump_serial: u64,
    /// The typed query waiting out its quiet window; a new query, a close or
    /// another chat drops it.
    pub(crate) typed: super::debounce::Debounce<String>,
}

/// The in-chat search bar: shut, or open on one chat with everything it
/// holds. Opening and closing replace the value, so nothing of a search
/// outlives its bar.
#[derive(Debug, Clone, Default)]
pub enum ChatSearchSurface {
    #[default]
    Closed,
    Open(Box<OpenChatSearch>),
}

/// Where the open bar stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatSearchPhase {
    #[default]
    Idle,
    /// The query is set and goes out when its quiet window ends (or at
    /// once, for a sender or media change).
    Typing,
    /// `searchChatMessages` is in flight as `request`; only its answer or
    /// error leaves the stage.
    Searching {
        request: RequestId,
    },
    Ready,
    Empty,
    Failed,
}

impl From<ChatSearchPhase> for SearchStateView {
    fn from(phase: ChatSearchPhase) -> Self {
        match phase {
            ChatSearchPhase::Idle => Self::Idle,
            ChatSearchPhase::Typing | ChatSearchPhase::Searching { .. } => Self::Searching,
            ChatSearchPhase::Ready => Self::Ready,
            ChatSearchPhase::Empty => Self::Empty,
            ChatSearchPhase::Failed => Self::Failed,
        }
    }
}

/// Results that are not on screen arrive selected but unvisited: the first
/// press of "older" or "newer" goes to that hit instead of past it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitVisit {
    Unvisited,
    Visited,
}

/// An open in-chat search.
#[derive(Debug, Clone)]
pub struct OpenChatSearch {
    pub chat_id: ChatId,
    /// The conversation inside the chat it was opened in (a forum topic, a
    /// thread, a sublist): every request names it, so results, counter and
    /// the up and down buttons are of it alone. `None`: the whole chat.
    pub topic: TopicId,
    pub query: String,
    pub phase: ChatSearchPhase,
    pub hits: Vec<SearchMessageHit>,
    pub total_count: i32,
    /// The older pages: where they continue from, and whether one is in
    /// flight or failed.
    pub paging: ChatSearchPaging,
    pub selected: Option<usize>,
    /// Whether the view has been moved to the selected hit.
    pub visit: HitVisit,
    /// "From: member" (`sender_id` of `searchChatMessages`).
    pub sender: Option<MessageSender>,
    /// The media tab (`filter` of `searchChatMessages`).
    pub media: crate::search_filters::SearchMediaKind,
    /// The member picker replacing the results while choosing a sender.
    pub from_picker: Option<FromPicker>,
    /// Whether the hits list shows under the bar.
    pub list: ChatSearchList,
}

/// The hits list under the in-chat search bar. A jump folds it so the chat
/// is in view, while the bar and its "N of M" stay to step through matches;
/// the counter unfolds it again (tdesktop `ComposeSearch::Inner::hideList`
/// and `showListRequests`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatSearchList {
    #[default]
    Shown,
    Folded,
}

impl OpenChatSearch {
    fn new(chat_id: ChatId, topic: TopicId) -> Self {
        Self {
            chat_id,
            topic,
            query: String::new(),
            phase: ChatSearchPhase::Idle,
            hits: Vec::new(),
            total_count: 0,
            paging: ChatSearchPaging::End,
            selected: None,
            visit: HitVisit::Unvisited,
            sender: None,
            media: crate::search_filters::SearchMediaKind::All,
            from_picker: None,
            list: ChatSearchList::Shown,
        }
    }

    fn clear_results(&mut self) {
        // New results list again: only a jump folds the list.
        self.list = ChatSearchList::Shown;
        self.hits.clear();
        self.total_count = 0;
        self.paging = ChatSearchPaging::End;
        self.selected = None;
    }
}

/// Pagination cursor of an open in-chat search: regular chats page by
/// `from_message_id` (`foundChatMessages`); non-empty secret chat queries
/// page by `offset` (`foundMessages`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatSearchCursor {
    MessageId(MessageId),
    Offset(String),
}

impl From<MessageId> for ChatSearchCursor {
    fn from(id: MessageId) -> Self {
        Self::MessageId(id)
    }
}

impl From<String> for ChatSearchCursor {
    fn from(offset: String) -> Self {
        Self::Offset(offset)
    }
}

/// The older pages of an in-chat search (`foundChatMessages` pages by
/// `next_from_message_id`, 0 = no more; `searchSecretMessages` pages by
/// `next_offset`, empty = no more). A failed page waits for a Retry instead
/// of ending the results.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ChatSearchPaging {
    /// No older page (the server sent cursor 0 / "", or nothing is loaded).
    #[default]
    End,
    /// An older page can be asked from this cursor.
    More { cursor: ChatSearchCursor },
    /// The page from this cursor is in flight as `request`.
    Loading {
        cursor: ChatSearchCursor,
        request: RequestId,
    },
    /// The page from this cursor failed; asking again is the user's Retry.
    Failed { cursor: ChatSearchCursor },
}

impl ChatSearchPaging {
    /// The page after `foundChatMessages`: its cursor, 0 ending the list.
    fn after(next_from_message_id: MessageId) -> Self {
        if next_from_message_id.0 == 0 {
            Self::End
        } else {
            Self::More {
                cursor: ChatSearchCursor::MessageId(next_from_message_id),
            }
        }
    }

    /// The page after `searchSecretMessages` (`foundMessages`): `next_offset`,
    /// empty string ending the list.
    fn after_offset(next_offset: String) -> Self {
        if next_offset.is_empty() {
            Self::End
        } else {
            Self::More {
                cursor: ChatSearchCursor::Offset(next_offset),
            }
        }
    }
}

/// The "From:" picker: group members filtered by the field's text
/// (tdesktop `dialogs_search_from_controllers`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FromPicker {
    /// The text the members were last searched with.
    pub query: String,
    /// The members for `query`: the in-flight `searchChatMembers` holds its
    /// request (other answers are dropped) and the previous list meanwhile.
    pub members: crate::state::fetch::Fetch<Vec<MessageSender>>,
}

impl FromPicker {
    /// The members to list: the answer, or the last one while a new
    /// query loads or after it failed.
    pub fn members(&self) -> &[MessageSender] {
        self.members.data().map_or(&[], Vec::as_slice)
    }

    /// A member search is out.
    pub fn loading(&self) -> bool {
        self.members.is_loading()
    }
}

impl Default for ChatSearchState {
    fn default() -> Self {
        Self {
            surface: ChatSearchSurface::Closed,
            jump: ChatSearchJump::None,
            jump_serial: 0,
            typed: Default::default(),
        }
    }
}

impl ChatSearchState {
    /// The open search, when the bar is open.
    pub fn open(&self) -> Option<&OpenChatSearch> {
        match &self.surface {
            ChatSearchSurface::Open(open) => Some(open),
            ChatSearchSurface::Closed => None,
        }
    }

    pub fn open_mut(&mut self) -> Option<&mut OpenChatSearch> {
        match &mut self.surface {
            ChatSearchSurface::Open(open) => Some(open),
            ChatSearchSurface::Closed => None,
        }
    }

    /// The hits list shows: the bar is open, the list unfolded and
    /// something found.
    pub fn list_shown(&self) -> bool {
        self.open()
            .is_some_and(|open| open.list == ChatSearchList::Shown && !open.hits.is_empty())
    }

    /// The counter's click: fold a shown list, unfold a folded one.
    pub fn toggle_list(&mut self) {
        if let Some(open) = self.open_mut() {
            open.list = match open.list {
                ChatSearchList::Shown => ChatSearchList::Folded,
                ChatSearchList::Folded => ChatSearchList::Shown,
            };
        }
    }

    /// Fold the hits list (a jump, or Escape over the list).
    pub fn fold_list(&mut self) {
        if let Some(open) = self.open_mut() {
            open.list = ChatSearchList::Folded;
        }
    }

    /// The in-chat search bar is open.
    pub fn is_open(&self) -> bool {
        self.open().is_some()
    }

    /// The chat the open bar searches.
    pub fn chat_id(&self) -> Option<ChatId> {
        self.open().map(|open| open.chat_id)
    }

    pub fn query(&self) -> &str {
        self.open().map_or("", |open| open.query.as_str())
    }

    /// What the bar shows (`Closed` when it is not open).
    pub fn status(&self) -> SearchStateView {
        self.open()
            .map_or(SearchStateView::Closed, |open| open.phase.into())
    }

    pub fn hits(&self) -> &[SearchMessageHit] {
        self.open().map_or(&[], |open| open.hits.as_slice())
    }

    pub fn total_count(&self) -> i32 {
        self.open().map_or(0, |open| open.total_count)
    }

    pub fn selected(&self) -> Option<usize> {
        self.open().and_then(|open| open.selected)
    }

    pub fn sender(&self) -> Option<MessageSender> {
        self.open().and_then(|open| open.sender)
    }

    pub fn media(&self) -> crate::search_filters::SearchMediaKind {
        self.open()
            .map_or(crate::search_filters::SearchMediaKind::All, |open| {
                open.media
            })
    }

    pub fn from_picker(&self) -> Option<&FromPicker> {
        self.open().and_then(|open| open.from_picker.as_ref())
    }

    /// Choose (or clear) the "From:" member of the open bar.
    pub fn set_sender(&mut self, sender: Option<MessageSender>) {
        if let Some(open) = self.open_mut() {
            open.sender = sender;
        }
    }

    /// Choose the media tab of the open bar.
    pub fn set_media(&mut self, media: crate::search_filters::SearchMediaKind) {
        if let Some(open) = self.open_mut() {
            open.media = media;
        }
    }

    /// Open or close the member picker of the open bar.
    pub fn set_from_picker(&mut self, picker: Option<FromPicker>) {
        if let Some(open) = self.open_mut() {
            open.from_picker = picker;
        }
    }

    /// A search runs for a non-empty query, a chosen sender or a media tab.
    pub fn has_criteria(&self) -> bool {
        self.open().is_some_and(|open| {
            !open.query.is_empty()
                || open.sender.is_some()
                || open.media != crate::search_filters::SearchMediaKind::All
        })
    }

    /// An older page can be fetched (the results are a partial first page,
    /// or `searchSecretMessages` returned a non-empty `next_offset`).
    pub fn can_load_more(&self) -> bool {
        self.open().is_some_and(|open| match &open.paging {
            ChatSearchPaging::More {
                cursor: ChatSearchCursor::MessageId(_),
            } => (open.hits.len() as i32) < open.total_count,
            ChatSearchPaging::More {
                cursor: ChatSearchCursor::Offset(offset),
            } => !offset.is_empty(),
            ChatSearchPaging::End
            | ChatSearchPaging::Loading { .. }
            | ChatSearchPaging::Failed { .. } => false,
        })
    }

    /// The cursor of the page to ask: the next one, or the failed one the
    /// user retries.
    pub fn page_to_ask(&self) -> Option<ChatSearchCursor> {
        match &self.open()?.paging {
            ChatSearchPaging::More { cursor } if self.can_load_more() => Some(cursor.clone()),
            ChatSearchPaging::Failed { cursor } => Some(cursor.clone()),
            _ => None,
        }
    }

    /// The page from `cursor` went out as `request`.
    pub(crate) fn begin_more(&mut self, cursor: impl Into<ChatSearchCursor>, request: RequestId) {
        if let Some(open) = self.open_mut() {
            open.paging = ChatSearchPaging::Loading {
                cursor: cursor.into(),
                request,
            };
        }
    }

    /// The page from `cursor` could not be sent: back to waiting for the
    /// user's Retry.
    pub(crate) fn more_unsent(&mut self, cursor: impl Into<ChatSearchCursor>) {
        if let Some(open) = self.open_mut() {
            open.paging = ChatSearchPaging::Failed {
                cursor: cursor.into(),
            };
        }
    }

    /// The page `request` failed: back to waiting for the user's Retry.
    /// Another request's error changes nothing.
    pub(crate) fn fail_more(&mut self, request: Option<RequestId>) {
        if let Some(open) = self.open_mut()
            && let ChatSearchPaging::Loading {
                cursor,
                request: waiting,
            } = &open.paging
            && request == Some(*waiting)
        {
            open.paging = ChatSearchPaging::Failed {
                cursor: cursor.clone(),
            };
        }
    }

    /// An older page is in flight.
    pub fn loading_more(&self) -> bool {
        self.open()
            .is_some_and(|open| matches!(open.paging, ChatSearchPaging::Loading { .. }))
    }

    /// The last older page failed (the Retry strip shows).
    pub fn more_failed(&self) -> bool {
        self.open()
            .is_some_and(|open| matches!(open.paging, ChatSearchPaging::Failed { .. }))
    }

    /// Append the older page `request` brought (deduped; `selected` stays on
    /// its message). Another request's page changes nothing.
    pub(crate) fn append_hits(
        &mut self,
        request: RequestId,
        hits: Vec<SearchMessageHit>,
        total_count: i32,
        next_from_message_id: MessageId,
    ) {
        self.append_hits_with(
            request,
            hits,
            total_count,
            ChatSearchPaging::after(next_from_message_id),
        );
    }

    pub(crate) fn append_secret_hits(
        &mut self,
        request: RequestId,
        hits: Vec<SearchMessageHit>,
        total_count: i32,
        next_offset: String,
    ) {
        self.append_hits_with(
            request,
            hits,
            total_count,
            ChatSearchPaging::after_offset(next_offset),
        );
    }

    fn append_hits_with(
        &mut self,
        request: RequestId,
        hits: Vec<SearchMessageHit>,
        total_count: i32,
        next_paging: ChatSearchPaging,
    ) {
        let Some(open) = self.open_mut() else {
            return;
        };
        let ChatSearchPaging::Loading {
            request: waiting, ..
        } = &open.paging
        else {
            return;
        };
        if *waiting != request {
            return;
        }
        for hit in hits {
            if !open.hits.iter().any(|h| h.message_id == hit.message_id) {
                open.hits.push(hit);
            }
        }
        open.total_count = total_count.max(open.hits.len() as i32);
        open.paging = next_paging;
    }

    /// Open the bar on `topic` of `chat_id`: a fresh search, unless it
    /// already is.
    pub fn open_for(&mut self, chat_id: ChatId, topic: TopicId) {
        if self.chat_id() == Some(chat_id) && self.topic() == topic {
            return;
        }
        self.surface = ChatSearchSurface::Open(Box::new(OpenChatSearch::new(chat_id, topic)));
        self.typed.cancel();
        self.jump = ChatSearchJump::None;
    }

    /// The topic the open search is of ([`TopicId::None`]: the whole chat).
    pub fn topic(&self) -> TopicId {
        self.open().map_or(TopicId::None, |open| open.topic)
    }

    /// Search `topic` from here on, keeping what was typed and chosen.
    pub(crate) fn narrow_to(&mut self, topic: TopicId) {
        if let Some(open) = self.open_mut() {
            open.topic = topic;
        }
    }

    pub fn close(&mut self) {
        self.surface = ChatSearchSurface::Closed;
        self.typed.cancel();
        self.jump = ChatSearchJump::None;
    }

    /// A new query replaces the results and any search in flight (its
    /// answer matches nothing now); it goes out with [`Self::searching`].
    pub fn begin_query(&mut self, query: &str) {
        self.typed.cancel();
        self.jump = ChatSearchJump::None;
        if let Some(open) = self.open_mut() {
            open.query = query.to_string();
            open.phase = ChatSearchPhase::Typing;
            open.clear_results();
        }
    }

    /// The query of [`Self::begin_query`] went out as `request`.
    pub fn searching(&mut self, request: RequestId) {
        if let Some(open) = self.open_mut()
            && matches!(
                open.phase,
                ChatSearchPhase::Typing | ChatSearchPhase::Searching { .. }
            )
        {
            open.phase = ChatSearchPhase::Searching { request };
        }
    }

    pub fn clear_query(&mut self) {
        self.typed.cancel();
        self.jump = ChatSearchJump::None;
        if let Some(open) = self.open_mut() {
            open.query.clear();
            open.phase = ChatSearchPhase::Idle;
            open.clear_results();
        }
    }

    /// `pending` is the first page the open bar waits for.
    pub(crate) fn waits_for_search(&self, pending: Option<&PendingRequest>) -> bool {
        let Some(open) = self.open() else {
            return false;
        };
        pending.is_some_and(|p| {
            p.chat_id == Some(open.chat_id)
                && matches!(open.phase, ChatSearchPhase::Searching { request } if request == p.id)
        })
    }

    /// `pending` is the older page the open bar waits for.
    pub(crate) fn waits_for_more(&self, pending: Option<&PendingRequest>) -> bool {
        let Some(open) = self.open() else {
            return false;
        };
        pending.is_some_and(|p| {
            p.chat_id == Some(open.chat_id)
                && matches!(open.paging, ChatSearchPaging::Loading { request, .. } if request == p.id)
        })
    }

    pub(crate) fn accept_hits(
        &mut self,
        hits: Vec<SearchMessageHit>,
        total_count: i32,
        next_from_message_id: MessageId,
        error: bool,
    ) {
        self.accept_hits_with(
            hits,
            total_count,
            ChatSearchPaging::after(next_from_message_id),
            error,
        );
    }

    pub(crate) fn accept_secret_hits(
        &mut self,
        hits: Vec<SearchMessageHit>,
        total_count: i32,
        next_offset: String,
        error: bool,
    ) {
        self.accept_hits_with(
            hits,
            total_count,
            ChatSearchPaging::after_offset(next_offset),
            error,
        );
    }

    fn accept_hits_with(
        &mut self,
        hits: Vec<SearchMessageHit>,
        total_count: i32,
        paging: ChatSearchPaging,
        error: bool,
    ) {
        self.jump = ChatSearchJump::None;
        let Some(open) = self.open_mut() else {
            return;
        };
        open.hits = hits;
        open.total_count = total_count;
        open.paging = paging;
        open.selected = if open.hits.is_empty() { None } else { Some(0) };
        open.visit = HitVisit::Unvisited;
        open.phase = if !open.hits.is_empty() {
            ChatSearchPhase::Ready
        } else if error {
            ChatSearchPhase::Failed
        } else {
            ChatSearchPhase::Empty
        };
    }

    pub fn selected_hit(&self) -> Option<&SearchMessageHit> {
        let open = self.open()?;
        open.selected.and_then(|i| open.hits.get(i))
    }

    /// Newer hit (Unigram `NextExecute`: lower index; results are newest-first).
    pub fn select_newer(&mut self) -> Option<MessageId> {
        let open = self.open_mut()?;
        let index = open.selected?;
        if open.visit == HitVisit::Unvisited {
            return open.hits.get(index).map(|hit| hit.message_id);
        }
        if index == 0 {
            return None;
        }
        open.selected = Some(index - 1);
        open.hits.get(index - 1).map(|hit| hit.message_id)
    }

    /// Older hit (Unigram `PreviousExecute`: higher index).
    pub fn select_older(&mut self) -> Option<MessageId> {
        let open = self.open_mut()?;
        let index = open.selected?;
        if open.visit == HitVisit::Unvisited {
            return open.hits.get(index).map(|hit| hit.message_id);
        }
        if index + 1 >= open.hits.len() {
            return None;
        }
        open.selected = Some(index + 1);
        open.hits.get(index + 1).map(|hit| hit.message_id)
    }

    pub fn select_message(&mut self, message_id: MessageId) -> bool {
        let Some(open) = self.open_mut() else {
            return false;
        };
        let Some(index) = open
            .hits
            .iter()
            .position(|hit| hit.message_id == message_id)
        else {
            return false;
        };
        open.selected = Some(index);
        // Every jump to a hit comes through here.
        open.visit = HitVisit::Visited;
        true
    }

    /// tdesktop `lng_search_messages_n_of_amount`: "N of M" with M the
    /// server's total, not just the pages loaded so far.
    pub fn position_label(&self) -> String {
        match (self.selected(), self.hits().len()) {
            (Some(i), n) if n > 0 => {
                format!(
                    "{} of {}",
                    i + 1,
                    (self.total_count().max(0) as usize).max(n)
                )
            }
            _ => String::new(),
        }
    }
}
