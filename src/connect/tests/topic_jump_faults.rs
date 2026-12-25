//! A jump that is slow, fails, is lost or is overtaken: the view keeps its
//! rows or can load them, has no hidden gap, and never stays loading.
use super::topic_jump_views::{CHAT, Server, forum_row, forum_rows};
use crate::ids::{ChatId, MessageId};
use crate::state::ChatSearchJump;
use serde_json::{Value, json};

fn shown(s: &Server) -> Vec<i64> {
    s.driver
        .session
        .shown_history(ChatId(s.chat))
        .map(|rows| rows.keys().copied().collect())
        .unwrap_or_default()
}

fn jump(s: &mut Server, id: i64) {
    s.driver
        .jump_to_message_from_outside(MessageId(id))
        .unwrap();
}

/// The last request of `kind`, unanswered.
fn asked(s: &Server, kind: &str) -> Value {
    s.recorder
        .snapshot()
        .iter()
        .rev()
        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
        .find(|ask| ask["@type"] == kind)
        .unwrap_or_else(|| panic!("{kind} was not asked"))
}

fn refuse(s: &mut Server, kind: &str) {
    let ask = asked(s, kind);
    // Answered here, not by the server.
    s.served = s.recorder.snapshot().len();
    s.ingest(&json!({"@type": "error", "@extra": ask["@extra"], "code": 500, "message": "no"}));
}

/// Lets every request still out go unanswered for good.
fn lose(s: &mut Server) {
    s.served = s.recorder.snapshot().len();
    s.ingest(&json!({"@type": "updateConnectionState",
        "state": {"@type": "connectionStateReady"}}));
    let later = crate::clock::Instant::now() + std::time::Duration::from_secs(600);
    s.driver
        .session
        .sweep_stale_requests(later, std::time::Duration::from_secs(1), |_| false);
}

fn loading(s: &Server) -> bool {
    matches!(
        s.driver.session.search.chat_search.jump,
        ChatSearchJump::Loading { .. } | ChatSearchJump::Locating { .. }
    )
}

fn contiguous(ids: &[i64]) -> bool {
    ids.windows(2).all(|pair| pair[1] == pair[0] + 1)
}

/// Point 1: with no live message, more than two newer pages away.
#[test]
fn newer_pages_after_a_jump_reach_the_newest_with_no_live_message() {
    let rows = (1_000..1_300).map(|id| forum_row(id, 3)).collect();
    let mut s = Server::supergroup(true, true, false, rows);
    s.open(Some(3));
    s.outside(1_001);
    for _ in 0..20 {
        s.driver.fetch_topic_history_newer().unwrap();
        s.serve();
    }
    assert_eq!(shown(&s), (1_000..1_300).collect::<Vec<_>>());
}

/// Point 2: a message arriving while the page is out.
#[test]
fn a_live_message_during_a_jump_leaves_no_gap() {
    let mut s = Server::forum();
    s.open(Some(3));
    jump(&mut s, 1_001);
    // The message's topic is known once `getMessage` answers; then the page
    // is asked.
    let ask = asked(&s, "getMessage");
    let mut answer = s.answer(&ask).unwrap();
    answer["@extra"] = ask["@extra"].clone();
    s.served = s.recorder.snapshot().len();
    s.ingest(&answer);
    s.driver.advance_jump().unwrap();
    assert!(loading(&s));
    s.rows.push(forum_row(1_100, 3));
    let live = s.message(1_100).unwrap();
    s.ingest(&json!({"@type": "updateNewMessage", "message": live}));
    s.serve();
    assert!(contiguous(&shown(&s)), "{:?}", shown(&s));
    for _ in 0..20 {
        s.driver.fetch_topic_history_newer().unwrap();
        s.serve();
    }
    assert_eq!(shown(&s), (1_000..=1_100).collect::<Vec<_>>());
}

fn drive_to_page(s: &mut Server, id: i64) {
    jump(s, id);
    let ask = asked(s, "getMessage");
    let mut answer = s.answer(&ask).unwrap();
    answer["@extra"] = ask["@extra"].clone();
    s.served = s.recorder.snapshot().len();
    s.ingest(&answer);
    s.driver.advance_jump().unwrap();
}

