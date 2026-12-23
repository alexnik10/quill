//! A forum brought back after a restart (a restored chat window, or one
//! opened while the account is still loading): whatever order the pieces
//! arrive in, its topics are asked for and listed, and it is never "listed"
//! with no topic. And an answer about one topic never brings back unread
//! messages that were read since it was asked.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{AccountKey, ChatId};
use crate::platform::MemorySecretStore;
use crate::state::Session;
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

// The chat id TDLib gives supergroup 16.
const FORUM: i64 = -1_000_000_000_016;

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    answered: usize,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new() -> Self {
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let session = Session::new(AccountKey::primary(), sink.clone());
        let driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
        Self {
            driver,
            recorder,
            seq: AtomicU64::new(0),
            sink,
            answered: 0,
            dir,
        }
    }

    fn ingest(&mut self, value: &Value) {
        let parsed = copy_and_parse(&value.to_string(), &self.seq, &self.sink).unwrap();
        self.driver.ingest(parsed).unwrap();
    }

    fn sent(&self, kind: &str) -> Vec<Value> {
        self.recorder
            .snapshot()
            .iter()
            .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
            .filter(|ask| ask["@type"] == kind)
            .collect()
    }

    fn step(&mut self, step: Step) {
        match step {
            Step::Ready => self.ingest(&json!({"@type": "updateAuthorizationState",
                "authorization_state": {"@type": "authorizationStateReady"}})),
            Step::Supergroup => self.ingest(&json!({"@type": "updateSupergroup",
                "supergroup": {"@type": "supergroup", "id": 16, "is_forum": true,
                    "status": {"@type": "chatMemberStatusMember"}}})),
            Step::Chat => self.ingest(&json!({"@type": "updateNewChat",
                "chat": {"id": FORUM, "title": "F", "view_as_topics": true, "unread_count": 0,
                    "type": {"@type": "chatTypeSupergroup", "supergroup_id": 16,
                        "is_channel": false}}})),
            Step::Position => self.ingest(&json!({"@type": "updateChatPosition",
                "chat_id": FORUM, "position": {"@type": "chatPosition",
                    "list": {"@type": "chatListMain"}, "order": "9", "is_pinned": false}})),
            // A restored chat window opens its chat as soon as it is known.
            Step::Window => {
                let _ = self.driver.open_chat_window(ChatId(FORUM));
            }
        }
    }

    /// Answer the topic list asks not yet answered.
    fn answer_topics(&mut self) {
        let asks = self.sent("getForumTopics");
        for ask in asks.iter().skip(self.answered) {
            self.ingest(&json!({"@type": "forumTopics", "@extra": ask["@extra"],
                "total_count": 1, "topics": [topic(3, 10, 10, 0)],
                "next_offset_date": 0, "next_offset_message_id": 0,
                "next_offset_forum_topic_id": 0}));
        }
        self.answered = asks.len();
    }

    fn assert_never_listed_empty(&self, after: &[Step]) {
        let listed = self.driver.session.threads.forum_topics.get(&FORUM);
        assert!(
            listed.is_none_or(|topics| !topics.is_empty()),
            "\"No topics yet\" after {after:?}"
        );
    }

    fn unread(&self) -> i32 {
        self.driver
            .session
            .threads
            .forum_topics
            .topic(FORUM, 3)
            .expect("listed")
            .unread_count
    }
}

fn topic(id: i32, read: i64, last: i64, unread: i32) -> Value {
    json!({"@type": "forumTopic", "info": {"@type": "forumTopicInfo", "chat_id": FORUM,
        "forum_topic_id": id, "name": "T",
        "icon": {"@type": "forumTopicIcon", "color": 1, "custom_emoji_id": "0"},
        "is_general": false, "is_closed": false, "is_hidden": false},
        "order": "1", "is_pinned": false, "unread_count": unread,
        "last_read_inbox_message_id": read,
        "last_message": {"@type": "message", "id": last, "chat_id": FORUM,
            "is_outgoing": true, "date": 1,
            "topic_id": {"@type": "messageTopicForum", "forum_topic_id": id},
            "content": {"@type": "messageText",
                "text": {"@type": "formattedText", "text": "m", "entities": []}}},
        "notification_settings": {"@type": "chatNotificationSettings",
            "use_default_mute_for": true, "mute_for": 0}})
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Ready,
    Supergroup,
    Chat,
    Position,
    Window,
}

