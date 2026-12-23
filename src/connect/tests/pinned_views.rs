//! A new pin reaches whichever pinned list a view shows next: the update
//! names no topic.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, TopicId};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const FORUM: ChatId = ChatId(16);
const BOT: ChatId = ChatId(51);
const OLD: i64 = 50;
const NEW: i64 = 60;

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    dyn_sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    served: usize,
    pins: Vec<i64>,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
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
            served: 0,
            pins: vec![OLD],
            dir,
        }
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.dyn_sink).unwrap())
            .unwrap();
    }

    /// Every pinned search not yet answered gets the pins there are now.
    fn serve_pins(&mut self) {
        loop {
            let sent = self.recorder.snapshot();
            if sent.len() == self.served {
                return;
            }
            let asked: Vec<Value> = sent[self.served..]
                .iter()
                .map(|j| serde_json::from_str(j).unwrap())
                .filter(|v: &Value| v["filter"]["@type"] == "searchMessagesFilterPinned")
                .collect();
            self.served = sent.len();
            for ask in asked {
                let messages: Vec<Value> = self
                    .pins
                    .iter()
                    .map(|id| {
                        json!({"id": id, "chat_id": ask["chat_id"], "content": {"@type": "messageText",
                            "text": {"@type": "formattedText", "text": "p", "entities": []}}})
                    })
                    .collect();
                self.ingest(
                    &json!({"@type": "foundChatMessages", "@extra": ask["@extra"],
                        "total_count": messages.len(), "messages": messages,
                        "next_from_message_id": 0})
                    .to_string(),
                );
            }
        }
    }

    fn pin(&mut self, chat: ChatId) {
        self.pins.insert(0, NEW);
        self.ingest(&format!(
            r#"{{"@type":"updateMessageIsPinned","chat_id":{},"message_id":{NEW},"is_pinned":true}}"#,
            chat.0
        ));
        self.serve_pins();
    }

    /// What the frame does, then the list the view in place shows.
    fn shown(&mut self, chat: ChatId) -> Vec<i64> {
        self.driver.sync_shown_pins();
        self.serve_pins();
        let topic = self.driver.session.pinned_topic(chat);
        self.driver
            .session
            .messages
            .pinned_data(chat.0, topic)
            .into_iter()
            .flatten()
            .map(|message| message.id.0)
            .collect()
    }

    fn forum() -> Self {
        let mut rig = Self::new();
        rig.ingest(r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":16,"is_forum":true}}"#);
        rig.ingest(r#"{"@type":"updateNewChat","chat":{"id":16,"title":"F","type":{"@type":"chatTypeSupergroup","supergroup_id":16,"is_channel":false},"unread_count":0}}"#);
        rig.driver.select_chat(FORUM).unwrap();
        rig.serve_pins();
        rig
    }
}

#[test]
fn a_pin_made_in_a_topic_is_in_the_whole_chats_list() {
    let mut rig = Rig::forum();
    assert_eq!(rig.shown(FORUM), [OLD]);
    rig.driver.select_topic(3).unwrap();
    assert_eq!(rig.shown(FORUM), [OLD]);
    rig.pin(FORUM);
    assert_eq!(rig.shown(FORUM), [NEW, OLD], "the topic's list");
    rig.driver.deselect_topic();
    assert_eq!(rig.driver.session.pinned_topic(FORUM), TopicId::None);
    assert_eq!(rig.shown(FORUM), [NEW, OLD], "the whole chat's list");
}

#[test]
fn a_pin_reaches_a_window_on_the_whole_chat_while_a_topic_is_open() {
    let mut rig = Rig::forum();
    rig.driver.select_topic(3).unwrap();
    rig.driver.open_chat_window(FORUM).unwrap();
    rig.serve_pins();
    rig.pin(FORUM);
    let window = |rig: &mut Rig| {
        rig.driver.session.enter_view(Some(FORUM));
        let shown = rig.shown(FORUM);
        rig.driver.session.enter_view(None);
        shown
    };
    assert_eq!(window(&mut rig), [NEW, OLD]);
}

#[test]
fn a_pin_made_in_a_bot_chats_topic_is_in_the_whole_chats_list() {
    let mut rig = Rig::new();
    rig.ingest(r#"{"@type":"updateUser","user":{"id":51,"first_name":"Bot","type":{"@type":"userTypeBot","can_be_edited":false,"can_join_groups":false,"can_read_all_group_messages":false,"has_main_web_app":false,"has_topics":true,"allows_users_to_create_topics":true,"can_manage_bots":false,"is_inline":false,"inline_query_placeholder":"","supports_guest_queries":false,"is_guard":false,"need_location":false,"can_connect_to_business":false,"can_be_added_to_attachment_menu":false,"active_user_count":0}}}"#);
    rig.ingest(r#"{"@type":"updateNewChat","chat":{"id":51,"title":"Bot","type":{"@type":"chatTypePrivate","user_id":51},"unread_count":0}}"#);
    rig.driver.select_chat(BOT).unwrap();
    rig.serve_pins();
    rig.driver.select_topic(3).unwrap();
    assert_eq!(rig.shown(BOT), [OLD]);
    rig.pin(BOT);
    rig.driver.deselect_topic();
    assert_eq!(rig.shown(BOT), [NEW, OLD]);
}