/// Point 3: a refused or lost page, and a second jump that fails, leave the
/// rows that were there.
#[test]
fn a_failed_jump_keeps_the_rows_the_view_had() {
    for lost in [false, true] {
        let mut s = Server::forum();
        s.open(Some(3));
        let before = shown(&s);
        drive_to_page(&mut s, 1_001);
        assert_eq!(shown(&s), before, "kept while the page is out");
        if lost {
            lose(&mut s);
        } else {
            refuse(&mut s, "getForumTopicHistory");
        }
        assert_eq!(shown(&s), before, "lost: {lost}");
        assert!(s.driver.settle_missed_jump(), "said, lost: {lost}");
    }
    let mut s = Server::forum();
    s.open(Some(3));
    let before = shown(&s);
    drive_to_page(&mut s, 1_001);
    jump(&mut s, 1_002);
    refuse(&mut s, "getMessage");
    s.serve();
    assert!(!shown(&s).is_empty());
    assert!(before.iter().all(|id| shown(&s).contains(id)));
}

/// A topic the jump opened has no rows to keep: its latest page is asked.
#[test]
fn a_failed_jump_into_an_unloaded_topic_loads_its_latest_messages() {
    let mut s = Server::forum();
    s.open(Some(7));
    drive_to_page(&mut s, 1_001);
    refuse(&mut s, "getForumTopicHistory");
    assert!(s.driver.settle_missed_jump());
    s.serve();
    assert_eq!(shown(&s).last(), Some(&1_099));
}

/// The chat's own history (a group with no topics): 1000..2100.
fn plain() -> Server {
    let rows = (1_000..2_100).map(|id| (id, Value::Null)).collect();
    Server::supergroup(false, false, false, rows)
}

fn answer_with(s: &mut Server, ask: &Value) {
    let mut answer = s.answer(ask).unwrap();
    answer["@extra"] = ask["@extra"].clone();
    s.ingest(&answer);
}

fn main_rows(s: &Server) -> &crate::state::HistoryState {
    s.driver.session.histories.get(&CHAT.0).expect("a history")
}

/// A failed jump there leaves a way to load: the latest page, or Retry.
#[test]
fn a_failed_jump_in_the_chat_history_leaves_a_way_to_load() {
    let mut s = plain();
    s.open(None);
    jump(&mut s, 1_001);
    refuse(&mut s, "getChatHistory");
    assert!(s.driver.settle_missed_jump());
    s.serve();
    assert!(!shown(&s).is_empty() || main_rows(&s).load_failed());
}

/// Recheck 1: the first page of a chat with unread messages is loaded around
/// the read position, with no jump waiting.
#[test]
fn a_chat_with_unread_messages_opens_with_its_messages() {
    let mut s = plain();
    s.ingest(&json!({"@type": "updateChatLastMessage", "chat_id": CHAT.0,
        "last_message": s.message(2_099).unwrap()}));
    s.ingest(&json!({"@type": "updateChatReadInbox", "chat_id": CHAT.0,
        "last_read_inbox_message_id": 1_500, "unread_count": 599}));
    s.open(None);
    assert!(shown(&s).contains(&1_501), "{:?}", shown(&s).first());
}

/// Recheck 4: the late first page does not replace the jump's rows.
#[test]
fn a_late_first_page_does_not_replace_a_jumps_rows() {
    let mut s = plain();
    s.driver.select_chat(CHAT).unwrap();
    let first = asked(&s, "getChatHistory");
    s.served = s.recorder.snapshot().len();
    jump(&mut s, 1_001);
    let around = asked(&s, "getChatHistory");
    answer_with(&mut s, &around);
    answer_with(&mut s, &first);
    assert!(shown(&s).contains(&1_001), "{:?}", shown(&s).first());
}

/// Recheck 5: a refused jump is not a failed older page.
#[test]
fn a_refused_jump_over_rows_is_not_a_failed_older_page() {
    let mut s = plain();
    s.open(None);
    jump(&mut s, 1_001);
    s.rows.push((2_100, Value::Null));
    let live = s.message(2_100).unwrap();
    s.ingest(&json!({"@type": "updateNewMessage", "message": live}));
    refuse(&mut s, "getChatHistory");
    assert!(!shown(&s).is_empty());
    assert!(!main_rows(&s).load_failed());
}

