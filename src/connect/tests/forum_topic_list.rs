//! Connect-driver tests: a forum's topic list is asked for as soon as the
//! chat is known to be a forum (issue 1689). TDLib sends `updateSupergroup`
//! before the chat it backs (schema `updateSupergroup`).
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::ChatId;
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

/// The chat id of supergroup 16, as TDLib derives it.
const CHAT: i64 = -1_000_000_000_016;

struct Fixture {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    dyn_sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    dir: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    fn new() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink = Arc::new(MemorySink::new());
        let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
        Self {
            driver,
            recorder,
            dyn_sink,
            seq,
            dir,
        }
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.dyn_sink).unwrap())
            .unwrap();
    }

    fn sent(&self, ty: &str) -> Vec<Value> {
        self.recorder
            .snapshot()
            .into_iter()
            .map(|j| serde_json::from_str::<Value>(&j).unwrap())
            .filter(|v| v["@type"] == ty)
            .collect()
    }

    fn supergroup(&mut self, forum: bool) {
        self.ingest(&format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":16,"is_forum":{forum},"status":{{"@type":"chatMemberStatusMember"}}}}}}"#
        ));
    }

    fn new_chat(&mut self) {
        self.ingest(&format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{CHAT},"title":"G","type":{{"@type":"chatTypeSupergroup","supergroup_id":16,"is_channel":false}},"unread_count":0}}}}"#
        ));
    }

    /// The chat enters the main list by way of `update`: `updateChatPosition`
    /// or one of the updates TDLib may send instead of it (schema
    /// `updateChatPosition`).
    fn listed_by(&mut self, update: &str) {
        let position = r#"{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"5","is_pinned":false}"#;
        self.ingest(&match update {
            "updateChatPosition" => {
                format!(r#"{{"@type":"{update}","chat_id":{CHAT},"position":{position}}}"#)
            }
            "updateChatLastMessage" => format!(
                r#"{{"@type":"{update}","chat_id":{CHAT},"last_message":null,"positions":[{position}]}}"#
            ),
            _ => format!(
                r#"{{"@type":"{update}","chat_id":{CHAT},"draft_message":null,"positions":[{position}]}}"#
            ),
        });
    }

    fn topic_requests(&self) -> usize {
        self.sent("getForumTopics").len()
    }

    fn answer_topics(&mut self) {
        let extra = self.sent("getForumTopics")[0]["@extra"]
            .as_str()
            .unwrap()
            .to_owned();
        self.ingest(&format!(
            r#"{{"@type":"forumTopics","@extra":"{extra}","total_count":0,"topics":[],"next_offset_date":0,"next_offset_message_id":0,"next_offset_forum_topic_id":0}}"#
        ));
    }
}

#[test]
fn a_joined_forum_asks_for_its_topics_as_it_enters_the_list() {
    for update in [
        "updateChatPosition",
        "updateChatLastMessage",
        "updateChatDraftMessage",
    ] {
        let mut f = Fixture::new();
        f.supergroup(true);
        f.new_chat();
        f.listed_by(update);
        assert_eq!(f.topic_requests(), 1, "{update}");
        assert_eq!(f.sent("getForumTopics")[0]["chat_id"], CHAT);
        // On its way, then loaded: nothing asks again.
        f.listed_by(update);
        f.supergroup(true);
        f.answer_topics();
        f.listed_by(update);
        f.supergroup(true);
        assert_eq!(f.topic_requests(), 1, "{update} asked twice");
    }
}

/// A forum the account just created or is looking at before joining: opened
/// before it is in any chat list.
#[test]
fn opening_a_forum_that_is_in_no_list_yet_asks_for_its_topics() {
    let mut f = Fixture::new();
    f.supergroup(true);
    f.new_chat();
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    assert_eq!(f.topic_requests(), 1);
    assert!(f.sent("getSupergroup").len() <= 1);
}

#[test]
fn a_forum_learned_from_get_supergroup_asks_for_its_topics_at_once() {
    let mut f = Fixture::new();
    f.new_chat();
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    assert_eq!(f.topic_requests(), 0);
    let extra = f.sent("getSupergroup")[0]["@extra"]
        .as_str()
        .unwrap()
        .to_owned();
    f.ingest(&format!(
        r#"{{"@type":"supergroup","@extra":"{extra}","id":16,"is_forum":true,"status":{{"@type":"chatMemberStatusMember"}}}}"#
    ));
    assert_eq!(f.topic_requests(), 1);
}

#[test]
fn switching_topics_on_in_an_open_group_asks_for_them() {
    let mut f = Fixture::new();
    f.supergroup(false);
    f.new_chat();
    f.listed_by("updateChatPosition");
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    assert_eq!(f.topic_requests(), 0);
    f.supergroup(true);
    assert_eq!(f.topic_requests(), 1);
}

#[test]
fn a_group_without_topics_asks_for_none() {
    let mut f = Fixture::new();
    f.supergroup(false);
    f.new_chat();
    for update in ["updateChatPosition", "updateChatLastMessage"] {
        f.listed_by(update);
    }
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    f.supergroup(false);
    assert_eq!(f.topic_requests(), 0);
}

impl Fixture {
    fn membership(&mut self, status: &str) {
        self.ingest(&format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":16,"is_forum":true,"status":{{"@type":"{status}"}}}}}}"#
        ));
    }

    /// A forum not joined yet, open on screen, whose topic list TDLib
    /// refused.
    fn refused_preview() -> Self {
        let mut f = Self::new();
        f.membership("chatMemberStatusLeft");
        f.new_chat();
        f.driver.select_chat(ChatId(CHAT)).unwrap();
        assert_eq!(f.topic_requests(), 1);
        f.refuse_topics();
        f
    }

    fn refuse_topics(&mut self) {
        let extra = self.sent("getForumTopics").last().unwrap()["@extra"]
            .as_str()
            .unwrap()
            .to_owned();
        self.ingest(&format!(
            r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"CHANNEL_PRIVATE"}}"#
        ));
    }
}

#[test]
fn a_refused_topic_list_is_asked_for_again_on_joining() {
    let mut f = Fixture::refused_preview();
    f.membership("chatMemberStatusMember");
    assert_eq!(f.topic_requests(), 2);
    // Once: a refusal to a member waits, like any failed list.
    f.refuse_topics();
    f.membership("chatMemberStatusMember");
    f.listed_by("updateChatPosition");
    assert_eq!(f.topic_requests(), 2);
}

#[test]
fn a_refused_topic_list_is_not_asked_for_again_by_other_updates() {
    let mut f = Fixture::refused_preview();
    for update in [
        "updateChatPosition",
        "updateChatLastMessage",
        "updateChatDraftMessage",
    ] {
        f.listed_by(update);
    }
    f.membership("chatMemberStatusLeft");
    f.ingest(&format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":200,"chat_id":{CHAT},"topic_id":{{"@type":"messageTopicForum","forum_topic_id":3}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"m","entities":[]}}}}}}}}"#
    ));
    assert_eq!(f.topic_requests(), 1);
}
