//! The loaded topics of each forum, with each forum's counted unread kept
//! as its topics change, so the badge reads one number per forum instead
//! of walking every topic.
use crate::state::fetch::Fetch;
use crate::state::*;
use crate::telegram::envelope::TopicCursor;
use std::collections::HashSet;

/// What follows the topics held.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MoreTopics {
    /// Every topic is held.
    #[default]
    End,
    /// The page from `cursor` has not been asked for.
    Ready { cursor: TopicCursor },
    /// It is in flight: only `request`'s answer or error acts.
    Loading {
        cursor: TopicCursor,
        request: RequestId,
    },
    /// It failed: the reader asks again.
    Failed { cursor: TopicCursor },
}

impl MoreTopics {
    /// Where the page after the held topics starts: it moves when a page
    /// lands.
    pub fn cursor(&self) -> Option<TopicCursor> {
        match self {
            Self::End => None,
            Self::Ready { cursor } | Self::Loading { cursor, .. } | Self::Failed { cursor } => {
                Some(*cursor)
            }
        }
    }

    fn from_next(next: Option<TopicCursor>) -> Self {
        next.map_or(Self::End, |cursor| Self::Ready { cursor })
    }

    /// The page in flight is dropped: its answer predates a change.
    fn abandon(&mut self) {
        if let Self::Loading { cursor, .. } = *self {
            *self = Self::Ready { cursor };
        }
    }
}

/// One `getForumTopics` answer.
#[derive(Debug, Clone, Default)]
pub struct ForumTopicsPage {
    pub topics: Vec<ForumTopic>,
    /// `forumTopics.total_count`: how many the forum has, approximately.
    pub total: i32,
    pub next: Option<TopicCursor>,
}

/// The pages held of one forum's topics.
#[derive(Debug, Default)]
struct TopicList {
    topics: Vec<ForumTopic>,
    total: i32,
    more: MoreTopics,
}

impl TopicList {
    /// A first page replaces what it covers. Topics older than all of it
    /// were loaded by later pages and stay, with their cursor, so a refetch
    /// does not shorten a list the reader scrolled down.
    fn refetched(held: Option<Self>, page: ForumTopicsPage) -> Self {
        let mut list = Self {
            more: MoreTopics::from_next(page.next.filter(|_| !page.topics.is_empty())),
            total: page.total,
            topics: page.topics,
        };
        let Some(mut held) = held else { return list };
        // A first page with the whole forum drops what else was held, so a
        // topic deleted elsewhere leaves.
        if usize::try_from(list.total).is_ok_and(|total| list.topics.len() >= total) {
            return list;
        }
        let Some(oldest) = list.topics.iter().map(|topic| topic.order).min() else {
            return list;
        };
        let shown: HashSet<i32> = list.topics.iter().map(|t| t.forum_topic_id).collect();
        held.topics
            .retain(|t| t.order < oldest && !shown.contains(&t.forum_topic_id));
        if !held.topics.is_empty() {
            held.more.abandon();
            list.more = held.more;
            list.topics.append(&mut held.topics);
        }
        list
    }

    /// A later page. A topic already held was kept current by its updates
    /// and is not replaced.
    fn append(&mut self, asked: TopicCursor, page: ForumTopicsPage) {
        let held: HashSet<i32> = self.topics.iter().map(|t| t.forum_topic_id).collect();
        // An empty page, or a cursor that did not move, is the end.
        let next = page
            .next
            .filter(|next| *next != asked && !page.topics.is_empty());
        self.more = MoreTopics::from_next(next);
        self.total = page.total;
        self.topics.extend(
            page.topics
                .into_iter()
                .filter(|t| !held.contains(&t.forum_topic_id)),
        );
    }
}

/// Each forum's topic list as one value: not asked, in flight, answered or
/// failed (the previous answer stays while a refetch runs or fails). The
/// chat list asks for a forum once; a failure reads "No chats" and is not
/// asked again.
#[derive(Debug, Default)]
pub struct ForumTopicsMap {
    lists: HashMap<i64, Fetch<TopicList>>,
    unread: HashMap<i64, i32>,
    /// Topics that changed while their `getForumTopic` was out: the answer
    /// may predate the change, so they are asked once more.
    owed: HashSet<(i64, i32)>,
}