/// Recheck 3: a view with no rows takes the page that was asked for it,
/// even once its jump is overtaken or cancelled.
#[test]
fn an_empty_view_takes_the_page_asked_for_it() {
    for cancel in ["overtaken", "search closed"] {
        for topic in [true, false] {
            let mut s = if topic { Server::forum() } else { plain() };
            if topic {
                s.open(Some(7));
                drive_to_page(&mut s, 1_001);
            } else {
                s.driver.select_chat(CHAT).unwrap();
                s.served = s.recorder.snapshot().len();
                s.driver.open_chat_search().unwrap();
                jump(&mut s, 1_001);
            }
            let kind = if topic {
                "getForumTopicHistory"
            } else {
                "getChatHistory"
            };
            let page = asked(&s, kind);
            s.served = s.recorder.snapshot().len();
            if cancel == "overtaken" {
                jump(&mut s, 999_999);
                if topic {
                    refuse(&mut s, "getMessage");
                }
                s.driver.settle_missed_jump();
            } else {
                s.driver.close_chat_search();
                s.driver.session.search.chat_search.jump = ChatSearchJump::None;
            }
            answer_with(&mut s, &page);
            s.serve();
            assert!(!shown(&s).is_empty(), "{cancel}, topic: {topic}");
        }
    }
}

/// Its refusal leaves Retry, not "No messages in this topic".
#[test]
fn an_overtaken_page_that_fails_leaves_retry() {
    let mut s = Server::forum();
    s.open(Some(7));
    drive_to_page(&mut s, 1_001);
    let page = asked(&s, "getForumTopicHistory");
    jump(&mut s, 999_999);
    refuse(&mut s, "getMessage");
    s.driver.settle_missed_jump();
    s.ingest(&json!({"@type": "error", "@extra": page["@extra"], "code": 500, "message": "no"}));
    assert!(s.driver.session.topic_history_load_failed(CHAT, 3));
}

fn pending_reply(id: i64, topic: Value) -> Value {
    json!({"@type": "message", "id": id, "chat_id": CHAT.0, "is_outgoing": true,
        "sending_state": {"@type": "messageSendingStatePending"}, "topic_id": topic,
        "content": {"@type": "messageText",
            "text": {"@type": "formattedText", "text": "mine", "entities": []}}})
}

fn sent(id: i64, old: i64, topic: Value) -> Value {
    let mut message = pending_reply(id, topic);
    message.as_object_mut().unwrap().remove("sending_state");
    json!({"@type": "updateMessageSendSucceeded", "old_message_id": old, "message": message})
}

/// Recheck 2: a send that finishes after the jump does not sit past a gap.
#[test]
fn a_send_finishing_after_a_jump_leaves_no_gap() {
    for thread_view in [false, true] {
        let (mut s, topic) = if thread_view {
            let topic = json!({"@type": "messageTopicThread", "message_thread_id": 500});
            (thread_of(1_000..1_200), topic)
        } else {
            let topic = json!({"@type": "messageTopicForum", "forum_topic_id": 3});
            let mut s = Server::forum();
            s.open(Some(3));
            (s, topic)
        };
        s.ingest(&json!({"@type": "updateNewMessage",
            "message": pending_reply(1_000_000, topic.clone())}));
        let target = if thread_view { 1_050 } else { 1_001 };
        if thread_view {
            s.inside_unserved(target);
            s.served -= 1;
        } else {
            drive_to_page(&mut s, target);
            s.served -= 1;
        }
        s.serve();
        let newest = if thread_view { 1_200 } else { 1_100 };
        s.rows.push((newest, topic.clone()));
        s.ingest(&sent(newest, 1_000_000, topic));
        page_newer(&mut s, thread_view);
        let replies: Vec<i64> = shown(&s).into_iter().filter(|id| *id != 500).collect();
        assert!(contiguous(&replies), "thread {thread_view}: {replies:?}");
        assert_eq!(replies.last(), Some(&newest), "thread {thread_view}");
    }
}

