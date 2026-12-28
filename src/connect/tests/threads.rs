//! Connect-driver tests: channel comments and group reply threads
//! (recorded TDLib JSON in, recorded requests out).
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::ThreadStatus;
use crate::telegram::client::copy_and_parse;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn text_message(id: i64, chat: i64, thread: i64, text: &str) -> String {
    format!(
        r#"{{"@type":"message","id":{id},"chat_id":{chat},"is_outgoing":false,"date":1700000000,"topic_id":{{"@type":"messageTopicThread","message_thread_id":{thread}}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}"#
    )
}

fn requests_of(recorder: &RecordingSender, ty: &str) -> Vec<Value> {
    recorder
        .snapshot()
        .into_iter()
        .filter_map(|json| serde_json::from_str::<Value>(&json).ok())
        .filter(|value| value["@type"] == ty)
        .collect()
}

/// Channel 13 with discussion group 14: post 101 -> `getMessageThread` ->
/// chat switch -> `getMessageThreadHistory` -> sends, typing and reads go
/// into the thread -> back.
#[test]
fn comments_thread_open_load_send_and_close() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    for json in [
        r#"{"@type":"updateNewChat","chat":{"id":13,"title":"News","type":{"@type":"chatTypeSupergroup","supergroup_id":13,"is_channel":true},"unread_count":0}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"News chat","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"permissions":{"@type":"chatPermissions","can_send_basic_messages":true},"unread_count":0}}"#,
    ] {
        ingest(&mut driver, json);
    }
    driver.select_chat(ChatId(13)).unwrap();

    // 1. The click sends getMessageThread for the post.
    let extra = driver
        .open_thread(ChatId(13), MessageId(101))
        .unwrap()
        .expect("getMessageThread sent");
    let sent = requests_of(&recorder, "getMessageThread");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["chat_id"], 13);
    assert_eq!(sent[0]["message_id"], 101);
    assert_eq!(sent[0]["@extra"], extra.0.to_string());
    assert_eq!(
        driver.session.threads.thread.as_ref().unwrap().status,
        ThreadStatus::Resolving { request: extra }
    );
    // A second click on the same post does not resend.
    assert_eq!(
        driver.open_thread(ChatId(13), MessageId(101)).unwrap(),
        None
    );

    // 2. The answer lives in the discussion group.
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":501,"reply_info":{{"@type":"messageReplyInfo","reply_count":3,"recent_replier_ids":[{{"@type":"messageSenderUser","user_id":7}}],"last_read_inbox_message_id":502,"last_read_outbox_message_id":0,"last_message_id":504}},"unread_message_count":2,"messages":[{}]}}"#,
            extra.0,
            text_message(501, 14, 501, "the post")
        ),
    );
    {
        let thread = driver.session.threads.thread.as_ref().unwrap();
        assert_eq!(thread.chat_id, ChatId(14));
        assert_eq!(thread.thread_id, 501);
        assert_eq!(thread.status, ThreadStatus::SwitchingChat);
        assert_eq!(thread.subtitle(), "3 comments");
        assert_eq!(thread.unread_anchor, Some(MessageId(502)));
        assert_eq!(thread.root_message().unwrap().id, MessageId(501));
    }
    assert!(driver.thread_needs_start());

    // 3. Switching opens the discussion group and requests the first page
    //    around the read position (two unread comments after 502).
    let page = driver
        .switch_to_thread_chat()
        .unwrap()
        .expect("history page requested");
    assert_eq!(driver.session.open_chat_id(), Some(ChatId(14)));
    assert_eq!(requests_of(&recorder, "closeChat").len(), 1);
    assert_eq!(
        requests_of(&recorder, "openChat").last().unwrap()["chat_id"],
        14
    );
    let history = requests_of(&recorder, "getMessageThreadHistory");
    assert_eq!(history.len(), 1);
    // Asked of the thread root where the replies live (`thread_start.rs`).
    assert_eq!(history[0]["chat_id"], 14);
    assert_eq!(history[0]["message_id"], 501);
    assert_eq!(history[0]["from_message_id"], 502);
    assert_eq!(history[0]["offset"], -25);
    assert_eq!(history[0]["limit"], 50);
    assert!(!driver.thread_needs_start());
    // In flight: no duplicate page.
    assert_eq!(driver.fetch_thread_history().unwrap(), None);

    // 4. The page: newest first, ending at the root.
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":4,"messages":[{},{},{},{}]}}"#,
            page.0,
            text_message(504, 14, 501, "third"),
            text_message(503, 14, 501, "second"),
            text_message(502, 14, 501, "first"),
            text_message(501, 14, 501, "the post"),
        ),
    );
    {
        let thread = driver.session.threads.thread.as_ref().unwrap();
        assert_eq!(thread.status, ThreadStatus::Ready);
        assert!(thread.history.loaded_complete(), "the root ends the thread");
        let ids: Vec<i64> = thread.ordered().iter().map(|m| m.id.0).collect();
        assert_eq!(ids, vec![501, 502, 503, 504]);
    }
    assert_eq!(driver.fetch_thread_history().unwrap(), None);

    // 5. A live reply in the thread appears; an unrelated message does not.
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateNewMessage","message":{}}}"#,
            text_message(505, 14, 501, "live")
        ),
    );
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateNewMessage","message":{}}}"#,
            text_message(600, 14, 600, "elsewhere")
        ),
    );
    {
        let thread = driver.session.threads.thread.as_ref().unwrap();
        assert!(thread.history.messages.contains_key(&505));
        assert!(!thread.history.messages.contains_key(&600));
    }
    // The root's counter follows `updateMessageInteractionInfo`.
    ingest(
        &mut driver,
        r#"{"@type":"updateMessageInteractionInfo","chat_id":13,"message_id":101,"interaction_info":{"@type":"messageInteractionInfo","view_count":9,"forward_count":0,"reply_info":{"@type":"messageReplyInfo","reply_count":4,"recent_replier_ids":[],"last_read_inbox_message_id":502,"last_read_outbox_message_id":0,"last_message_id":505},"reactions":null}}"#,
    );
    assert_eq!(
        driver.session.threads.thread.as_ref().unwrap().reply_count,
        4
    );

    // 6. Sending goes into the thread, replying to the root by default.
    let snap = crate::composer::ComposerSnapshot::capture(
        ChatId(14),
        driver.session.view_generation,
        "my comment",
    );
    driver.send_text_snapshot(&snap).unwrap();
    let send = requests_of(&recorder, "sendMessage");
    let send = send.last().unwrap();
    assert_eq!(send["chat_id"], 14);
    assert_eq!(send["topic_id"]["@type"], "messageTopicThread");
    assert_eq!(send["topic_id"]["message_thread_id"], 501);
    assert_eq!(send["reply_to"]["@type"], "inputMessageReplyToMessage");
    assert_eq!(send["reply_to"]["message_id"], 501);

    // 7. Typing goes into the thread.
    driver
        .sync_outgoing_typing("typing", false, 10_000)
        .unwrap();
    let action = requests_of(&recorder, "sendChatAction");
    let action = action.last().unwrap();
    assert_eq!(action["chat_id"], 14);
    assert_eq!(action["topic_id"]["message_thread_id"], 501);

    // 8. Rows on screen are read as thread history.
    driver
        .view_messages(ChatId(14), &[MessageId(503), MessageId(504)])
        .unwrap();
    let view = requests_of(&recorder, "viewMessages");
    let view = view.last().unwrap();
    assert_eq!(view["chat_id"], 14);
    assert_eq!(view["source"]["@type"], "messageSourceMessageThreadHistory");
    assert_eq!(view["force_read"], true);
    assert_eq!(view["message_ids"], serde_json::json!([503, 504]));

    // 9. Back returns to the channel and drops the thread.
    assert_eq!(driver.close_thread(), Some(ChatId(13)));
    assert!(driver.session.threads.thread.is_none());
    driver.select_chat(ChatId(13)).unwrap();
    assert_eq!(driver.session.open_chat_id(), Some(ChatId(13)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A group message's replies are a thread in the same chat: no chat switch,
/// older pages load until the root, and a failure is shown with a retry.
#[test]
fn group_reply_thread_pages_older_and_fails_with_retry() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Group","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    driver.select_chat(ChatId(14)).unwrap();

    // First attempt fails.
    let extra = driver
        .open_thread(ChatId(14), MessageId(40))
        .unwrap()
        .unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"MESSAGE_THREAD_NOT_FOUND"}}"#,
            extra.0
        ),
    );
    assert!(matches!(
        driver.session.threads.thread.as_ref().unwrap().status,
        ThreadStatus::Failed(_)
    ));
    let extra = driver.retry_thread().unwrap().unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":40,"reply_info":{{"@type":"messageReplyInfo","reply_count":1,"recent_replier_ids":[],"last_read_inbox_message_id":0,"last_read_outbox_message_id":0,"last_message_id":90}},"unread_message_count":0,"messages":[{}]}}"#,
            extra.0,
            text_message(40, 14, 40, "root")
        ),
    );
    let thread = driver.session.threads.thread.as_ref().unwrap();
    assert_eq!(thread.status, ThreadStatus::ChatOpen, "same chat");
    assert!(!thread.is_comments());
    assert_eq!(thread.subtitle(), "1 reply");
    let page = driver
        .start_thread_in_open_chat()
        .unwrap()
        .expect("first page");
    // A page of replies that does not reach the root keeps paging.
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":2,"messages":[{},{}]}}"#,
            page.0,
            text_message(90, 14, 40, "newest"),
            text_message(80, 14, 40, "older"),
        ),
    );
    assert!(
        !driver
            .session
            .threads
            .thread
            .as_ref()
            .unwrap()
            .history
            .loaded_complete()
    );
    let older = driver.fetch_thread_history().unwrap().expect("older page");
    let history = requests_of(&recorder, "getMessageThreadHistory");
    assert_eq!(history.last().unwrap()["from_message_id"], 80);
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":3,"messages":[{}]}}"#,
            older.0,
            text_message(80, 14, 40, "older"),
        ),
    );
    assert!(
        driver
            .session
            .threads
            .thread
            .as_ref()
            .unwrap()
            .history
            .loaded_complete()
    );
    // Closing in the same chat needs no chat switch.
    assert_eq!(driver.close_thread(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A failed older page of a ready thread waits instead of being asked for
/// again on every render.
#[test]
fn failed_older_thread_page_is_not_asked_again() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Group","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    driver.select_chat(ChatId(14)).unwrap();
    let extra = driver
        .open_thread(ChatId(14), MessageId(40))
        .unwrap()
        .unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":40,"reply_info":{{"@type":"messageReplyInfo","reply_count":1,"recent_replier_ids":[],"last_read_inbox_message_id":0,"last_read_outbox_message_id":0,"last_message_id":90}},"unread_message_count":0,"messages":[{}]}}"#,
            extra.0,
            text_message(40, 14, 40, "root")
        ),
    );
    let page = driver
        .start_thread_in_open_chat()
        .unwrap()
        .expect("first page");
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":2,"messages":[{},{}]}}"#,
            page.0,
            text_message(90, 14, 40, "newest"),
            text_message(80, 14, 40, "older"),
        ),
    );
    let older = driver.fetch_thread_history().unwrap().expect("older page");
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":500,"message":"boom"}}"#,
            older.0
        ),
    );
    let sent = requests_of(&recorder, "getMessageThreadHistory").len();
    assert_eq!(driver.fetch_thread_history().unwrap(), None);
    assert_eq!(
        requests_of(&recorder, "getMessageThreadHistory").len(),
        sent
    );
    // The Retry strip is the way out: it asks for the older page again.
    assert!(driver.retry_thread_older().unwrap().is_some());
    assert_eq!(
        requests_of(&recorder, "getMessageThreadHistory").len(),
        sent + 1
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread opened from a forum topic stays in the topic: sends keep
/// `messageTopicForum` and reply to the thread root.
#[test]
fn forum_topic_thread_routes_sends_into_the_topic() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateNewChat","chat":{"id":16,"title":"Forum","type":{"@type":"chatTypeSupergroup","supergroup_id":16,"is_channel":false},"unread_count":0}}"#,
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":16,"is_forum":true}}"#,
    );
    driver.select_chat(ChatId(16)).unwrap();
    driver.session.select_topic(ChatId(16), 7);
    let extra = driver
        .open_thread(ChatId(16), MessageId(120))
        .unwrap()
        .unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":16,"message_thread_id":120,"reply_info":null,"unread_message_count":0,"messages":[{}]}}"#,
            extra.0,
            text_message(120, 16, 120, "root")
        ),
    );
    driver.start_thread_in_open_chat().unwrap();
    assert_eq!(
        driver
            .session
            .threads
            .thread
            .as_ref()
            .unwrap()
            .forum_topic_id,
        Some(7)
    );
    let send = crate::telegram::requests::send_text(
        crate::ids::RequestId(9),
        ChatId(16),
        Some(crate::ids::TopicId::forum(7)),
        "hi",
        None,
        &crate::composer::SendOptions::default(),
    );
    let routed: Value = serde_json::from_str(&driver.thread_routed(ChatId(16), send)).unwrap();
    assert_eq!(routed["topic_id"]["@type"], "messageTopicForum");
    assert_eq!(routed["topic_id"]["forum_topic_id"], 7);
    assert_eq!(routed["reply_to"]["message_id"], 120);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Five unread replies: the first page loads around the read position, the