impl ForumTopicsMap {
    /// The topics held for `chat_id` (the last answer, also while a
    /// refetch runs or after one failed).
    pub fn get(&self, chat_id: &i64) -> Option<&Vec<ForumTopic>> {
        self.list(chat_id).map(|list| &list.topics)
    }

    fn list(&self, chat_id: &i64) -> Option<&TopicList> {
        self.lists.get(chat_id).and_then(Fetch::data)
    }

    /// How many topics the forum has: those held once every one is, else the
    /// last answer's approximate `total_count`, never fewer than are held.
    pub fn total(&self, chat_id: i64) -> usize {
        self.list(&chat_id).map_or(0, |list| {
            if list.more == MoreTopics::End {
                return list.topics.len();
            }
            usize::try_from(list.total)
                .unwrap_or(0)
                .max(list.topics.len())
        })
    }

    /// The pages after the ones held.
    pub fn more(&self, chat_id: i64) -> MoreTopics {
        self.list(&chat_id)
            .map_or(MoreTopics::End, |list| list.more.clone())
    }

    /// The cursor the next page would be asked from: not while one is in
    /// flight, nor while the first page is being fetched again.
    pub fn next_page(&self, chat_id: i64) -> Option<TopicCursor> {
        let fetch = self.lists.get(&chat_id)?;
        if fetch.is_loading() || fetch.is_outdated() {
            return None;
        }
        match fetch.data()?.more {
            MoreTopics::Ready { cursor } | MoreTopics::Failed { cursor } => Some(cursor),
            MoreTopics::End | MoreTopics::Loading { .. } => None,
        }
    }

    /// The page from [`Self::next_page`] goes out as `request`.
    pub fn begin_page(&mut self, chat_id: i64, request: RequestId) {
        if let Some(cursor) = self.next_page(chat_id)
            && let Some(list) = self.lists.get_mut(&chat_id).and_then(Fetch::data_mut)
        {
            list.more = MoreTopics::Loading { cursor, request };
        }
    }

    /// The page from [`Self::next_page`] never left.
    pub fn fail_page(&mut self, chat_id: i64) {
        if let Some(cursor) = self.next_page(chat_id)
            && let Some(list) = self.lists.get_mut(&chat_id).and_then(Fetch::data_mut)
        {
            list.more = MoreTopics::Failed { cursor };
        }
    }

    /// Topics are held for `chat_id`.
    pub fn contains_key(&self, chat_id: &i64) -> bool {
        self.list(chat_id).is_some()
    }

    /// The forums whose topics are held.
    pub fn keys(&self) -> impl Iterator<Item = &i64> {
        self.lists
            .iter()
            .filter(|(_, list)| list.data().is_some())
            .map(|(chat_id, _)| chat_id)
    }

    /// The topic lists held, one per forum.
    pub fn values(&self) -> impl Iterator<Item = &Vec<ForumTopic>> {
        self.lists
            .values()
            .filter_map(Fetch::data)
            .map(|list| &list.topics)
    }

    /// The first page was asked for (answered, in flight or failed) and
    /// no change has outdated it since.
    pub fn asked(&self, chat_id: i64) -> bool {
        !self.wants_fetch(chat_id)
    }

    /// The request for `chat_id`'s topics failed.
    pub fn failed(&self, chat_id: i64) -> bool {
        self.lists
            .get(&chat_id)
            .is_some_and(|list| list.error().is_some())
    }

    /// `getForumTopics` for `chat_id` goes out as `request`: only its
    /// answer or error acts.
    pub fn begin_with(&mut self, chat_id: i64, request: RequestId) {
        self.lists.entry(chat_id).or_default().begin_with(request);
    }

    /// The topics changed on the server: what is held stays until the
    /// refetch replaces it, and an ask in flight (it predates the change)
    /// is no longer waited for. The chat list asks again.
    pub fn outdate(&mut self, chat_id: i64) {
        if let Some(list) = self.lists.get_mut(&chat_id) {
            list.outdate();
            if let Some(held) = list.data_mut() {
                held.more.abandon();
            }
        }
    }