/// Finding 3: Retry after a refused topic list asks again, once.
#[test]
fn retry_of_a_refused_topic_list_asks_once() {
    let mut s = Server::forum();
    s.driver.select_chat(CHAT).unwrap();
    let ask = asked(&s, "getForumTopics");
    s.served = s.recorder.snapshot().len();
    s.ingest(&json!({"@type": "error", "@extra": ask["@extra"], "code": 500, "message": "no"}));
    let before = s.recorder.snapshot().len();
    s.driver.retry_forum_topics(CHAT).unwrap();
    s.driver.retry_forum_topics(CHAT).unwrap();
    let after = s.recorder.snapshot();
    let lists = after[before..]
        .iter()
        .filter(|raw| raw.contains("getForumTopics"))
        .count();
    assert_eq!(lists, 1);
}

/// Finding 5: a forum message with no topic is General's, as in Telegram
/// Desktop; where General does not hold it, the jump says so.
#[test]
fn a_forum_message_without_a_topic_goes_to_general() {
    let mut rows = forum_rows();
    rows.push((900, Value::Null));
    let mut s = Server::supergroup(true, true, false, rows);
    s.open(Some(7));
    s.outside(900);
    assert_eq!(s.driver.session.open_forum_topic(), Some(1));
    assert!(s.driver.settle_missed_jump(), "General does not hold it");
}

/// Finding 2: the down button of a topic is the topic's.
#[test]
fn the_down_button_of_a_topic_goes_by_the_topics_unread() {
    for (read, expected) in [(1_040, 1_041), (0, 1_099)] {
        let mut s = Server::forum();
        s.open(None);
        s.ingest_topic_list(&[3, 7]);
        if read > 0 {
            s.ingest_topic_read(3, read, 59);
        }
        // Another topic and the chat are unread too.
        s.ingest(&json!({"@type": "updateChatReadInbox", "chat_id": CHAT.0,
            "last_read_inbox_message_id": 1_010, "unread_count": 500}));
        s.driver.select_topic(3).unwrap();
        s.serve();
        s.outside(1_001);
        let histories = |s: &Server| {
            let sent = s.recorder.snapshot();
            sent.iter()
                .filter(|raw| raw.contains("getChatHistory"))
                .count()
        };
        let before = histories(&s);
        let found = s.driver.session.first_unread(CHAT, MessageId(0));
        if found == crate::state::FirstUnread::Nothing {
            s.driver.topic_jump_to_latest().unwrap();
        } else {
            s.driver.step_to_first_unread(found).unwrap();
        }
        s.serve();
        assert!(
            shown(&s).contains(&expected),
            "read {read}: {:?}",
            shown(&s).last()
        );
        assert_eq!(histories(&s), before, "the chat's own history is not asked");
    }
}

/// Point 5: two windows on one topic.
#[test]
fn a_jump_or_down_button_in_one_window_does_not_strand_the_other() {
    for down in [false, true] {
        let rows = (1_000..1_400).map(|id| forum_row(id, 3)).collect();
        let mut s = Server::supergroup(true, true, false, rows);
        s.open(Some(3));
        s.driver.open_chat_window(CHAT).unwrap();
        s.serve();
        s.driver.with_window_chat(CHAT, |driver| {
            driver.select_topic(3).unwrap();
        });
        s.serve();
        // The main window's page is out.
        drive_to_page(&mut s, 1_001);
        s.served = s.recorder.snapshot().len();
        let page = asked(&s, "getForumTopicHistory");
        s.driver.with_window_chat(CHAT, |driver| {
            if down {
                driver.topic_jump_to_latest().unwrap();
            } else {
                driver
                    .jump_to_message_from_outside(MessageId(1_040))
                    .unwrap();
            }
        });
        if !down {
            // The second window's `getMessage` answers: it asks its page.
            let ask = asked(&s, "getMessage");
            let mut answer = s.answer(&ask).unwrap();
            answer["@extra"] = ask["@extra"].clone();
            s.ingest(&answer);
            s.driver.with_window_chat(CHAT, |driver| {
                driver.advance_jump().unwrap();
            });
        }
        let mut answer = s.answer(&page).unwrap();
        answer["@extra"] = page["@extra"].clone();
        s.ingest(&answer);
        s.serve();
        assert!(!loading(&s), "down: {down}");
    }
}

