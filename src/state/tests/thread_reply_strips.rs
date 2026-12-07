//! Reply strips inside a comment / reply thread: comments reply to the
//! root (TDLib sets `reply_to` on each one), which the thread view leaves
//! out; replies to other comments resolve from the thread's own window.
use super::common::*;
use super::*;

/// A comment in discussion group 14, thread 501. `reply_to` is the raw
/// `messageReplyTo` JSON, or empty for none.
fn comment(id: i64, text: &str, reply_to: &str) -> String {
    let reply = if reply_to.is_empty() {
        String::new()
    } else {
        format!(r#","reply_to":{reply_to}"#)
    };
    format!(
        r#"{{"@type":"message","id":{id},"chat_id":14,"is_outgoing":false,"date":1700000000,"topic_id":{{"@type":"messageTopicThread","message_thread_id":501}}{reply},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}"#
    )
}

fn reply_to(chat: i64, id: i64) -> String {
    format!(
        r#"{{"@type":"messageReplyToMessage","chat_id":{chat},"message_id":{id},"origin_send_date":0}}"#
    )
}

/// Post 101 of channel 13 opened as its comment thread in group 14
/// (thread 501, root loaded), with `comments` as the first page.
fn thread_with(comments: &[String]) -> Session {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let extra = session.begin_thread(ChatId(13), MessageId(101));
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":501,"reply_info":{{"@type":"messageReplyInfo","reply_count":3,"recent_replier_ids":[],"last_read_inbox_message_id":0,"last_read_outbox_message_id":0,"last_message_id":504}},"unread_message_count":0,"messages":[{}]}}"#,
            extra.0,
            comment(501, "root", "")
        ),
    );
    session.open_chat(ChatId(14));
    let page = asked_thread_page(&mut session, 101, 13);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":{},"messages":[{}]}}"#,
            page.0,
            comments.len(),
            comments.join(",")
        ),
    );
    session
}

fn row(session: &Session, id: i64) -> HistoryMessage {
    let thread = session.thread_for_chat(ChatId(14)).expect("thread");
    thread
        .history
        .messages
        .get(&id)
        .cloned()
        .expect("row in the thread window")
}

#[test]
fn a_comment_on_the_root_draws_no_reply_strip_in_its_thread() {
    let quoted = r#"{"@type":"messageReplyToMessage","chat_id":14,"message_id":501,"origin_send_date":0,"quote":{"@type":"textQuote","text":{"@type":"formattedText","text":"root","entities":[]},"position":0,"is_manual":true}}"#;
    let session = thread_with(&[
        comment(505, "on the post itself", &reply_to(13, 101)),
        comment(504, "quoting the post", quoted),
        comment(503, "on a comment", &reply_to(14, 502)),
        comment(502, "on the post", &reply_to(14, 501)),
    ]);
    let thread = session.thread_for_chat(ChatId(14)).expect("thread");
    assert!(thread.hides_reply(&row(&session, 502)), "reply to the root");
    assert!(
        thread.hides_reply(&row(&session, 505)),
        "reply to the channel post the thread opened from"
    );
    assert!(
        !thread.hides_reply(&row(&session, 503)),
        "a reply to another comment keeps its strip"
    );
    assert!(
        !thread.hides_reply(&row(&session, 504)),
        "a quote of the root keeps its strip"
    );
    assert!(
        session.reply_fetch_candidates().is_empty(),
        "nothing to ask for: the root and comment 502 are loaded"
    );
}

#[test]
fn a_reply_to_a_loaded_comment_resolves_from_the_thread_window() {
    let session = thread_with(&[
        comment(503, "agreed", &reply_to(14, 502)),
        comment(502, "first!", &reply_to(14, 501)),
    ]);
    let header = session
        .reply_header(&row(&session, 503))
        .expect("a reply strip");
    assert_eq!(header.state, ReplyTargetView::Ready);
    assert_eq!(header.text, "first!");
    // The root resolves too, wherever a strip to it is drawn (the group's
    // own history).
    let header = session
        .reply_header(&row(&session, 502))
        .expect("a reply strip");
    assert_eq!(header.state, ReplyTargetView::Ready);
    assert_eq!(header.text, "root");
    assert!(session.reply_fetch_candidates().is_empty());
}

#[test]
fn a_reply_to_a_comment_outside_the_thread_window_is_asked_for() {
    let session = thread_with(&[comment(503, "agreed", &reply_to(14, 450))]);
    assert_eq!(
        session.reply_fetch_candidates(),
        vec![(ChatId(14), MessageId(503))]
    );
    let header = session
        .reply_header(&row(&session, 503))
        .expect("a reply strip");
    assert_eq!(header.state, ReplyTargetView::Loading);
}

#[test]
fn a_reply_to_a_deleted_thread_comment_reads_as_deleted_without_fetching() {
    let mut session = thread_with(&[
        comment(503, "agreed", &reply_to(14, 502)),
        comment(502, "first!", &reply_to(14, 501)),
    ]);
    let seq = AtomicU64::new(100);
    let sink = Arc::new(MemorySink::default());
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateDeleteMessages","chat_id":14,"message_ids":[502],"is_permanent":true,"from_cache":false}"#,
    );
    let header = session
        .reply_header(&row(&session, 503))
        .expect("a reply strip");
    assert_eq!(header.state, ReplyTargetView::Deleted);
    assert!(session.reply_fetch_candidates().is_empty());
}

#[test]
fn whitespace_quotes_hide_and_zero_target_ids_stay_visible() {
    let blank_quote = r#"{"@type":"messageReplyToMessage","chat_id":14,"message_id":501,"origin_send_date":0,"quote":{"@type":"textQuote","text":{"@type":"formattedText","text":"   ","entities":[]},"position":0,"is_manual":true}}"#;
    let hidden_origin = r#"{"@type":"messageReplyToMessage","chat_id":0,"message_id":0,"origin":{"@type":"messageOriginHiddenUser","sender_name":"Alex"},"origin_send_date":1700000000}"#;
    let session = thread_with(&[
        comment(503, "external hidden reply", hidden_origin),
        comment(502, "blank quote on root", blank_quote),
    ]);
    let thread = session.thread_for_chat(ChatId(14)).expect("thread");
    assert!(
        thread.hides_reply(&row(&session, 502)),
        "whitespace-only quote renders as a plain reply and should hide on the root"
    );
    assert!(
        !thread.hides_reply(&row(&session, 503)),
        "zero target id must not hide even if thread_id is unresolved"
    );
    let mut unresolved = ThreadView::resolving(ChatId(13), MessageId(101), RequestId(1));
    unresolved.chat_id = ChatId(14);
    assert!(!unresolved.hides_reply(&row(&session, 503)));
}