    /// A first page is owed: never asked, or outdated by a change.
    pub fn wants_fetch(&self, chat_id: i64) -> bool {
        self.lists.get(&chat_id).is_none_or(Fetch::wants_fetch)
    }

    /// `request` answered with a page of `chat_id`'s topics: the first page
    /// or the next one, whichever waits for it.
    pub fn answered(
        &mut self,
        chat_id: i64,
        request: Option<RequestId>,
        page: ForumTopicsPage,
    ) -> bool {
        // An ask other than the one waited for, or one a change outdated or
        // a reset forgot, is stale and lands nowhere.
        let Some(fetch) = self.lists.get_mut(&chat_id) else {
            return false;
        };
        if request.is_some_and(|request| fetch.waits_for(request)) {
            let held = fetch.take_data();
            fetch.pushed(TopicList::refetched(held, page));
        } else {
            let Some(list) = fetch.data_mut() else {
                return false;
            };
            match list.more {
                MoreTopics::Loading {
                    cursor,
                    request: asked,
                } if Some(asked) == request => list.append(cursor, page),
                _ => return false,
            }
        }
        if let Some(topics) = self.get(&chat_id) {
            let unread = counted_unread(topics);
            self.unread.insert(chat_id, unread);
        }
        true
    }

    /// `request` was refused: only the ask that waits for it fails.
    pub fn failed_request(
        &mut self,
        chat_id: i64,
        request: Option<RequestId>,
        error: impl Into<String>,
    ) -> bool {
        // Only the ask in flight fails: another ask's refusal, an outdated
        // one's, or one against a list that is loaded or never asked is
        // stale and changes nothing.
        let Some(fetch) = self.lists.get_mut(&chat_id) else {
            return false;
        };
        if fetch.failed(request, error, false) {
            return true;
        }
        let Some(list) = fetch.data_mut() else {
            return false;
        };
        match list.more {
            MoreTopics::Loading {
                cursor,
                request: asked,
            } if Some(asked) == request => {
                list.more = MoreTopics::Failed { cursor };
                true
            }
            _ => false,
        }
    }

    /// `forum_topic_id` was deleted: it goes now, so a later page's topics
    /// held past a refetch never keep it.
    pub fn forget_topic(&mut self, chat_id: i64, forum_topic_id: i32) {
        let Some(list) = self.lists.get_mut(&chat_id).and_then(Fetch::data_mut) else {
            return;
        };
        let held = list.topics.len();
        list.topics.retain(|t| t.forum_topic_id != forum_topic_id);
        if list.topics.len() < held {
            list.total = list.total.saturating_sub(1);
            let unread = counted_unread(&list.topics);
            self.unread.insert(chat_id, unread);
        }
    }

    /// A failed ask for `chat_id` is forgotten (the held list, if any,
    /// stays), so the next ask goes out: opening the chat retries it.
    pub fn clear_failure(&mut self, chat_id: i64) {
        if let Some(list) = self.lists.get_mut(&chat_id) {
            list.clear_error();
        }
    }

    /// `getForumTopics` for `chat_id` never left.
    pub fn fail(&mut self, chat_id: i64, error: impl Into<String>) {
        self.lists.entry(chat_id).or_default().fail(error);
    }

    /// `chat_id`'s first page of topics, held as they are (a fixture).
    #[cfg(any(test, feature = "demo-capture"))]
    pub fn insert(&mut self, chat_id: i64, topics: Vec<ForumTopic>) {
        self.unread.insert(chat_id, counted_unread(&topics));
        self.lists.entry(chat_id).or_default().pushed(TopicList {
            total: i32::try_from(topics.len()).unwrap_or(i32::MAX),
            topics,
            more: MoreTopics::End,
        });
    }

    /// Forget `chat_id`'s list, asked or not: the chat list asks again.
    pub fn remove(&mut self, chat_id: &i64) {
        self.owed.retain(|(chat, _)| chat != chat_id);
        self.unread.remove(chat_id);
        self.lists.remove(chat_id);
    }