/// A reply thread on message 500 of a group: replies 1000..1200.
fn thread() -> Server {
    let topic = json!({"@type": "messageTopicThread", "message_thread_id": 500});
    let rows = std::iter::once((500, topic.clone()))
        .chain((1_000..1_200).map(|id| (id, topic.clone())))
        .collect();
    let mut s = Server::supergroup(false, false, false, rows);
    s.open(None);
    s.driver.open_thread(CHAT, MessageId(500)).unwrap();
    let ask = asked(&s, "getMessageThread");
    s.served = s.recorder.snapshot().len();
    let root = s.message(500).unwrap();
    s.ingest(
        &json!({"@type": "messageThreadInfo", "@extra": ask["@extra"], "chat_id": CHAT.0,
        "message_thread_id": 500, "messages": [root],
        "reply_info": {"@type": "messageReplyInfo", "reply_count": 200,
            "last_read_inbox_message_id": 1_199, "last_message_id": 1_199}}),
    );
    s.driver.start_thread_in_open_chat().unwrap();
    s.serve();
    s
}

/// Point 6: the root stays, nothing else is asked beside the page, and a
/// reply arriving meanwhile leaves no gap.
#[test]
fn a_jump_in_a_thread_keeps_its_root_and_leaves_no_gap() {
    let mut s = thread();
    let before = shown(&s);
    s.inside_unserved(1_001);
    assert_eq!(shown(&s), before, "kept while the page is out");
    assert!(!s.driver.thread_needs_start(), "no latest page beside it");
    s.rows.push((
        1_200,
        json!({"@type": "messageTopicThread", "message_thread_id": 500}),
    ));
    let live = s.message(1_200).unwrap();
    s.ingest(&json!({"@type": "updateNewMessage", "message": live}));
    s.serve();
    assert!(!s.driver.thread_needs_start());
    let thread = s.driver.session.thread_for_chat(CHAT).unwrap();
    assert!(thread.root_message().is_some(), "the original message bar");
    let replies: Vec<i64> = shown(&s).into_iter().filter(|id| *id != 500).collect();
    assert!(contiguous(&replies), "{replies:?}");
}

#[test]
fn a_thread_page_is_not_taken_by_another_thread() {
    let mut s = thread();
    s.inside_unserved(1_001);
    let page = asked(&s, "getMessageThreadHistory");
    s.served = s.recorder.snapshot().len();
    s.driver.open_thread(CHAT, MessageId(1_005)).unwrap();
    let ask = asked(&s, "getMessageThread");
    s.served = s.recorder.snapshot().len();
    let root = s.message(1_005).unwrap();
    s.ingest(
        &json!({"@type": "messageThreadInfo", "@extra": ask["@extra"], "chat_id": CHAT.0,
        "message_thread_id": 1_005, "messages": [root]}),
    );
    let mut answer = s.answer(&page).unwrap();
    answer["@extra"] = page["@extra"].clone();
    s.ingest(&answer);
    assert!(!shown(&s).contains(&1_001), "{:?}", shown(&s));
    assert!(!loading(&s));
}

