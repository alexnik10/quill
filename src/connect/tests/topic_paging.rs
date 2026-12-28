//! A forum's topics past the first `getForumTopics` page (#1751): the next
//! page from the answer's offsets, its end, a failed page and its Retry, and
//! topics created, deleted or pinned between pages.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{AccountKey, ChatId};
use crate::platform::MemorySecretStore;
use crate::state::{MoreTopics, Session};
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const FORUM: ChatId = ChatId(13);

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    _dir: std::path::PathBuf,
}

impl Rig {
    fn new() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let session = Session::new(AccountKey::primary(), sink.clone());
        let driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
        let mut rig = Self {
            driver,
            recorder,
            sink,
            seq: AtomicU64::new(0),
            _dir: dir,
        };
        rig.ingest(json!({"@type": "updateAuthorizationState",
            "authorization_state": {"@type": "authorizationStateReady"}}));
        rig.ingest(
            json!({"@type": "updateNewChat", "chat": {"id": 13, "title": "g",
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 13, "is_channel": false},
            "unread_count": 0}}),
        );
        rig.ingest(
            json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
            "id": 13, "is_forum": true,
            "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
        );
        rig
    }

    fn ingest(&mut self, value: Value) {
        if let Some(parsed) = copy_and_parse(&value.to_string(), &self.seq, &self.sink) {
            let _ = self.driver.ingest(parsed);
        }
    }

    /// The `getForumTopics` requests sent so far.
    fn asks(&self) -> Vec<Value> {
        self.sent("getForumTopics")
    }

    fn sent(&self, kind: &str) -> Vec<Value> {
        self.recorder
            .snapshot()
            .iter()
            .filter_map(|json| serde_json::from_str::<Value>(json).ok())
            .filter(|v| v["@type"] == kind)
            .collect()
    }

    /// Answers `ask` with `topics`, `total` and the offsets after them.
    fn page(&mut self, ask: &Value, total: i32, topics: &[Value], next: i32) {
        self.ingest(json!({"@type": "forumTopics", "@extra": ask["@extra"],
            "total_count": total, "topics": topics,
            "next_offset_date": next, "next_offset_message_id": next,
            "next_offset_forum_topic_id": next}));
    }

    /// The first page: topics `ids`, `total` in all, more from `next`.
    fn first(&mut self, ids: &[i32], total: i32, next: i32) {
        self.driver.load_forum_topics(FORUM).expect("asked");
        let ask = self.asks().pop().expect("an ask");
        let topics: Vec<Value> = ids.iter().map(|id| topic(*id, order(*id))).collect();
        self.page(&ask, total, &topics, next);
    }

    fn load_more(&mut self) -> Option<Value> {
        self.driver
            .load_more_forum_topics(FORUM)
            .expect("sent")
            .map(|_| self.asks().pop().expect("an ask"))
    }

    fn ids(&self) -> Vec<i32> {
        self.driver
            .session
            .ordered_forum_topics(FORUM)
            .iter()
            .map(|t| t.forum_topic_id)
            .collect()
    }

    fn total(&self) -> usize {
        self.driver.session.threads.forum_topics.total(FORUM.0)
    }

    fn more(&self) -> MoreTopics {
        self.driver.session.threads.forum_topics.more(FORUM.0)
    }
}

/// Topic `id` is newer the lower its id.
fn order(id: i32) -> i64 {
    1000 - i64::from(id)
}

fn info(id: i32) -> Value {
    json!({"@type": "forumTopicInfo", "chat_id": 13, "forum_topic_id": id,
        "name": format!("t{id}"), "is_general": false, "is_closed": false, "is_hidden": false,
        "icon": {"@type": "forumTopicIcon", "color": 1, "custom_emoji_id": "0"}})
}

fn topic(id: i32, order: i64) -> Value {
    json!({"@type": "forumTopic", "info": info(id), "order": order.to_string(),
        "is_pinned": false, "unread_count": 0,
        "notification_settings": {"@type": "chatNotificationSettings"}})
}

fn topics(ids: &[i32]) -> Vec<Value> {
    ids.iter().map(|id| topic(*id, order(*id))).collect()
}

#[test]
fn the_next_page_is_asked_from_the_answers_offsets_and_appended_once() {
    let mut rig = Rig::new();
    rig.first(&[1, 2], 4, 2);
    assert_eq!(rig.total(), 4, "the answer's total, not the count loaded");
    let ask = rig.load_more().expect("a next page");
    assert_eq!(ask["offset_date"], 2);
    assert_eq!(ask["offset_message_id"], 2);
    assert_eq!(ask["offset_forum_topic_id"], 2);
    assert!(rig.load_more().is_none(), "one page at a time");
    // Topic 2 comes back on the next page.
    rig.page(&ask, 4, &topics(&[2, 3, 4]), 4);
    assert_eq!(rig.ids(), [1, 2, 3, 4]);
    let last = rig.load_more().expect("the cursor moved");
    rig.page(&last, 4, &[], 4);
    assert_eq!(rig.more(), MoreTopics::End);
    assert!(rig.load_more().is_none());
    assert_eq!(rig.total(), 4);
}

/// TDLib names the last topic's offsets on the last page too: only an empty
/// page says there is no more.
#[test]
fn an_empty_page_ends_the_list() {
    let mut rig = Rig::new();
    rig.first(&[1, 2, 3], 3, 3);
    let ask = rig.load_more().expect("the offsets name a next page");
    rig.page(&ask, 3, &[], 0);
    assert_eq!(rig.more(), MoreTopics::End);
    assert!(rig.load_more().is_none());
    assert_eq!(rig.asks().len(), 2);
}