fn orders(steps: &[Step]) -> Vec<Vec<Step>> {
    if steps.is_empty() {
        return vec![Vec::new()];
    }
    steps
        .iter()
        .flat_map(|first| {
            let rest: Vec<Step> = steps.iter().copied().filter(|s| s != first).collect();
            orders(&rest).into_iter().map(move |mut order| {
                order.insert(0, *first);
                order
            })
        })
        .collect()
}

#[test]
fn every_start_order_ends_with_the_topics_listed() {
    let steps = [
        Step::Ready,
        Step::Supergroup,
        Step::Chat,
        Step::Position,
        Step::Window,
    ];
    for order in orders(&steps) {
        let at = |step| order.iter().position(|s| *s == step);
        // TDLib names a chat before anything can open it, and a client is
        // opened only once the account is ready.
        if at(Step::Window) < at(Step::Chat) || at(Step::Window) < at(Step::Ready) {
            continue;
        }
        // Each answer at once, or all of them last.
        for at_once in [true, false] {
            let mut rig = Rig::new();
            for (ix, step) in order.iter().enumerate() {
                rig.step(*step);
                if at_once {
                    rig.answer_topics();
                }
                rig.assert_never_listed_empty(&order[..=ix]);
            }
            rig.answer_topics();
            let listed = rig.driver.session.threads.forum_topics.get(&FORUM);
            if listed.map(Vec::len) != Some(1) {
                let sent: Vec<String> = rig
                    .recorder
                    .snapshot()
                    .iter()
                    .map(|raw| raw.chars().take(120).collect())
                    .collect();
                panic!("{order:?}, at once {at_once}: {sent:#?}");
            }
        }
    }
}

/// An own message: the topic is asked for while it is sending, the read
/// position moves, and the older answer lands after that.
#[test]
fn a_late_topic_answer_does_not_bring_back_what_was_read() {
    for read_first in [true, false] {
        let mut rig = Rig::new();
        for step in [Step::Ready, Step::Supergroup, Step::Chat, Step::Position] {
            rig.step(step);
        }
        rig.answer_topics();
        rig.ingest(
            &json!({"@type": "updateNewMessage", "message": {"@type": "message",
            "id": 20, "chat_id": FORUM, "is_outgoing": true, "date": 2,
            "topic_id": {"@type": "messageTopicForum", "forum_topic_id": 3},
            "content": {"@type": "messageText",
                "text": {"@type": "formattedText", "text": "mine", "entities": []}}}}),
        );
        let ask = rig
            .sent("getForumTopic")
            .pop()
            .expect("the topic is asked for");
        let read = json!({"@type": "updateForumTopic", "chat_id": FORUM, "forum_topic_id": 3,
            "is_pinned": false, "last_read_inbox_message_id": 20,
            "last_read_outbox_message_id": 0, "unread_mention_count": 0,
            "unread_reaction_count": 0, "unread_poll_vote_count": 0,
            "notification_settings": {"@type": "chatNotificationSettings",
                "use_default_mute_for": true, "mute_for": 0}});
        let mut old = topic(3, 10, 20, 1);
        old["@extra"] = ask["@extra"].clone();
        if read_first {
            rig.ingest(&read);
            rig.ingest(&old);
        } else {
            rig.ingest(&old);
            rig.ingest(&read);
        }
        assert_eq!(rig.unread(), 0, "read first: {read_first}");
    }
}