/// A Saved Messages sublist 77 with messages 1000..1200.
fn sublist() -> Server {
    let saved = json!({"@type": "messageTopicSavedMessages", "saved_messages_topic_id": 77});
    let rows = (1_000..1_200).map(|id| (id, saved.clone())).collect();
    let mut s = Server::new(13, rows);
    s.ingest(&json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": "13"}}));
    s.ingest(
        &json!({"@type": "updateNewChat", "chat": {"id": 13, "title": "Me",
        "type": {"@type": "chatTypePrivate", "user_id": 13}, "unread_count": 0}}),
    );
    s.open(None);
    s.driver.open_saved_sublist(77).unwrap();
    s
}

/// Point 4.
#[test]
fn a_sublist_jump_ends_when_its_page_fails_is_lost_or_is_left() {
    for case in ["refused", "lost", "closed", "another"] {
        let mut s = sublist();
        s.serve();
        s.inside_unserved(1_010);
        assert!(loading(&s), "{case}");
        match case {
            "refused" => refuse(&mut s, "getSavedMessagesTopicHistory"),
            "lost" => lose(&mut s),
            "closed" => {
                let page = asked(&s, "getSavedMessagesTopicHistory");
                s.driver.close_saved_sublist();
                let mut answer = s.answer(&page).unwrap();
                answer["@extra"] = page["@extra"].clone();
                s.ingest(&answer);
            }
            _ => {
                let page = asked(&s, "getSavedMessagesTopicHistory");
                s.served = s.recorder.snapshot().len();
                s.driver.open_saved_sublist(88).unwrap();
                let mut answer = s.answer(&page).unwrap();
                answer["@extra"] = page["@extra"].clone();
                s.ingest(&answer);
                s.serve();
            }
        }
        assert!(!loading(&s), "{case}");
    }
}

#[test]
fn a_jump_while_a_sublist_page_is_out_waits_for_it() {
    let mut s = sublist();
    // The sublist's first page is out.
    let page = asked(&s, "getSavedMessagesTopicHistory");
    s.inside_unserved(1_190);
    let asks = s.recorder.snapshot();
    let pages = asks
        .iter()
        .filter(|raw| raw.contains("getSavedMessagesTopicHistory"))
        .count();
    assert_eq!(pages, 1, "it waits, asking nothing more");
    let mut answer = s.answer(&page).unwrap();
    answer["@extra"] = page["@extra"].clone();
    s.ingest(&answer);
    s.serve();
    assert!(
        s.driver
            .session
            .search
            .chat_search
            .jump
            .is_ready_at(MessageId(1_190)),
        "{:?}",
        s.driver.session.search.chat_search.jump
    );
}

/// The topic list holds only the first 100: a topic outside it is asked for,
/// so its corner buttons count.
#[test]
fn a_jump_to_a_topic_outside_the_list_asks_for_it() {
    let mut s = Server::forum();
    s.open(None);
    s.ingest_topic_list(&[7]);
    jump(&mut s, 1_001);
    s.serve();
    let ask = asked(&s, "getForumTopic");
    assert_eq!(ask["forum_topic_id"], 3);
}

/// Pages newer until the window says it is at the latest.
fn page_newer(s: &mut Server, thread: bool) {
    for _ in 0..300 {
        if thread {
            s.driver.fetch_thread_history_newer().unwrap();
        } else {
            s.driver.fetch_topic_history_newer().unwrap();
        }
        s.serve();
    }
}

/// Point A: pages up past the window cap drop the newest rows. The newest
/// of those is not the newest message when nobody knew it.
#[test]
fn a_trimmed_jump_window_still_pages_on_to_the_newest() {
    let rows = (1_000..5_000).map(|id| forum_row(id, 3)).collect();
    let mut s = Server::supergroup(true, true, false, rows);
    s.open(Some(3));
    s.outside(3_000);
    for _ in 0..3 {
        s.driver.fetch_topic_history_newer().unwrap();
        s.serve();
    }
    let dropped = *shown(&s).last().unwrap();
    for _ in 0..34 {
        s.driver.fetch_topic_history().unwrap();
        s.serve();
    }
    assert!(*shown(&s).last().unwrap() < dropped, "the newest end went");
    page_newer(&mut s, false);
    assert_eq!(shown(&s).last(), Some(&4_999));
}

/// Point B: a thread whose last reply TDLib does not give (0).
fn thread_of(replies: std::ops::Range<i64>) -> Server {
    let topic = json!({"@type": "messageTopicThread", "message_thread_id": 500});
    let rows = std::iter::once((500, topic.clone()))
        .chain(replies.map(|id| (id, topic.clone())))
        .collect();
    let mut s = Server::supergroup(false, false, false, rows);
    s.open(None);
    s.driver.open_thread(CHAT, MessageId(500)).unwrap();
    let ask = asked(&s, "getMessageThread");
    s.served = s.recorder.snapshot().len();
    let root = s.message(500).unwrap();
    s.ingest(
        &json!({"@type": "messageThreadInfo", "@extra": ask["@extra"], "chat_id": CHAT.0,
        "message_thread_id": 500, "messages": [root]}),
    );
    s.driver.start_thread_in_open_chat().unwrap();
    s.serve();
    s
}

#[test]
fn an_older_page_after_a_thread_jump_does_not_claim_the_newest() {
    let mut s = thread_of(1_000..1_400);
    s.inside_unserved(1_100);
    s.served -= 1;
    s.serve();
    s.driver.fetch_thread_history().unwrap();
    s.serve();
    page_newer(&mut s, true);
    assert_eq!(shown(&s).last(), Some(&1_399));
}

#[test]
fn a_trimmed_thread_jump_window_still_pages_on_to_the_newest() {
    let mut s = thread_of(1_000..5_000);
    s.inside_unserved(3_000);
    s.served -= 1;
    s.serve();
    for _ in 0..3 {
        s.driver.fetch_thread_history_newer().unwrap();
        s.serve();
    }
    for _ in 0..34 {
        s.driver.fetch_thread_history().unwrap();
        s.serve();
    }
    page_newer(&mut s, true);
    assert_eq!(shown(&s).last(), Some(&4_999));
}

/// The Retry row of that first page asks around the read position again.
#[test]
fn retry_of_a_first_page_around_the_read_position_loads_it() {
    let mut s = plain();
    s.ingest(&json!({"@type": "updateChatLastMessage", "chat_id": CHAT.0,
        "last_message": s.message(2_099).unwrap()}));
    s.ingest(&json!({"@type": "updateChatReadInbox", "chat_id": CHAT.0,
        "last_read_inbox_message_id": 1_500, "unread_count": 599}));
    s.driver.select_chat(CHAT).unwrap();
    refuse(&mut s, "getChatHistory");
    assert!(main_rows(&s).load_failed());
    s.driver.retry_history().unwrap();
    s.serve();
    assert!(shown(&s).contains(&1_501));
}

/// The down button pressed while a jump's page is out is the last wish.
#[test]
fn the_down_button_cancels_a_jump_still_loading() {
    for thread_view in [false, true] {
        let mut s = if thread_view {
            thread_of(1_000..1_200)
        } else {
            let mut s = Server::forum();
            s.open(Some(3));
            s
        };
        if thread_view {
            s.inside_unserved(1_010);
        } else {
            drive_to_page(&mut s, 1_001);
        }
        let kind = if thread_view {
            "getMessageThreadHistory"
        } else {
            "getForumTopicHistory"
        };
        let page = asked(&s, kind);
        let before = shown(&s);
        if thread_view {
            s.driver.thread_jump_to_latest().unwrap();
        } else {
            s.driver.topic_jump_to_latest().unwrap();
        }
        answer_with(&mut s, &page);
        s.serve();
        assert_eq!(shown(&s), before, "thread {thread_view}");
        assert!(!loading(&s), "thread {thread_view}");
    }
}

/// The heart button in a topic jumps to a message not loaded yet: its unread
/// reaction is noted from the page, as from any other.
#[test]
fn a_jump_in_a_topic_notes_the_unread_reactions_of_its_page() {
    let mut s = Server::forum();
    s.open(Some(3));
    drive_to_page(&mut s, 1_001);
    let ask = asked(&s, "getForumTopicHistory");
    let mut answer = s.answer(&ask).unwrap();
    answer["@extra"] = ask["@extra"].clone();
    let target = answer["messages"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|message| message["id"] == 1_001)
        .expect("the page holds the target");
    target["unread_reactions"] = json!([{"@type": "unreadReaction",
        "type": {"@type": "reactionTypeEmoji", "emoji": "👍"},
        "sender_id": {"@type": "messageSenderUser", "user_id": 7}, "is_big": false}]);
    s.served = s.recorder.snapshot().len();
    s.ingest(&answer);
    assert!(shown(&s).contains(&1_001), "the jump landed");
    let thumb = crate::state::ReactionChoice::Emoji("👍".into());
    let play = s.driver.session.stickers.reaction_art.play(
        ChatId(s.chat),
        MessageId(1_001),
        &thumb,
        crate::clock::Instant::now(),
        |_| true,
    );
    assert!(play.is_some(), "due to play");
}
