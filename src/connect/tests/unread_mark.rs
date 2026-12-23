//! Connect-driver tests: a chat marked as unread while it is on screen is
//! left unread. TDLib clears the mark on the next `viewMessages` of the
//! chat (`MessagesManager::view_messages`), so none may go out for it.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHAT: i64 = 7;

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
    /// Private chat 7 open, its one message loaded and viewed.
    fn open() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink = Arc::new(MemorySink::new());
        let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
        let mut f = Self {
            driver,
            recorder,
            dyn_sink,
            seq,
            dir,
        };
        f.ingest(r#"{"@type":"updateNewChat","chat":{"id":7,"title":"A","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0}}"#);
        f.driver.select_chat(ChatId(CHAT)).unwrap();
        let extra = f.extra("getChatHistory");
        f.ingest(&format!(
            r#"{{"@type":"messages","@extra":"{extra}","total_count":1,"messages":[{}]}}"#,
            message(10)
        ));
        f.answer_views();
        f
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

    fn extra(&self, ty: &str) -> String {
        self.sent(ty).last().unwrap()["@extra"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn answer_views(&mut self) {
        let extra = self.extra("viewMessages");
        self.ingest(&format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#));
    }

    fn mark(&mut self, marked: bool) {
        self.ingest(&format!(
            r#"{{"@type":"updateChatIsMarkedAsUnread","chat_id":{CHAT},"is_marked_as_unread":{marked}}}"#
        ));
    }

    fn new_message(&mut self, id: i64) {
        self.ingest(&format!(
            r#"{{"@type":"updateNewMessage","message":{}}}"#,
            message(id)
        ));
    }

    fn views(&self) -> usize {
        self.sent("viewMessages").len()
    }
}

fn message(id: i64) -> String {
    format!(
        r#"{{"id":{id},"chat_id":{CHAT},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"m","entities":[]}}}}}}"#
    )
}

#[test]
fn nothing_is_viewed_in_a_chat_marked_as_unread_while_open() {
    let mut f = Fixture::open();
    let before = f.views();
    f.mark(true);
    f.new_message(11);
    assert_eq!(f.views(), before, "a view would clear the mark everywhere");
}

/// Our own "Mark as unread" on the open chat keeps the mark the same way.
#[test]
fn nothing_is_viewed_after_marking_the_open_chat_here() {
    let mut f = Fixture::open();
    let before = f.views();
    f.driver
        .toggle_chat_marked_as_unread(ChatId(CHAT), true)
        .unwrap();
    f.new_message(11);
    assert_eq!(f.views(), before);
}

#[test]
fn viewing_goes_on_once_the_mark_is_removed_elsewhere() {
    let mut f = Fixture::open();
    let before = f.views();
    f.mark(true);
    f.mark(false);
    f.new_message(11);
    assert_eq!(f.views(), before + 1);
}

/// Opening a chat that is already marked reads it, which clears the mark
/// (Telegram Desktop `HistoryWidget::showHistory`).
#[test]
fn opening_a_marked_chat_views_it() {
    let mut f = Fixture::open();
    f.driver.deselect_chat().unwrap();
    f.mark(true);
    let before = f.views();
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    f.new_message(11);
    assert!(f.views() > before);
}

/// A forum's row never shows the chat's own mark, and an open topic is not
/// the chat's history: neither is left.
#[test]
fn a_forum_and_its_open_topic_are_not_left() {
    for topic in [false, true] {
        let mut f = Fixture::open();
        f.ingest(r#"{"@type":"updateNewChat","chat":{"id":16,"title":"F","type":{"@type":"chatTypeSupergroup","supergroup_id":16,"is_channel":false},"unread_count":0}}"#);
        f.ingest(r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":16,"is_forum":true}}"#);
        f.driver.select_chat(ChatId(16)).unwrap();
        if topic {
            f.driver.select_topic(3).unwrap();
        }
        f.ingest(
            r#"{"@type":"updateChatIsMarkedAsUnread","chat_id":16,"is_marked_as_unread":true}"#,
        );
        assert!(!f.driver.session.leave_marked_chat(false), "topic {topic}");
    }
}

fn toggles(f: &Fixture) -> Vec<bool> {
    f.sent("toggleChatIsMarkedAsUnread")
        .iter()
        .map(|sent| sent["is_marked_as_unread"].as_bool().unwrap())
        .collect()
}

/// `viewMessages` clears the mark only in this client; the server's goes
/// with `toggleChatIsMarkedAsUnread` (Telegram Desktop
/// `HistoryWidget::showHistory`), which TDLib drops once a view has cleared
/// its own.
#[test]
fn opening_a_marked_chat_removes_the_mark_on_the_server_before_viewing() {
    let mut f = Fixture::open();
    f.driver.deselect_chat().unwrap();
    f.mark(true);
    let before = f.recorder.snapshot().len();
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    f.new_message(11);
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    assert_eq!(toggles(&f), [false], "once");
    let after: Vec<String> = f.recorder.snapshot().split_off(before);
    let at = |ty: &str| after.iter().position(|sent| sent.contains(ty)).unwrap();
    assert!(at("toggleChatIsMarkedAsUnread") < at("viewMessages"));
}

#[test]
fn opening_a_marked_chat_in_its_own_window_removes_the_mark() {
    let mut f = Fixture::open();
    f.driver.deselect_chat().unwrap();
    f.mark(true);
    f.driver.open_chat_window(ChatId(CHAT)).unwrap();
    assert_eq!(toggles(&f), [false]);
}

#[test]
fn opening_an_unmarked_chat_or_a_marked_forum_sends_no_toggle() {
    let mut f = Fixture::open();
    f.driver.deselect_chat().unwrap();
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    f.ingest(r#"{"@type":"updateNewChat","chat":{"id":16,"title":"F","type":{"@type":"chatTypeSupergroup","supergroup_id":16,"is_channel":false},"unread_count":0,"is_marked_as_unread":true}}"#);
    f.ingest(r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":16,"is_forum":true}}"#);
    f.driver.select_chat(ChatId(16)).unwrap();
    assert!(toggles(&f).is_empty());
}

/// A chat window goes in a later step than the frame that decided to close
/// it, and that frame still reports its rows.
#[test]
fn a_chat_window_that_is_closing_views_nothing() {
    let mut f = Fixture::open();
    f.driver.deselect_chat().unwrap();
    f.driver.open_chat_window(ChatId(CHAT)).unwrap();
    let extra = f.extra("getChatHistory");
    f.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{extra}","total_count":1,"messages":[{}]}}"#,
        message(10)
    ));
    // Nothing in flight: a new view would go out at once.
    f.answer_views();
    f.mark(true);
    f.new_message(11);
    let before = f.views();
    f.driver.with_window_chat(ChatId(CHAT), |driver| {
        assert!(driver.session.leave_marked_chat(false));
    });
    f.driver
        .view_messages(ChatId(CHAT), &[crate::ids::MessageId(11)])
        .unwrap();
    assert_eq!(f.views(), before);
}

/// A window that closed owes nothing: the chat is read in the main window.
#[test]
fn a_closed_window_no_longer_blocks_viewing() {
    let mut f = Fixture::open();
    f.driver.deselect_chat().unwrap();
    f.driver.open_chat_window(ChatId(CHAT)).unwrap();
    f.mark(true);
    f.driver.session.close_window_chat(ChatId(CHAT));
    assert!(!f.driver.session.leaving_marked_chat(ChatId(CHAT)));
}

#[test]
fn a_refused_mark_leaves_nothing_to_leave() {
    let mut f = Fixture::open();
    f.driver
        .toggle_chat_marked_as_unread(ChatId(CHAT), true)
        .unwrap();
    let extra = f.extra("toggleChatIsMarkedAsUnread");
    f.ingest(&format!(
        r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"no"}}"#
    ));
    assert!(!f.driver.session.leaving_marked_chat(ChatId(CHAT)));
}

/// Marked elsewhere while something covers the history: the cover stays,
/// nothing under it is viewed, and back on the history the mark is removed
/// on every device.
fn marked_under(cover: fn(&mut Fixture), uncover: fn(&mut Fixture)) {
    let mut f = Fixture::open();
    cover(&mut f);
    let before = f.views();
    f.mark(true);
    f.new_message(11);
    assert_eq!(f.views(), before, "a view would clear TDLib's copy only");
    assert!(f.sent("toggleChatIsMarkedAsUnread").is_empty(), "stays");
    f.driver.clear_uncovered_unread_mark();
    assert!(
        f.sent("toggleChatIsMarkedAsUnread").is_empty(),
        "still covered"
    );
    uncover(&mut f);
    f.driver.clear_uncovered_unread_mark();
    let toggles = f.sent("toggleChatIsMarkedAsUnread");
    assert_eq!(toggles.len(), 1, "removed for every device");
    assert_eq!(toggles[0]["is_marked_as_unread"], false);
    assert_eq!(f.views(), before, "nothing is seen until rows are reported");
    f.driver
        .view_messages(ChatId(CHAT), &[MessageId(11)])
        .unwrap();
    assert!(f.views() > before, "and the history is read again");
}

#[test]
fn a_mark_under_a_reply_thread_is_removed_on_the_way_back() {
    marked_under(
        |f| {
            f.driver.open_thread(ChatId(CHAT), MessageId(10)).unwrap();
        },
        |f| {
            f.driver.close_thread();
        },
    );
}

#[test]
fn a_mark_under_a_saved_messages_topic_is_removed_on_the_way_back() {
    marked_under(
        |f| {
            f.ingest(
                r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"7"}}"#,
            );
            f.driver.session.open_saved_sublist(5);
        },
        |f| f.driver.session.close_saved_sublist(),
    );
}

#[test]
fn leaving_the_covered_chat_leaves_its_mark() {
    let mut f = Fixture::open();
    f.driver.open_thread(ChatId(CHAT), MessageId(10)).unwrap();
    f.mark(true);
    f.driver.deselect_chat().unwrap();
    f.driver.clear_uncovered_unread_mark();
    assert!(f.sent("toggleChatIsMarkedAsUnread").is_empty());
}

const GROUP: i64 = 14;

fn group_message(id: i64) -> String {
    format!(
        r#"{{"id":{id},"chat_id":{GROUP},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"m","entities":[]}}}}}}"#
    )
}

/// Group 14 with messages 11 and 12 unread, open at them, nothing reported.
fn unread_group(f: &mut Fixture, open: fn(&mut Fixture)) {
    f.driver.deselect_chat().unwrap();
    f.ingest(r#"{"@type":"updateNewChat","chat":{"id":14,"title":"G","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":2,"last_read_inbox_message_id":10}}"#);
    open(f);
    let extra = f.extra("getChatHistory");
    f.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{extra}","total_count":3,"messages":[{},{},{}]}}"#,
        group_message(12),
        group_message(11),
        group_message(10)
    ));
}