/// window pages forward, and the jump-to-latest button replaces it with the
/// newest page while the stale forward page is dropped.
#[test]
fn unread_thread_opens_at_the_read_position_and_jumps_to_the_latest_replies() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Group","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    driver.select_chat(ChatId(14)).unwrap();
    let extra = driver
        .open_thread(ChatId(14), MessageId(40))
        .unwrap()
        .unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":40,"reply_info":{{"@type":"messageReplyInfo","reply_count":9,"recent_replier_ids":[],"last_read_inbox_message_id":44,"last_read_outbox_message_id":0,"last_message_id":49}},"unread_message_count":5,"messages":[{}]}}"#,
            extra.0,
            text_message(40, 14, 40, "root")
        ),
    );
    // 1. The first page is requested around the last read reply.
    let page = driver
        .start_thread_in_open_chat()
        .unwrap()
        .expect("first page");
    let history = requests_of(&recorder, "getMessageThreadHistory");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["from_message_id"], 44);
    assert_eq!(history[0]["offset"], -25);
    assert_eq!(history[0]["limit"], 50);
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":4,"messages":[{},{},{},{}]}}"#,
            page.0,
            text_message(46, 14, 40, "d"),
            text_message(45, 14, 40, "c"),
            text_message(44, 14, 40, "b"),
            text_message(43, 14, 40, "a"),
        ),
    );
    assert!(
        driver
            .session
            .threads
            .thread
            .as_ref()
            .unwrap()
            .history
            .has_newer()
    );
    assert!(!driver.thread_needs_reload());

    // 2. Scrolling down pages forward from the newest loaded reply; one
    //    request at a time.
    let newer = driver
        .fetch_thread_history_newer()
        .unwrap()
        .expect("newer page");
    let history = requests_of(&recorder, "getMessageThreadHistory");
    assert_eq!(history.len(), 2);
    assert_eq!(history[1]["from_message_id"], 46);
    assert_eq!(history[1]["offset"], -49);
    assert_eq!(history[1]["limit"], 50);
    assert_eq!(driver.fetch_thread_history_newer().unwrap(), None);

    // 3. Jump to latest: the window is replaced and the newest page
    //    requested; the forward page still in flight is dropped.
    let latest = driver
        .thread_jump_to_latest()
        .unwrap()
        .expect("newest page requested");
    let history = requests_of(&recorder, "getMessageThreadHistory");
    assert_eq!(history.len(), 3);
    assert_eq!(history[2]["from_message_id"], 0);
    assert_eq!(history[2]["offset"], 0);
    {
        let thread = driver.session.threads.thread.as_ref().unwrap();
        assert_eq!(thread.unread_anchor, None);
        assert!(!thread.history.has_newer());
        assert_eq!(thread.history.window_epoch, 1);
    }
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":2,"messages":[{},{}]}}"#,
            newer.0,
            text_message(48, 14, 40, "stale"),
            text_message(47, 14, 40, "stale"),
        ),
    );
    assert!(
        !driver
            .session
            .threads
            .thread
            .as_ref()
            .unwrap()
            .history
            .messages
            .contains_key(&48),
        "stale forward page dropped"
    );
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":3,"messages":[{},{},{}]}}"#,
            latest.0,
            text_message(49, 14, 40, "newest"),
            text_message(48, 14, 40, "d"),
            text_message(47, 14, 40, "c"),
        ),
    );
    {
        let thread = driver.session.threads.thread.as_ref().unwrap();
        let ids: Vec<i64> = thread.ordered().iter().map(|m| m.id.0).collect();
        assert_eq!(ids, vec![47, 48, 49]);
        assert!(!thread.history.has_newer());
        assert_eq!(thread.history.next_from_message_id, MessageId(47));
    }
    // With the newest replies shown, the button only scrolls.
    assert_eq!(driver.thread_jump_to_latest().unwrap(), None);
    // Viewing the newest rows reads the thread down to zero.
    driver
        .view_messages(ChatId(14), &[MessageId(48), MessageId(49)])
        .unwrap();
    let view = requests_of(&recorder, "viewMessages");
    assert_eq!(
        view.last().unwrap()["source"]["@type"],
        "messageSourceMessageThreadHistory"
    );
    assert_eq!(
        driver.session.threads.thread.as_ref().unwrap().unread_count,
        0
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A first page that cannot be sent leaves the thread `Failed` (drawn with
/// its retry), not `LoadingHistory` with nothing in flight.
#[test]
fn a_first_page_that_cannot_be_sent_fails_the_thread() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    ingest(
        &mut driver,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Group","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    );
    driver.select_chat(ChatId(14)).unwrap();
    let extra = driver
        .open_thread(ChatId(14), MessageId(40))
        .unwrap()
        .unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":40,"reply_info":{{"@type":"messageReplyInfo","reply_count":1,"recent_replier_ids":[],"last_read_inbox_message_id":0,"last_read_outbox_message_id":0,"last_message_id":90}},"unread_message_count":0,"messages":[{}]}}"#,
            extra.0,
            text_message(40, 14, 40, "root")
        ),
    );
    recorder.refuse(Some("getMessageThreadHistory"));
    assert!(driver.start_thread_in_open_chat().is_err());
    let thread = driver.session.threads.thread.as_ref().unwrap();
    assert!(matches!(thread.status, ThreadStatus::Failed(_)));
    assert!(!driver.thread_needs_start(), "no per-frame resend");

    // A sent page carries its request id.
    recorder.refuse(None);
    let extra = driver.retry_thread().unwrap().unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":40,"reply_info":{{"@type":"messageReplyInfo","reply_count":1,"recent_replier_ids":[],"last_read_inbox_message_id":0,"last_read_outbox_message_id":0,"last_message_id":90}},"unread_message_count":0,"messages":[{}]}}"#,
            extra.0,
            text_message(40, 14, 40, "root")
        ),
    );
    let page = driver.start_thread_in_open_chat().unwrap().unwrap();
    let thread = driver.session.threads.thread.as_ref().unwrap();
    assert_eq!(thread.status, ThreadStatus::LoadingHistory);
    assert!(
        thread.takes_older_page(page),
        "the window's older end holds the request"
    );
    drop(dir);
}