#[test]
fn a_topic_someone_else_deleted_leaves_with_the_refetch() {
    let mut rig = Rig::new();
    rig.first(&[1, 2, 3], 3, 3);
    let ask = rig.load_more().expect("a next page");
    rig.page(&ask, 3, &[], 0);
    rig.driver.refresh_forum_topics(FORUM).expect("asked");
    let refetch = rig.asks().pop().expect("the refetch");
    rig.page(&refetch, 2, &topics(&[1, 2]), 2);
    assert_eq!(rig.ids(), [1, 2]);
    let next = rig.load_more().expect("from the page's own offsets");
    assert_eq!(next["offset_forum_topic_id"], 2);
}

/// `total_count` is approximate: a list with every topic counts its own.
#[test]
fn a_complete_list_counts_the_topics_it_holds() {
    let mut rig = Rig::new();
    rig.first(&[1, 2, 3], 5, 3);
    assert_eq!(rig.total(), 5);
    let ask = rig.load_more().expect("a next page");
    rig.page(&ask, 5, &[], 0);
    assert_eq!(rig.total(), 3);
}

#[test]
fn a_failed_page_keeps_the_list_and_is_asked_again_on_retry() {
    let mut rig = Rig::new();
    rig.first(&[1, 2], 4, 2);
    let ask = rig.load_more().expect("a next page");
    rig.ingest(json!({"@type": "error", "@extra": ask["@extra"], "code": 500, "message": "no"}));
    assert!(matches!(rig.more(), MoreTopics::Failed { .. }));
    assert_eq!(rig.ids(), [1, 2]);
    // Updates that follow do not send it again by themselves.
    rig.ingest(json!({"@type": "updateForumTopicInfo", "info": info(1)}));
    assert_eq!(rig.asks().len(), 2);
    let retry = rig.load_more().expect("the retry");
    assert_eq!(retry["offset_forum_topic_id"], 2);
    // The failed ask's late answer is not taken.
    rig.page(&ask, 4, &topics(&[9]), 0);
    rig.page(&retry, 4, &topics(&[3, 4]), 4);
    assert_eq!(rig.ids(), [1, 2, 3, 4]);
}

#[test]
fn a_topic_created_between_pages_is_listed_first_and_only_once() {
    let mut rig = Rig::new();
    rig.first(&[2, 3], 4, 3);
    let ask = rig.load_more().expect("a next page");
    rig.ingest(json!({"@type": "updateForumTopicInfo", "info": info(1)}));
    rig.page(&ask, 5, &topics(&[1, 4, 5]), 5);
    assert_eq!(rig.ids()[1..], [2, 3, 4, 5]);
    assert_eq!(rig.ids()[0], 1);
    assert_eq!(rig.total(), 5);
}

#[test]
fn a_deleted_topic_leaves_and_the_pages_after_it_stay() {
    let mut rig = Rig::new();
    rig.first(&[1, 2], 5, 2);
    let ask = rig.load_more().expect("a next page");
    rig.page(&ask, 5, &topics(&[3, 4]), 4);
    rig.driver.delete_forum_topic(FORUM, 3).expect("sent");
    let delete = rig.sent("deleteForumTopic").pop().expect("a delete");
    rig.ingest(json!({"@type": "ok", "@extra": delete["@extra"]}));
    assert_eq!(rig.ids(), [1, 2, 4]);
    assert_eq!(rig.total(), 4);
    // The first page is fetched again and does not shorten the list.
    let refetch = rig.asks().pop().expect("the refetch");
    assert_eq!(refetch["offset_forum_topic_id"], 0);
    assert!(rig.load_more().is_none(), "not while the first page is out");
    rig.page(&refetch, 4, &topics(&[1, 2]), 2);
    assert_eq!(rig.ids(), [1, 2, 4]);
    let next = rig.load_more().expect("from where the list ends");
    assert_eq!(next["offset_forum_topic_id"], 4);
}

#[test]
fn a_pin_between_pages_drops_the_page_in_flight_and_reorders() {
    let mut rig = Rig::new();
    rig.first(&[1, 2], 5, 2);
    let ask = rig.load_more().expect("a next page");
    rig.page(&ask, 5, &topics(&[3, 4]), 4);
    let in_flight = rig.load_more().expect("the third page");
    rig.driver
        .toggle_forum_topic_pinned(FORUM, 4, true)
        .expect("sent");
    let pin = rig.sent("toggleForumTopicIsPinned").pop().expect("a pin");
    rig.ingest(json!({"@type": "ok", "@extra": pin["@extra"]}));
    assert_eq!(rig.ids(), [1, 2, 3, 4], "nothing blanks while it refetches");
    let refetch = rig.asks().pop().expect("the refetch");
    // The page asked before the change is not taken.
    rig.page(&in_flight, 5, &topics(&[9]), 0);
    let pinned = [topic(4, 5000), topic(1, order(1)), topic(2, order(2))];
    rig.page(&refetch, 5, &pinned, 2);
    assert_eq!(rig.ids(), [4, 1, 2, 3]);
    let next = rig.load_more().expect("the third page again");
    assert_eq!(next["offset_forum_topic_id"], 4);
    rig.page(&next, 5, &topics(&[5]), 5);
    assert_eq!(rig.ids(), [4, 1, 2, 3, 5]);
}