/// The thread under message 10 is open and read, with reply 20 loaded.
fn resolved_thread(f: &mut Fixture) {
    f.driver.open_thread(ChatId(GROUP), MessageId(10)).unwrap();
    let extra = f.extra("getMessageThread");
    f.ingest(&format!(
        r#"{{"@type":"messageThreadInfo","@extra":"{extra}","chat_id":{GROUP},"message_thread_id":10,"unread_message_count":0,"messages":[{}]}}"#,
        group_message(10)
    ));
    f.driver.start_thread_in_open_chat().unwrap();
    let extra = f.extra("getMessageThreadHistory");
    f.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{extra}","total_count":1,"messages":[{}]}}"#,
        group_message(20)
    ));
}

/// The `viewMessages` sent from `from` on, as (source, ids).
fn views_after(f: &Fixture, from: usize) -> Vec<(String, Vec<i64>)> {
    f.sent("viewMessages")
        .into_iter()
        .skip(from)
        .map(|sent| {
            (
                sent["source"]["@type"].as_str().unwrap().to_owned(),
                sent["message_ids"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| id.as_i64().unwrap())
                    .collect(),
            )
        })
        .collect()
}

fn mark_group(f: &mut Fixture) {
    f.ingest(r#"{"@type":"updateChatIsMarkedAsUnread","chat_id":14,"is_marked_as_unread":true}"#);
}

/// Back on the history: the mark goes and nothing else does, until the
/// window reports rows of the history.
fn expect_only_the_mark_removed(f: &mut Fixture, before: usize) {
    f.driver.clear_uncovered_unread_mark();
    assert_eq!(toggles(f), [false]);
    f.driver.maybe_view_messages_for(ChatId(GROUP)).unwrap();
    assert_eq!(views_after(f, before), [], "nothing is seen yet");
    f.driver
        .view_messages(ChatId(GROUP), &[MessageId(11), MessageId(12)])
        .unwrap();
    assert_eq!(
        views_after(f, before),
        [("messageSourceChatHistory".to_owned(), vec![11, 12])]
    );
}

#[test]
fn coming_back_from_a_thread_views_none_of_its_rows_in_the_group() {
    let mut f = Fixture::open();
    unread_group(&mut f, |f| {
        f.driver.select_chat(ChatId(GROUP)).unwrap();
    });
    resolved_thread(&mut f);
    mark_group(&mut f);
    let before = f.views();
    f.driver
        .view_messages(ChatId(GROUP), &[MessageId(20)])
        .unwrap();
    f.driver.close_thread();
    expect_only_the_mark_removed(&mut f, before);
}

#[test]
fn coming_back_from_a_thread_in_a_chat_window_views_none_of_its_rows() {
    let mut f = Fixture::open();
    unread_group(&mut f, |f| {
        f.driver.open_chat_window(ChatId(GROUP)).unwrap();
    });
    f.driver.session.enter_view(Some(ChatId(GROUP)));
    resolved_thread(&mut f);
    mark_group(&mut f);
    let before = f.views();
    f.driver
        .view_messages(ChatId(GROUP), &[MessageId(20)])
        .unwrap();
    f.driver.close_thread();
    expect_only_the_mark_removed(&mut f, before);
}

#[test]
fn coming_back_from_a_saved_messages_topic_views_none_of_its_rows() {
    let mut f = Fixture::open();
    f.ingest(
        r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"7"}}"#,
    );
    f.driver.session.open_saved_sublist(5);
    f.mark(true);
    let before = f.views();
    f.driver
        .view_messages(ChatId(CHAT), &[MessageId(20)])
        .unwrap();
    f.driver.session.close_saved_sublist();
    f.driver.clear_uncovered_unread_mark();
    f.driver.maybe_view_messages_for(ChatId(CHAT)).unwrap();
    assert_eq!(views_after(&f, before), []);
}

