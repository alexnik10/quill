//! Connect-driver tests: the automatic spam mark (TDLib 1.8.72) parses from
//! `chat` and `updateChatIsMarkedAsSpam`, and "Not spam" sends one
//! `markChatAsNotSpam` per chat until it is answered.
use super::super::super::*;
use super::super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, RequestId};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use crate::telegram::envelope::{ChatListPayload, ChatsPayload, EnvelopePayload};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const SPAM: ChatId = ChatId(7);
const CLEAN: ChatId = ChatId(8);

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    _dir: std::path::PathBuf,
}

fn new_chat(id: i64, spam: bool) -> String {
    format!(
        r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"C{id}","type":{{"@type":"chatTypePrivate","user_id":{id}}},"unread_count":0,"is_marked_as_spam":{spam}}}}}"#
    )
}

fn spam_update(id: i64, spam: bool) -> String {
    format!(r#"{{"@type":"updateChatIsMarkedAsSpam","chat_id":{id},"is_marked_as_spam":{spam}}}"#)
}

impl Rig {
    /// Signed in, with private chat 7 marked as spam and chat 8 not.
    fn new() -> Self {
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &sink, &seq);
        let mut rig = Self {
            driver,
            recorder,
            seq,
            sink,
            _dir: dir,
        };
        rig.ingest(&new_chat(SPAM.0, true));
        rig.ingest(&new_chat(CLEAN.0, false));
        rig
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.sink).unwrap())
            .unwrap();
    }

    fn sent(&self) -> Vec<Value> {
        self.recorder
            .snapshot()
            .into_iter()
            .map(|j| serde_json::from_str::<Value>(&j).unwrap())
            .filter(|v| v["@type"] == "markChatAsNotSpam")
            .collect()
    }

    fn marked(&self, chat: ChatId) -> bool {
        self.driver.session.chats[&chat.0].is_marked_as_spam
    }
}

fn parse(json: &str) -> EnvelopePayload {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    copy_and_parse(json, &AtomicU64::new(0), &sink)
        .unwrap()
        .envelope
        .payload
}

#[test]
fn the_mark_parses_from_the_chat_and_its_update() {
    let EnvelopePayload::Chats(ChatsPayload::UpdateNewChat {
        is_marked_as_spam, ..
    }) = parse(&new_chat(7, true))
    else {
        panic!("a new chat");
    };
    assert!(is_marked_as_spam);
    let EnvelopePayload::Chats(ChatsPayload::UpdateNewChat {
        is_marked_as_spam, ..
    }) = parse(
        r#"{"@type":"updateNewChat","chat":{"id":9,"title":"C","type":{"@type":"chatTypePrivate","user_id":9}}}"#,
    )
    else {
        panic!("a new chat");
    };
    assert!(!is_marked_as_spam, "an absent field is no mark");
    assert_eq!(
        parse(&spam_update(7, false)),
        EnvelopePayload::ChatList(ChatListPayload::UpdateChatIsMarkedAsSpam {
            chat_id: ChatId(7),
            is_marked_as_spam: false,
        })
    );
}

#[test]
fn the_update_sets_and_clears_the_mark() {
    let mut rig = Rig::new();
    assert!(rig.marked(SPAM));
    assert!(rig.driver.session.shows_auto_spam_bar(SPAM));
    rig.ingest(&spam_update(SPAM.0, false));
    assert!(!rig.marked(SPAM));
    assert!(!rig.driver.session.shows_auto_spam_bar(SPAM));
    rig.ingest(&spam_update(CLEAN.0, true));
    assert!(rig.marked(CLEAN));
}

/// tdesktop's order: a blocked user, a contact, and a bot-invite or
/// join-request bar show no spam bar; a stranger's add/block bar gives way.
#[test]
fn the_bar_follows_tdesktops_precedence() {
    let mut rig = Rig::new();
    rig.ingest(
        r#"{"@type":"updateChatActionBar","chat_id":7,"action_bar":{"@type":"chatActionBarReportAddBlock","can_unarchive":true,"distance":-1}}"#,
    );
    assert!(rig.driver.session.shows_auto_spam_bar(SPAM));
    rig.ingest(
        r#"{"@type":"updateChatActionBar","chat_id":7,"action_bar":{"@type":"chatActionBarJoinRequest","title":"G","is_channel":false,"request_date":1}}"#,
    );
    assert!(!rig.driver.session.shows_auto_spam_bar(SPAM));
    rig.ingest(r#"{"@type":"updateChatActionBar","chat_id":7,"action_bar":null}"#);
    assert!(rig.driver.session.shows_auto_spam_bar(SPAM));
    rig.ingest(
        r#"{"@type":"updateChatBlockList","chat_id":7,"block_list":{"@type":"blockListMain"}}"#,
    );
    assert!(!rig.driver.session.shows_auto_spam_bar(SPAM));
    rig.ingest(r#"{"@type":"updateChatBlockList","chat_id":7,"block_list":null}"#);
    rig.ingest(
        r#"{"@type":"updateUser","user":{"@type":"user","id":7,"first_name":"A","last_name":"","is_contact":true,"type":{"@type":"userTypeRegular"}}}"#,
    );
    assert!(!rig.driver.session.shows_auto_spam_bar(SPAM));
}

#[test]
fn a_second_press_while_one_is_out_sends_nothing() {
    let mut rig = Rig::new();
    let first = rig.driver.mark_chat_as_not_spam(SPAM).unwrap();
    assert!(first.is_some());
    assert!(rig.driver.session.not_spam_asked(SPAM));
    assert_eq!(rig.driver.mark_chat_as_not_spam(SPAM), Ok(None));
    let sent = rig.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["chat_id"], SPAM.0);
    assert!(!rig.driver.session.not_spam_asked(CLEAN));
}

#[test]
fn an_unmarked_chat_sends_nothing() {
    let mut rig = Rig::new();
    assert_eq!(rig.driver.mark_chat_as_not_spam(CLEAN), Ok(None));
    assert!(rig.sent().is_empty());
}

#[test]
fn the_answer_ends_the_request_and_the_update_drops_the_mark() {
    let mut rig = Rig::new();
    let RequestId(extra) = rig.driver.mark_chat_as_not_spam(SPAM).unwrap().unwrap();
    rig.ingest(&spam_update(SPAM.0, false));
    rig.ingest(&format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#));
    assert!(!rig.driver.session.not_spam_asked(SPAM));
    assert!(!rig.marked(SPAM));
    assert_eq!(rig.driver.mark_chat_as_not_spam(SPAM), Ok(None));
}

#[test]
fn a_refusal_ends_the_request_and_keeps_the_mark() {
    let mut rig = Rig::new();
    let RequestId(extra) = rig.driver.mark_chat_as_not_spam(SPAM).unwrap().unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"CHAT_INVALID"}}"#
    ));
    assert!(!rig.driver.session.not_spam_asked(SPAM));
    assert!(rig.marked(SPAM));
    assert!(rig.driver.mark_chat_as_not_spam(SPAM).unwrap().is_some());
    assert_eq!(rig.sent().len(), 2, "pressed again after the refusal");
}

#[test]
fn a_send_that_fails_holds_nothing() {
    let mut rig = Rig::new();
    rig.recorder.refuse(Some("markChatAsNotSpam"));
    assert!(rig.driver.mark_chat_as_not_spam(SPAM).is_err());
    assert!(!rig.driver.session.not_spam_asked(SPAM));
}