    pub fn clear(&mut self) {
        self.owed.clear();
        self.unread.clear();
        self.lists.clear();
    }

    /// Change `chat_id`'s loaded topics; `None` when none are loaded.
    pub fn update<R>(
        &mut self,
        chat_id: i64,
        change: impl FnOnce(&mut Vec<ForumTopic>) -> R,
    ) -> Option<R> {
        let topics = &mut self.lists.get_mut(&chat_id)?.data_mut()?.topics;
        let result = change(topics);
        self.unread.insert(chat_id, counted_unread(topics));
        Some(result)
    }

    /// One loaded topic; `None` when it is not loaded.
    pub fn topic(&self, chat_id: i64, forum_topic_id: i32) -> Option<&ForumTopic> {
        self.get(&chat_id)?
            .iter()
            .find(|topic| topic.forum_topic_id == forum_topic_id)
    }

    /// Change one loaded topic; `None` when it is not loaded.
    pub fn update_topic<R>(
        &mut self,
        chat_id: i64,
        forum_topic_id: i32,
        change: impl FnOnce(&mut ForumTopic) -> R,
    ) -> Option<R> {
        self.update(chat_id, |topics| {
            topics
                .iter_mut()
                .find(|topic| topic.forum_topic_id == forum_topic_id)
                .map(change)
        })
        .flatten()
    }

    /// A topic changed while the ask for it was out.
    pub fn owe_refresh(&mut self, chat_id: i64, forum_topic_id: i32) {
        self.owed.insert((chat_id, forum_topic_id));
    }

    /// The topics to be asked again.
    pub fn owed(&self) -> Vec<(i64, i32)> {
        self.owed.iter().copied().collect()
    }

    pub fn settle_owed(&mut self, chat_id: i64, forum_topic_id: i32) {
        self.owed.remove(&(chat_id, forum_topic_id));
    }

    /// The sum of [`topic_unread_count`] over `chat_id`'s loaded topics.
    pub fn unread(&self, chat_id: i64) -> i32 {
        self.unread.get(&chat_id).copied().unwrap_or(0)
    }
}

impl Session {
    /// `getForumTopics` for `chat_id` as the driver sends it: the request is
    /// registered and the topic list waits for exactly that request. The
    /// driver's own sender records the same after its send went out; this
    /// is the one a fixture or demo that plays the answer uses.
    pub fn ask_forum_topics(&mut self, chat_id: ChatId) -> RequestId {
        let request = self.request(RequestPurpose::GetForumTopics, Some(chat_id));
        self.threads.forum_topics.begin_with(chat_id.0, request);
        request
    }
}

/// The topic's unread count when it can be trusted: only a topic with a
/// read position has a meaningful server count (see `Session::topic_badge`).
pub fn topic_unread_count(topic: &ForumTopic) -> Option<i32> {
    (topic.last_read_inbox_message_id > 1).then_some(topic.unread_count)
}

fn counted_unread(topics: &[ForumTopic]) -> i32 {
    topics
        .iter()
        .filter_map(topic_unread_count)
        .map(|count| count.max(0))
        .fold(0, i32::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forum_list_is_asked_answered_or_failed_as_one_value() {
        let mut map = ForumTopicsMap::default();
        assert!(!map.asked(5) && !map.failed(5) && !map.contains_key(&5));
        map.begin_with(5, RequestId(1));
        assert!(map.asked(5) && !map.failed(5) && !map.contains_key(&5));
        assert!(map.answered(5, Some(RequestId(1)), ForumTopicsPage::default()));
        assert!(map.asked(5) && map.contains_key(&5));
        // A failed refetch keeps the answer and does not ask again.
        map.begin_with(5, RequestId(2));
        map.fail(5, "flood");
        assert!(map.failed(5) && map.asked(5) && map.contains_key(&5));
        // A failed first ask is final: "No chats", never asked again.
        map.fail(6, "invalid");
        assert!(map.failed(6) && map.asked(6) && !map.contains_key(&6));
        // Forgetting a forum lets the chat list ask again.
        map.remove(&6);
        assert!(!map.asked(6) && !map.failed(6));
        map.clear();
        assert!(!map.asked(5));
    }
}
