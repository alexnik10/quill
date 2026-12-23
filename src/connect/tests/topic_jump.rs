//! Jumping to a message that sits in a forum topic. A small server answers
//! whatever the driver asks, so these say what the view ends up showing and
//! not which requests got it there.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::ChatSearchJump;
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const FORUM: i64 = 16;
/// The topic with the old message the jumps go to.
const TOPIC: i32 = 3;
const OTHER_TOPIC: i32 = 7;
const OLD: i64 = 1_001;
const RECENT: i64 = 1_095;

struct World {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    dyn_sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    served: usize,
    dir: std::path::PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The forum's messages: topic 3 holds 1000..1100, topic 7 holds
/// 2000..2100, so the chat's latest page is topic 7's alone.
fn topic_of(id: i64) -> i32 {
    if id < 2_000 { TOPIC } else { OTHER_TOPIC }
}

fn all_ids() -> Vec<i64> {
    (1_000..1_100).chain(2_000..2_100).collect()
}

fn message(id: i64) -> Value {
    json!({"@type": "message", "id": id, "chat_id": FORUM, "is_outgoing": false,
        "topic_id": {"@type": "messageTopicForum", "forum_topic_id": topic_of(id)},
        "content": {"@type": "messageText",
            "text": {"@type": "formattedText", "text": "m", "entities": []}}})
}

/// TDLib's window: newest first, `offset` rows newer than `from`.
fn page(ids: Vec<i64>, from: i64, offset: i64, limit: i64) -> Vec<Value> {
    let mut ids = ids;
    ids.sort_unstable_by(|a, b| b.cmp(a));
    let start = if from == 0 {
        0
    } else {
        let at = ids.iter().position(|id| *id <= from).unwrap_or(ids.len());
        (at as i64 + offset).max(0) as usize
    };
    ids.into_iter()
        .skip(start)
        .take(limit as usize)
        .map(message)
        .collect()
}

impl World {
    fn new() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let dyn_sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
        let mut world = Self {
            driver,
            recorder,
            dyn_sink,
            seq,
            served: 0,
            dir,
        };
        world.ingest(
            &json!({"@type": "updateNewChat", "chat": {"id": FORUM, "title": "F",
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": FORUM, "is_channel": false},
            "unread_count": 0}}),
        );
        world.ingest(&json!({"@type": "updateSupergroup",
            "supergroup": {"@type": "supergroup", "id": FORUM, "is_forum": true}}));
        world
    }

    /// The forum open with `topic`'s latest page loaded.
    fn in_topic(topic: i32) -> Self {
        let mut world = Self::new();
        world.driver.select_chat(ChatId(FORUM)).unwrap();
        world.driver.select_topic(topic).unwrap();
        world.serve();
        world
    }

    fn ingest(&mut self, value: &Value) {
        let parsed = copy_and_parse(&value.to_string(), &self.seq, &self.dyn_sink).unwrap();
        self.driver.ingest(parsed).unwrap();
    }

    /// Answer every history and message request not answered yet.
    fn serve(&mut self) {
        loop {
            // What the window's frame does: move the view for a jump that
            // waits for it.
            self.driver.advance_jump().unwrap();
            let sent = self.recorder.snapshot();
            let Some(raw) = sent.get(self.served) else {
                return;
            };
            self.served += 1;
            let ask: Value = serde_json::from_str(raw).unwrap();
            let number = |key: &str| ask[key].as_i64().unwrap_or(0);
            let (from, offset, limit) =
                (number("from_message_id"), number("offset"), number("limit"));
            let topic = ask["topic_id"]["forum_topic_id"]
                .as_i64()
                .or_else(|| ask["forum_topic_id"].as_i64());
            let in_topic = || {
                all_ids()
                    .into_iter()
                    .filter(|id| topic.is_none_or(|t| i64::from(topic_of(*id)) == t))
                    .collect::<Vec<_>>()
            };
            let answer = match ask["@type"].as_str().unwrap_or_default() {
                "getMessage" | "getMessageLocally" => message(number("message_id")),
                "getChatHistory" => {
                    let rows = page(all_ids(), from, offset, limit);
                    json!({"@type": "messages", "total_count": rows.len(), "messages": rows})
                }
                "getForumTopicHistory" => {
                    let rows = page(in_topic(), from, offset, limit);
                    json!({"@type": "messages", "total_count": rows.len(), "messages": rows})
                }
                "searchChatMessages" if topic.is_some() => {
                    let rows = page(in_topic(), from, offset, limit);
                    let next = rows.last().and_then(|row| row["id"].as_i64()).unwrap_or(0);
                    json!({"@type": "foundChatMessages", "total_count": 100,
                        "messages": rows, "next_from_message_id": next})
                }
                _ => continue,
            };
            let mut answer = answer;
            answer["@extra"] = ask["@extra"].clone();
            self.ingest(&answer);
        }
    }

    /// The view shows `id` in `topic`, ready to scroll to and highlight it.
    fn assert_landed(&self, topic: i32, id: i64) {
        let session = &self.driver.session;
        assert_eq!(session.open_chat_id(), Some(ChatId(FORUM)), "the chat");
        assert_eq!(session.open_forum_topic(), Some(topic), "the topic");
        assert!(
            session
                .shown_history(ChatId(FORUM))
                .is_some_and(|rows| rows.get(&id).is_some()),
            "message {id} is in the rows the view draws"
        );
        assert_eq!(
            session.search.chat_search.jump,
            ChatSearchJump::Ready {
                message_id: MessageId(id)
            }
        );
    }
}

/// Reply headers, pinned bar, date and in-chat search, shared media, the
/// media viewer and the player all jump in the open view like this.
#[test]
fn a_loaded_message_of_the_open_topic_is_jumped_to_in_place() {
    let mut w = World::in_topic(TOPIC);
    let before = w.recorder.snapshot().len();
    w.driver
        .jump_to_chat_search_message(MessageId(RECENT))
        .unwrap();
    let asked = w.recorder.snapshot().split_off(before);
    w.serve();
    w.assert_landed(TOPIC, RECENT);
    assert!(
        !asked.iter().any(|sent| sent.contains("getChatHistory")),
        "the message is on screen: nothing to load"
    );
}

#[test]
fn an_old_message_of_the_open_topic_is_loaded_and_jumped_to() {
    let mut w = World::in_topic(TOPIC);
    w.driver
        .jump_to_chat_search_message(MessageId(OLD))
        .unwrap();
    w.serve();
    w.assert_landed(TOPIC, OLD);
}

#[test]
fn a_message_of_another_topic_opens_that_topic() {
    let mut w = World::in_topic(OTHER_TOPIC);
    w.driver
        .jump_to_chat_search_message(MessageId(OLD))
        .unwrap();
    w.serve();
    w.assert_landed(TOPIC, OLD);
}

/// "Go To Message" and the viewer's "Show in chat" from another chat.
#[test]
fn a_message_of_a_closed_forum_opens_its_topic() {
    let mut w = World::new();
    w.driver
        .select_chat_open(
            ChatId(FORUM),
            crate::state::HistoryOpen::Message(MessageId(OLD)),
        )
        .unwrap();
    w.serve();
    w.assert_landed(TOPIC, OLD);
}

/// Search results and forward headers.
#[test]
fn a_found_message_opens_its_topic() {
    let mut w = World::new();
    w.driver
        .select_search_message(
            ChatId(FORUM),
            MessageId(OLD),
            crate::composer::DraftContent::Text(String::new()),
            None,
            0,
        )
        .unwrap();
    w.serve();
    w.assert_landed(TOPIC, OLD);
}