/// A thread's row still waiting behind a view on its way is not seen in the
/// group once the thread is left, mark or no mark.
#[test]
fn a_thread_row_still_due_is_not_viewed_after_the_thread_is_left() {
    let mut f = Fixture::open();
    unread_group(&mut f, |f| {
        f.driver.select_chat(ChatId(GROUP)).unwrap();
    });
    resolved_thread(&mut f);
    f.driver
        .view_messages(ChatId(GROUP), &[MessageId(20)])
        .unwrap();
    f.driver
        .view_messages(ChatId(GROUP), &[MessageId(21)])
        .unwrap();
    let before = f.views();
    f.driver.close_thread();
    f.answer_views();
    f.driver.maybe_view_messages_for(ChatId(GROUP)).unwrap();
    assert_eq!(views_after(&f, before), []);
}

/// Row 20 went out, row 21 waits behind it; `leave` changes the view.
fn nothing_more_is_sent_after(f: &mut Fixture, chat: i64, leave: fn(&mut Fixture)) {
    for id in [20, 21] {
        f.driver
            .view_messages(ChatId(chat), &[MessageId(id)])
            .unwrap();
    }
    let before = f.views();
    leave(f);
    f.answer_views();
    f.driver.maybe_view_messages_for(ChatId(chat)).unwrap();
    assert_eq!(views_after(f, before), []);
}

#[test]
fn a_topic_row_still_due_is_not_viewed_after_the_topic_is_left() {
    let mut f = Fixture::open();
    f.ingest(r#"{"@type":"updateNewChat","chat":{"id":16,"title":"F","type":{"@type":"chatTypeSupergroup","supergroup_id":16,"is_channel":false},"unread_count":0}}"#);
    f.ingest(r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":16,"is_forum":true}}"#);
    f.driver.select_chat(ChatId(16)).unwrap();
    f.driver.select_topic(3).unwrap();
    nothing_more_is_sent_after(&mut f, 16, |f| f.driver.deselect_topic());
}

#[test]
fn a_saved_topic_row_still_due_is_not_viewed_in_the_whole_list() {
    let mut f = Fixture::open();
    f.ingest(
        r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"7"}}"#,
    );
    f.driver.session.open_saved_sublist(5);
    nothing_more_is_sent_after(&mut f, CHAT, |f| f.driver.session.close_saved_sublist());
}
