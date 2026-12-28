//! The start of a comment thread (issue #1743): the oldest page is not an
//! error, and the post heads the comments.
//!
//! `tdlib_history` answers as TDLib does
//! (`MessagesManager::get_message_thread_history`): it learns that a
//! channel post's replies live in the discussion group only from the
//! messages of the page, so an empty page asked for with the channel fails
//! with "Receive messages in an unexpected chat".
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::{OlderEnd, ThreadStatus};
use crate::telegram::client::copy_and_parse;
use crate::telegram::envelope::ServiceAction;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHANNEL: i64 = 13;
const GROUP: i64 = 14;
const POST: i64 = 101;
const ROOT: i64 = 501;

fn message(id: i64, album: i64, content: &str) -> Value {
    json!({"@type": "message", "id": id, "chat_id": GROUP, "is_outgoing": false,
        "date": 1_700_000_000 + id, "media_album_id": album.to_string(),
        "topic_id": {"@type": "messageTopicThread", "message_thread_id": ROOT},
        "content": {"@type": "messageText",
            "text": {"@type": "formattedText", "text": content, "entities": []}}})
}

struct Thread {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    _dir: std::path::PathBuf,
}

impl Thread {
    /// The post's comments opened, up to the first history request. `root`
    /// is the post as the discussion group holds it (an album has several).
    fn open(root: Vec<Value>) -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &sink, &seq);
        let mut thread = Self {
            driver,
            recorder,
            sink,
            seq,
            _dir: dir,
        };
        thread.take(json!({"@type": "updateNewChat", "chat": {"id": CHANNEL, "title": "News",
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": CHANNEL, "is_channel": true}}}));
        thread.take(
            json!({"@type": "updateNewChat", "chat": {"id": GROUP, "title": "News chat",
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": GROUP, "is_channel": false}}}),
        );
        thread.driver.select_chat(ChatId(CHANNEL)).unwrap();
        let extra = thread
            .driver
            .open_thread(ChatId(CHANNEL), MessageId(POST))
            .unwrap()
            .expect("getMessageThread");
        thread.take(
            json!({"@type": "messageThreadInfo", "@extra": extra.0.to_string(),
            "chat_id": GROUP, "message_thread_id": ROOT,
            "reply_info": {"@type": "messageReplyInfo", "reply_count": 0,
                "recent_replier_ids": [], "last_read_inbox_message_id": 0,
                "last_read_outbox_message_id": 0, "last_message_id": 0},
            "unread_message_count": 0, "messages": root}),
        );
        thread.driver.switch_to_thread_chat().unwrap();
        thread
    }

    fn take(&mut self, value: Value) {
        self.driver
            .ingest(copy_and_parse(&value.to_string(), &self.seq, &self.sink).unwrap())
            .unwrap();
    }

    fn last_history_request(&self) -> Value {
        self.recorder
            .snapshot()
            .iter()
            .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
            .rfind(|ask| ask["@type"] == "getMessageThreadHistory")
            .expect("a history request")
    }

    /// TDLib answers the last history request with `page` (newest first).
    fn tdlib_history(&mut self, page: Vec<Value>) {
        let ask = self.last_history_request();
        if page.is_empty() && ask["chat_id"] == CHANNEL {
            self.take(
                json!({"@type": "error", "@extra": ask["@extra"], "code": 500,
                "message": "Receive messages in an unexpected chat"}),
            );
        } else {
            self.take(json!({"@type": "messages", "@extra": ask["@extra"],
                "total_count": -1, "messages": page}));
        }
    }

    fn view(&self) -> &crate::state::ThreadView {
        self.driver.session.threads.thread.as_ref().expect("thread")
    }

    fn row_ids(&self) -> Vec<i64> {
        self.view().rows().iter().map(|row| row.id.0).collect()
    }

    /// Whether the line under the post says replies follow.
    fn divider(&self) -> Option<bool> {
        self.view()
            .rows()
            .iter()
            .find_map(|row| match &row.content {
                crate::telegram::envelope::MessageContent::Action(action) => match **action {
                    ServiceAction::ThreadDivider { with_comments } => Some(with_comments),
                    _ => None,
                },
                _ => None,
            })
    }
}

#[test]
fn reaching_the_start_is_not_an_error_and_the_post_heads_the_comments() {
    let mut thread = Thread::open(vec![message(ROOT, 0, "the post")]);
    let ask = thread.last_history_request();
    assert_eq!(ask["chat_id"], GROUP, "the replies' own chat");
    assert_eq!(ask["message_id"], ROOT);
    thread.tdlib_history(vec![message(503, 0, "b"), message(502, 0, "a")]);
    thread
        .driver
        .fetch_thread_history()
        .unwrap()
        .expect("older");
    thread.tdlib_history(Vec::new());
    assert_eq!(thread.view().status, ThreadStatus::Ready);
    assert_ne!(thread.view().history.older, OlderEnd::Failed);
    assert!(thread.view().history.loaded_complete());
    let ids = thread.row_ids();
    assert_eq!(ids[0], ROOT);
    assert_eq!(&ids[2..], &[502, 503]);
    assert_eq!(thread.divider(), Some(true));
}

#[test]
fn every_part_of_an_album_post_heads_the_comments() {
    let root = vec![message(ROOT + 1, 9, "second"), message(ROOT, 9, "first")];
    let mut thread = Thread::open(root);
    thread.tdlib_history(vec![message(510, 0, "a")]);
    thread
        .driver
        .fetch_thread_history()
        .unwrap()
        .expect("older");
    thread.tdlib_history(Vec::new());
    let ids = thread.row_ids();
    assert_eq!(&ids[..2], &[ROOT, ROOT + 1]);
    assert_eq!(ids.last(), Some(&510));
}

#[test]
fn a_post_with_no_comments_shows_the_post_and_says_so() {
    let mut thread = Thread::open(vec![message(ROOT, 0, "the post")]);
    thread.tdlib_history(Vec::new());
    assert_eq!(thread.view().status, ThreadStatus::Ready);
    assert_eq!(thread.row_ids()[0], ROOT);
    assert_eq!(thread.divider(), Some(false));
}

#[test]
fn a_real_error_keeps_the_comments_and_retry_loads_the_rest() {
    let mut thread = Thread::open(vec![message(ROOT, 0, "the post")]);
    thread.tdlib_history(vec![message(503, 0, "b"), message(502, 0, "a")]);
    thread
        .driver
        .fetch_thread_history()
        .unwrap()
        .expect("older");
    let ask = thread.last_history_request();
    thread.take(
        json!({"@type": "error", "@extra": ask["@extra"], "code": 500,
        "message": "Internal server error"}),
    );
    assert_eq!(thread.view().history.older, OlderEnd::Failed);
    assert_eq!(thread.row_ids(), vec![502, 503], "the comments stay");
    thread.driver.retry_thread_older().unwrap().expect("retry");
    thread.tdlib_history(Vec::new());
    assert_eq!(thread.row_ids()[0], ROOT);
}
