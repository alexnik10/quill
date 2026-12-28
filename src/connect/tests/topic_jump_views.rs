//! Jumps in every kind of view (issue 1689): General, "View as Messages",
//! topic tabs, a plain group, a bot chat's topics, a comment thread, a Saved
//! Messages sublist, a chat window, the corner buttons, a date jump, a
//! missing message and a late answer.
use super::super::*;
use super::*;
use crate::connect::ChatSearchQueryOutcome;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::{ChatSearchJump, UnreadJumpKind};
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

pub(super) const CHAT: ChatId = ChatId(16);
const ME: i64 = 13;

/// One message the server holds: its id and `topic_id`.
type Row = (i64, Value);

pub(super) struct Server {
    pub(super) driver: ConnectDriver<Arc<RecordingSender>>,
    pub(super) recorder: Arc<RecordingSender>,
    dyn_sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    pub(super) served: usize,
    pub(super) chat: i64,
    pub(super) rows: Vec<Row>,
    /// The messages a corner button's search finds.
    unread: Vec<i64>,
    dir: std::path::PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) fn forum_row(id: i64, topic: i32) -> Row {
    (
        id,
        json!({"@type": "messageTopicForum", "forum_topic_id": topic}),
    )
}

/// General (1) holds 500..560, topic 3 holds 1000..1100, topic 7 holds
/// 2000..2100: the chat's latest page is topic 7's alone.
pub(super) fn forum_rows() -> Vec<Row> {
    (500..560)
        .map(|id| forum_row(id, 1))
        .chain((1_000..1_100).map(|id| forum_row(id, 3)))
        .chain((2_000..2_100).map(|id| forum_row(id, 7)))
        .collect()
}

fn page(mut ids: Vec<i64>, from: i64, offset: i64, limit: i64) -> Vec<i64> {
    ids.sort_unstable_by(|a, b| b.cmp(a));
    let start = if from == 0 {
        0
    } else {
        let at = ids.iter().position(|id| *id <= from).unwrap_or(ids.len());
        (at as i64 + offset).max(0) as usize
    };
    ids.into_iter().skip(start).take(limit as usize).collect()
}

impl Server {
    pub(super) fn new(chat: i64, rows: Vec<Row>) -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let dyn_sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
        Self {
            driver,
            recorder,
            dyn_sink,
            seq,
            served: 0,
            chat,
            rows,
            unread: Vec::new(),
            dir,
        }
    }

    pub(super) fn supergroup(
        view_as_topics: bool,
        is_forum: bool,
        tabs: bool,
        rows: Vec<Row>,
    ) -> Self {
        let mut s = Self::new(CHAT.0, rows);
        s.ingest(
            &json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
            "id": 16, "is_forum": is_forum, "has_forum_tabs": tabs}}),
        );
        s.ingest(
            &json!({"@type": "updateNewChat", "chat": {"id": CHAT.0, "title": "G",
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 16, "is_channel": false},
            "view_as_topics": view_as_topics, "unread_count": 0}}),
        );
        s
    }

    pub(super) fn forum() -> Self {
        Self::supergroup(true, true, false, forum_rows())
    }

    pub(super) fn open(&mut self, topic: Option<i32>) {
        self.driver.select_chat(ChatId(self.chat)).unwrap();
        self.serve();
        if let Some(topic) = topic {
            self.driver.select_topic(topic).unwrap();
            self.serve();
        }
    }

    pub(super) fn ingest(&mut self, value: &Value) {
        let parsed = copy_and_parse(&value.to_string(), &self.seq, &self.dyn_sink).unwrap();
        self.driver.ingest(parsed).unwrap();
    }

    pub(super) fn message(&self, id: i64) -> Option<Value> {
        let (_, topic) = self.rows.iter().find(|(row, _)| *row == id)?;
        Some(
            json!({"@type": "message", "id": id, "chat_id": self.chat, "is_outgoing": false,
            "date": id, "topic_id": topic,
            "content": {"@type": "messageText",
                "text": {"@type": "formattedText", "text": "m", "entities": []}}}),
        )
    }

    pub(super) fn answer(&self, ask: &Value) -> Option<Value> {
        let number = |key: &str| {
            ask[key]
                .as_i64()
                .or_else(|| ask[key].as_str().and_then(|s| s.parse().ok()))
                .unwrap_or(0)
        };
        let (from, offset, limit) = (number("from_message_id"), number("offset"), number("limit"));
        let ids = |keep: &dyn Fn(&Value) -> bool| -> Vec<i64> {
            self.rows
                .iter()
                .filter(|(_, topic)| keep(topic))
                .map(|(id, _)| *id)
                .collect()
        };
        let messages = |ids: Vec<i64>| -> Vec<Value> {
            ids.iter().filter_map(|id| self.message(*id)).collect()
        };
        let history = |ids: Vec<i64>| json!({"@type": "messages", "total_count": ids.len(), "messages": messages(ids)});
        let forum_topic = ask["topic_id"]["forum_topic_id"]
            .as_i64()
            .or_else(|| ask["forum_topic_id"].as_i64());
        let in_forum_topic =
            |topic: &Value| forum_topic.is_none_or(|t| topic["forum_topic_id"].as_i64() == Some(t));
        Some(match ask["@type"].as_str()? {
            "getMessage" => self
                .message(number("message_id"))
                .unwrap_or_else(|| json!({"@type": "error", "code": 404, "message": "Not Found"})),
            "getChatHistory" => history(page(ids(&|_| true), from, offset, limit)),
            "getForumTopicHistory" => history(page(ids(&in_forum_topic), from, offset, limit)),
            "getMessageThreadHistory" => history(page(
                ids(&|topic| topic["@type"] == "messageTopicThread"),
                from,
                offset,
                limit,
            )),
            "getSavedMessagesTopicHistory" => {
                let sublist = number("saved_messages_topic_id");
                let rows = ids(&|topic| topic["saved_messages_topic_id"].as_i64() == Some(sublist));
                // Saved pages continue below `from_message_id`.
                let older = rows.into_iter().filter(|id| from == 0 || *id < from);
                history(page(older.collect(), 0, 0, limit.min(20)))
            }
            "searchChatMessages" => {
                let filter = ask["filter"]["@type"].as_str().unwrap_or_default();
                let found = if filter.starts_with("searchMessagesFilterUnread") {
                    let scoped = ids(&in_forum_topic);
                    let unread = self.unread.iter().copied();
                    unread.filter(|id| scoped.contains(id)).collect()
                } else if offset < 0 {
                    // A newer page: `-offset` messages above `from`.
                    let rows = page(ids(&in_forum_topic), from, offset, limit);
                    return Some(json!({"@type": "foundChatMessages",
                        "total_count": rows.len(), "messages": messages(rows),
                        "next_from_message_id": 0}));
                } else {
                    let oldest = ids(&in_forum_topic).into_iter().min().unwrap_or(0);
                    let older: Vec<i64> = ids(&in_forum_topic)
                        .into_iter()
                        .filter(|id| from == 0 || *id < from)
                        .collect();
                    let rows = page(older, 0, 0, limit.max(1));
                    let next = rows.last().copied().filter(|id| *id > oldest).unwrap_or(0);
                    return Some(
                        json!({"@type": "foundChatMessages", "total_count": rows.len(),
                        "messages": messages(rows), "next_from_message_id": next}),
                    );
                };
                json!({"@type": "foundChatMessages", "total_count": 1,
                    "messages": messages(found), "next_from_message_id": 0})
            }
            "getChatMessageByDate" => self.message(number("date"))?,
            _ => return None,
        })
    }

    /// What the window's frame and TDLib do until neither has anything left.
    pub(super) fn serve(&mut self) {
        for _ in 0..200 {
            self.driver.advance_jump().unwrap();
            let sent = self.recorder.snapshot();
            let Some(raw) = sent.get(self.served) else {
                return;
            };
            self.served += 1;
            let ask: Value = serde_json::from_str(raw).unwrap();
            if let Some(mut answer) = self.answer(&ask) {
                answer["@extra"] = ask["@extra"].clone();
                self.ingest(&answer);
            }
        }
        panic!("the driver never stopped asking");
    }

    fn inside(&mut self, id: i64) {
        self.driver
            .jump_to_chat_search_message(MessageId(id))
            .unwrap();
        self.serve();
    }

    pub(super) fn outside(&mut self, id: i64) {
        self.driver
            .jump_to_message_from_outside(MessageId(id))
            .unwrap();
        self.serve();
    }

    /// Jump from inside the view, answer `getMessage` if it has to ask, and
    /// leave the page it then asks for unanswered.
    pub(super) fn inside_unserved(&mut self, id: i64) {
        let before = self.recorder.snapshot().len();
        self.driver
            .jump_to_chat_search_message(MessageId(id))
            .unwrap();
        let locate = self
            .recorder
            .snapshot()
            .iter()
            .skip(before)
            .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
            .find(|ask| ask["@type"] == "getMessage");
        if let Some(ask) = locate {
            let mut answer = self.answer(&ask).unwrap();
            answer["@extra"] = ask["@extra"].clone();
            self.ingest(&answer);
        }
        self.driver.advance_jump().unwrap();
        self.served = self.recorder.snapshot().len();
    }

    /// The forum's topic list answers with `topics`.
    pub(super) fn ingest_topic_list(&mut self, topics: &[i32]) {
        let ask = self
            .recorder
            .snapshot()
            .iter()
            .rev()
            .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
            .find(|ask| ask["@type"] == "getForumTopics")
            .unwrap();
        let topics: Vec<Value> = topics
            .iter()
            .map(|id| {
                json!({"@type": "forumTopic", "info": {"@type": "forumTopicInfo",
                    "chat_id": self.chat, "forum_topic_id": id, "name": "t"}, "order": "1"})
            })
            .collect();
        self.ingest(&json!({"@type": "forumTopics", "@extra": ask["@extra"],
            "total_count": topics.len(), "topics": topics}));
    }

    /// TDLib's count and read position of a topic of the list.
    pub(super) fn ingest_topic_read(&mut self, topic: i32, read: i64, unread: i32) {
        let list = self
            .driver
            .session
            .threads
            .forum_topics
            .get(&self.chat)
            .cloned()
            .unwrap_or_default();
        assert!(list.iter().any(|t| t.forum_topic_id == topic));
        self.driver
            .session
            .threads
            .forum_topics
            .update(self.chat, |topics| {
                for held in topics.iter_mut().filter(|t| t.forum_topic_id == topic) {
                    held.unread_count = unread;
                    held.last_read_inbox_message_id = read;
                    held.last_message_id = 1_099;
                }
            });
    }

    /// The view shows `id` in its rows, ready to scroll to, in `topic`.
    fn assert_landed(&self, topic: Option<i32>, id: i64) {
        let session = &self.driver.session;
        assert_eq!(session.open_forum_topic(), topic, "the topic");
        assert_eq!(
            session.search.chat_search.jump,
            ChatSearchJump::Ready {
                message_id: MessageId(id)
            }
        );
        assert!(
            session
                .shown_history(ChatId(self.chat))
                .is_some_and(|rows| rows.get(&id).is_some()),
            "message {id} is in the rows the view draws"
        );
    }
}

#[test]
fn general_is_a_topic_like_any_other() {
    let mut s = Server::forum();
    s.open(Some(7));
    s.outside(510);
    s.assert_landed(Some(1), 510);
    // And from General back to another topic, to an unloaded message.
    s.outside(1_001);
    s.assert_landed(Some(3), 1_001);
}

#[test]
fn view_as_messages_keeps_an_inside_jump_and_opens_the_topic_from_outside() {
    for (old, topic) in [(1_001, 3), (2_095, 7)] {
        let mut s = Server::supergroup(false, true, false, forum_rows());
        s.open(None);
        s.inside(old);
        s.assert_landed(None, old);
        s.outside(old);
        s.assert_landed(Some(topic), old);
    }
}

#[test]
fn topic_tabs_keep_an_inside_jump_in_all_and_open_the_tab_from_outside() {
    let mut s = Server::supergroup(true, true, true, forum_rows());
    s.open(None);
    s.inside(1_001);
    s.assert_landed(None, 1_001);
    s.outside(1_002);
    s.assert_landed(Some(3), 1_002);
}

/// The control: a group without topics jumps in its own history, asking
/// nothing about topics.
#[test]
fn a_plain_group_jumps_in_its_history() {
    for target in [2_095, 1_001] {
        let rows = (1_000..2_100).map(|id| (id, Value::Null)).collect();
        let mut s = Server::supergroup(false, false, false, rows);
        s.open(None);
        for outside in [false, true] {
            if outside {
                s.outside(target);
            } else {
                s.inside(target);
            }
            s.assert_landed(None, target);
        }
        assert!(
            !s.recorder
                .snapshot()
                .iter()
                .any(|sent| sent.contains("getMessage\"") || sent.contains("getForumTopicHistory"))
        );
    }
}

#[test]
fn a_bot_chats_topics_work_like_a_forums() {
    const BOT: i64 = 31;
    let rows = (1_000..1_100)
        .map(|id| forum_row(id, 3))
        .chain((2_000..2_100).map(|id| forum_row(id, 7)))
        .collect();
    let mut s = Server::new(BOT, rows);
    s.ingest(
        &json!({"@type": "updateUser", "user": {"id": BOT, "first_name": "Bot",
        "type": {"@type": "userTypeBot", "has_topics": true,
            "allows_users_to_create_topics": true}}}),
    );
    s.ingest(
        &json!({"@type": "updateNewChat", "chat": {"id": BOT, "title": "Bot",
        "type": {"@type": "chatTypePrivate", "user_id": BOT}, "unread_count": 0}}),
    );
    s.open(None);
    s.outside(1_001);
    s.assert_landed(Some(3), 1_001);
    s.outside(2_005);
    s.assert_landed(Some(7), 2_005);
}

/// A supergroup's reply thread on message 500: an old reply loads in the
/// thread; a message outside it leaves the thread.
#[test]
fn a_reply_thread_keeps_its_own_messages_and_is_left_for_others() {
    let thread = json!({"@type": "messageTopicThread", "message_thread_id": 500});
    let rows: Vec<Row> = std::iter::once((500, thread.clone()))
        .chain((1_000..1_200).map(|id| (id, thread.clone())))
        .chain((3_000..3_100).map(|id| (id, Value::Null)))
        .collect();
    let mut s = Server::supergroup(false, false, false, rows);
    s.open(None);
    s.driver.open_thread(CHAT, MessageId(500)).unwrap();
    let ask = s.recorder.snapshot().last().unwrap().clone();
    let ask: Value = serde_json::from_str(&ask).unwrap();
    let root = s.message(500).unwrap();
    s.ingest(
        &json!({"@type": "messageThreadInfo", "@extra": ask["@extra"], "chat_id": CHAT.0,
        "message_thread_id": 500, "messages": [root],
        "reply_info": {"@type": "messageReplyInfo", "reply_count": 200,
            "last_read_inbox_message_id": 1_199, "last_message_id": 1_199}}),
    );
    s.driver.start_thread_in_open_chat().unwrap();
    s.serve();
    let shown = |s: &Server, id: i64| {
        s.driver
            .session
            .shown_history(CHAT)
            .is_some_and(|rows| rows.get(&id).is_some())
    };
    assert!(
        shown(&s, 1_199) && !shown(&s, 1_001),
        "the thread's latest page"
    );

    s.inside(1_001);
    assert!(s.driver.session.thread_for_chat(CHAT).is_some());
    assert!(shown(&s, 1_001), "the old reply, in the thread");
    assert!(
        s.driver
            .session
            .search
            .chat_search
            .jump
            .is_ready_at(MessageId(1_001))
    );

    s.inside(3_001);
    assert!(s.driver.session.thread_for_chat(CHAT).is_none(), "left");
    s.assert_landed(None, 3_001);
}

/// Saved Messages: a sublist pages older until it reaches the target, and a
/// jump from outside goes to Saved Messages itself.
#[test]
fn a_saved_messages_sublist_seeks_its_old_message() {
    let saved = |topic: i64| json!({"@type": "messageTopicSavedMessages", "saved_messages_topic_id": topic});
    let rows = (1_000..1_200)
        .map(|id| (id, saved(77)))
        .chain((3_000..3_100).map(|id| (id, saved(88))))
        .collect();
    let mut s = Server::new(ME, rows);
    s.ingest(&json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": ME.to_string()}}));
    s.ingest(
        &json!({"@type": "updateNewChat", "chat": {"id": ME, "title": "Me",
        "type": {"@type": "chatTypePrivate", "user_id": ME}, "unread_count": 0}}),
    );
    s.open(None);
    s.driver.open_saved_sublist(77).unwrap();
    s.serve();

    s.inside(1_010);
    assert!(
        s.driver
            .session
            .search
            .chat_search
            .jump
            .is_ready_at(MessageId(1_010))
    );
    let sublist = s.driver.session.threads.saved.sublist.as_ref().unwrap();
    assert!(sublist.history.messages.get(&1_010).is_some());

    s.outside(3_001);
    assert!(s.driver.session.threads.saved.sublist.is_none());
    s.assert_landed(None, 3_001);
}

#[test]
fn a_chat_window_jumps_in_its_own_view() {
    let mut s = Server::forum();
    s.open(Some(7));
    s.driver.open_chat_window(CHAT).unwrap();
    s.serve();
    s.driver.with_window_chat(CHAT, |driver| {
        driver
            .jump_to_message_from_outside(MessageId(1_001))
            .unwrap();
    });
    // Each step runs with the window's view in place, as its frame does.
    for _ in 0..20 {
        s.driver.with_window_chat(CHAT, |driver| {
            driver.advance_jump().unwrap();
        });
        let sent = s.recorder.snapshot();
        let Some(raw) = sent.get(s.served) else {
            break;
        };
        s.served += 1;
        let ask: Value = serde_json::from_str(raw).unwrap();
        if let Some(mut answer) = s.answer(&ask) {
            answer["@extra"] = ask["@extra"].clone();
            s.ingest(&answer);
        }
    }
    s.driver.with_window_chat(CHAT, |driver| {
        assert_eq!(driver.session.open_forum_topic(), Some(3));
        assert!(
            driver
                .session
                .search
                .chat_search
                .jump
                .is_ready_at(MessageId(1_001))
        );
    });
}

#[test]
fn the_corner_buttons_count_and_walk_the_open_topic() {
    let mut s = Server::forum();
    s.unread = vec![1_003, 2_003];
    s.open(Some(3));
    s.driver
        .jump_to_unread_marker(UnreadJumpKind::Mention)
        .unwrap();
    s.serve();
    s.assert_landed(Some(3), 1_003);
    let asked = s.recorder.snapshot();
    let search = asked
        .iter()
        .find(|sent| sent.contains("searchMessagesFilterUnreadMention"))
        .unwrap();
    assert!(search.contains("\"forum_topic_id\":3"), "{search}");
    // "Mark all as read" in the topic reads the topic's.
    s.driver
        .read_all_unread_markers(UnreadJumpKind::PollVote)
        .unwrap();
    assert!(
        s.recorder
            .snapshot()
            .iter()
            .any(|sent| sent.contains("readAllForumTopicPollVotes"))
    );
}

#[test]
fn a_corner_answer_after_the_topic_changed_does_not_pull_the_view_back() {
    let mut s = Server::forum();
    s.unread = vec![1_003];
    s.open(Some(3));
    s.driver
        .jump_to_unread_marker(UnreadJumpKind::Mention)
        .unwrap();
    s.driver.select_topic(7).unwrap();
    s.serve();
    assert_eq!(s.driver.session.open_forum_topic(), Some(7));
}

#[test]
fn a_date_picked_in_a_topic_stays_in_it() {
    let mut s = Server::forum();
    s.open(Some(3));
    // `getChatMessageByDate` names a message of another topic.
    s.driver
        .jump_to_message_with(MessageId(510), crate::state::DateJumpMode::Next)
        .unwrap();
    s.serve();
    assert_eq!(s.driver.session.open_forum_topic(), Some(3));
    let landed = s
        .driver
        .session
        .search
        .chat_search
        .jump
        .message_id()
        .unwrap();
    assert!((1_000..1_100).contains(&landed.0), "{landed:?}");
}

#[test]
fn a_message_that_cannot_be_found_is_reported() {
    let mut s = Server::forum();
    s.open(Some(3));
    s.outside(999_999);
    assert!(s.driver.session.take_missing_jump());
    assert!(!s.driver.session.take_missing_jump(), "said once");
}

#[test]
fn a_late_topic_answer_after_the_person_moved_on_is_dropped() {
    let mut s = Server::forum();
    s.open(Some(7));
    s.driver
        .jump_to_message_from_outside(MessageId(1_001))
        .unwrap();
    s.driver.select_topic(1).unwrap();
    s.serve();
    assert_eq!(s.driver.session.open_forum_topic(), Some(1));
    assert_eq!(
        s.driver.session.search.chat_search.jump,
        ChatSearchJump::None
    );
}

/// The gallery's "Go To Message" keeps a forum read as one list as it is.
#[test]
fn the_gallery_stays_in_view_as_messages() {
    let mut s = Server::supergroup(false, true, false, forum_rows());
    s.open(None);
    s.driver
        .jump_to_shared_media_item(MessageId(1_001))
        .unwrap();
    s.serve();
    s.assert_landed(None, 1_001);
}

/// A reply header, in-chat search or the pinned bar inside a topic, to a
/// message of another one: loaded here already, and not.
#[test]
fn an_inside_jump_to_another_topic_opens_it() {
    let mut s = Server::forum();
    s.open(Some(3));
    s.open(Some(7));
    // Topic 3's latest page stays cached.
    s.inside(1_095);
    s.assert_landed(Some(3), 1_095);
    let mut s = Server::forum();
    s.open(Some(7));
    s.inside(1_001);
    s.assert_landed(Some(3), 1_001);
}

#[test]
fn the_mention_button_lands_in_a_forum_read_as_one_list() {
    let mut s = Server::supergroup(false, true, false, forum_rows());
    s.unread = vec![1_003];
    s.open(None);
    s.driver
        .jump_to_unread_marker(UnreadJumpKind::Mention)
        .unwrap();
    s.serve();
    s.assert_landed(None, 1_003);
}

fn jump(s: &mut Server, id: i64) {
    s.driver
        .jump_to_message_from_outside(MessageId(id))
        .unwrap();
}

/// The last wish wins, however early it comes.
#[test]
fn two_quick_jumps_land_on_the_second() {
    for (first, second, topic) in [(1_001, 1_002, 3), (1_001, 510, 1), (510, 2_001, 7)] {
        let mut s = Server::forum();
        s.open(Some(7));
        jump(&mut s, first);
        jump(&mut s, second);
        s.serve();
        s.assert_landed(Some(topic), second);
    }
    // The second asked while the first's page is out.
    let mut s = Server::forum();
    s.open(Some(3));
    jump(&mut s, 1_001);
    jump(&mut s, 1_040);
    s.serve();
    s.assert_landed(Some(3), 1_040);
}

#[test]
fn a_jump_while_the_topics_first_page_loads_lands() {
    let mut s = Server::forum();
    s.open(None);
    s.driver.select_topic(3).unwrap();
    // The first page is out and unanswered.
    jump(&mut s, 1_001);
    s.serve();
    s.assert_landed(Some(3), 1_001);
    assert!(!s.driver.session.topic_around_in_flight(CHAT, 3));
}

#[test]
fn a_chat_switched_while_get_message_is_out_drops_the_jump() {
    let mut s = Server::forum();
    s.ingest(
        &json!({"@type": "updateNewChat", "chat": {"id": 7, "title": "A",
        "type": {"@type": "chatTypePrivate", "user_id": 7}, "unread_count": 0}}),
    );
    s.open(Some(7));
    jump(&mut s, 1_001);
    s.driver.select_chat(ChatId(7)).unwrap();
    s.serve();
    assert_eq!(s.driver.session.open_chat_id(), Some(ChatId(7)));
    assert_eq!(
        s.driver.session.search.chat_search.jump,
        ChatSearchJump::None
    );
}

/// A lost request ends the wait too.
#[test]
fn a_jump_whose_answer_never_comes_is_reported_missing() {
    let mut s = Server::forum();
    s.open(Some(7));
    s.ingest(&json!({"@type": "updateConnectionState",
        "state": {"@type": "connectionStateReady"}}));
    jump(&mut s, 1_001);
    let later = crate::clock::Instant::now() + std::time::Duration::from_secs(600);
    s.driver
        .session
        .sweep_stale_requests(later, std::time::Duration::from_secs(1), |_| false);
    assert!(s.driver.session.take_missing_jump());
}

/// After a jump into the middle of a topic, the newer pages reach the
/// newest message with no gap, and a live message waits its turn.
#[test]
fn scrolling_down_from_a_jump_reaches_the_newest_with_no_gap() {
    let mut s = Server::forum();
    s.open(Some(3));
    s.outside(1_001);
    let ids = |s: &Server| -> Vec<i64> {
        let rows = s.driver.session.shown_history(CHAT).unwrap();
        rows.keys().copied().collect()
    };
    let newest = *ids(&s).last().unwrap();
    assert!(newest < 1_099, "the window stops short: {newest}");
    s.rows.push(forum_row(1_100, 3));
    let live = s.message(1_100).unwrap();
    s.ingest(&json!({"@type": "updateNewMessage", "message": live}));
    assert_eq!(*ids(&s).last().unwrap(), newest, "held out of the window");
    for _ in 0..20 {
        s.driver.fetch_topic_history_newer().unwrap();
        s.serve();
    }
    assert_eq!(ids(&s), (1_000..=1_100).collect::<Vec<_>>());
}

#[test]
fn the_down_button_after_a_jump_shows_the_latest_page() {
    let mut s = Server::forum();
    s.open(Some(3));
    s.outside(1_001);
    s.driver.topic_jump_to_latest().unwrap();
    s.serve();
    let rows = s.driver.session.shown_history(CHAT).unwrap();
    let ids: Vec<i64> = rows.keys().copied().collect();
    assert_eq!(ids.last(), Some(&1_099));
    assert!(ids.windows(2).all(|pair| pair[1] == pair[0] + 1), "{ids:?}");
}

/// Each corner button lands on its message: with the topic open and in the
/// forum read as one list. Another topic's marks show no button here.
#[test]
fn every_corner_button_lands_on_its_message() {
    for kind in [UnreadJumpKind::Reaction, UnreadJumpKind::PollVote] {
        for as_topics in [true, false] {
            let mut s = Server::supergroup(as_topics, true, false, forum_rows());
            s.unread = vec![1_003];
            let topic = as_topics.then_some(3);
            s.open(topic);
            s.driver.jump_to_unread_marker(kind).unwrap();
            s.serve();
            s.assert_landed(topic, 1_003);
        }
    }
}

#[test]
fn a_topic_without_marks_has_no_corner_count() {
    let mut s = Server::forum();
    s.ingest(
        &json!({"@type": "updateChatUnreadMentionCount", "chat_id": CHAT.0,
        "unread_mention_count": 2}),
    );
    s.open(Some(7));
    assert_eq!(s.driver.session.corner_counts(CHAT), (0, 0, 0));
}

/// Issue 1689: the in-chat search names the conversation on screen, a comment
/// thread and a Saved Messages sublist as much as a forum topic.
#[test]
fn a_search_names_the_thread_or_sublist_it_was_opened_in() {
    let search_topic = |s: &mut Server| {
        assert!(s.driver.open_chat_search().unwrap());
        let ChatSearchQueryOutcome::Debounced { token } =
            s.driver.set_chat_search_query("m").unwrap()
        else {
            panic!("a typed query waits");
        };
        s.driver.commit_debounced_chat_search(token).unwrap();
        s.recorder
            .snapshot()
            .iter()
            .rev()
            .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
            .find(|ask| ask["@type"] == "searchChatMessages" && ask["query"] == "m")
            .map(|ask| ask["topic_id"].clone())
    };
    let rows = (500..510)
        .map(|id| {
            (
                id,
                json!({"@type": "messageTopicThread", "message_thread_id": 500}),
            )
        })
        .collect();
    let mut s = Server::supergroup(false, false, false, rows);
    s.open(None);
    s.driver.open_thread(CHAT, MessageId(500)).unwrap();
    let ask = s.recorder.snapshot().last().unwrap().clone();
    let ask: Value = serde_json::from_str(&ask).unwrap();
    let root = s.message(500).unwrap();
    s.ingest(
        &json!({"@type": "messageThreadInfo", "@extra": ask["@extra"], "chat_id": CHAT.0,
        "message_thread_id": 500, "messages": [root],
        "reply_info": {"@type": "messageReplyInfo", "reply_count": 9,
            "last_read_inbox_message_id": 509, "last_message_id": 509}}),
    );
    s.driver.start_thread_in_open_chat().unwrap();
    s.serve();
    let asked = search_topic(&mut s).expect("a search went out");
    assert_eq!(asked["@type"], "messageTopicThread", "{asked}");

    let rows = (1..5)
        .map(|id| {
            let topic =
                json!({"@type": "messageTopicSavedMessages", "saved_messages_topic_id": 77});
            (id, topic)
        })
        .collect();
    let mut s = Server::new(ME, rows);
    s.ingest(&json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": ME.to_string()}}));
    s.ingest(
        &json!({"@type": "updateNewChat", "chat": {"id": ME, "title": "Me",
        "type": {"@type": "chatTypePrivate", "user_id": ME}, "unread_count": 0}}),
    );
    s.open(None);
    s.driver.open_saved_sublist(77).unwrap();
    s.serve();
    let asked = search_topic(&mut s).expect("a search went out");
    assert_eq!(asked["saved_messages_topic_id"], 77, "{asked}");
}

/// Issue 1689: a day picked from a comment thread's search stays in the
/// thread, though `getChatMessageByDate` answers from the whole chat.
#[test]
fn a_date_picked_in_a_thread_stays_in_the_thread() {
    let thread = json!({"@type": "messageTopicThread", "message_thread_id": 500});
    let rows: Vec<Row> = std::iter::once((500, thread.clone()))
        .chain((1_000..1_100).map(|id| (id, thread.clone())))
        .chain((3_000..3_100).map(|id| (id, Value::Null)))
        .collect();
    let mut s = Server::supergroup(false, false, false, rows);
    s.open(None);
    s.driver.open_thread(CHAT, MessageId(500)).unwrap();
    let ask = s.recorder.snapshot().last().unwrap().clone();
    let ask: Value = serde_json::from_str(&ask).unwrap();
    let root = s.message(500).unwrap();
    s.ingest(
        &json!({"@type": "messageThreadInfo", "@extra": ask["@extra"], "chat_id": CHAT.0,
        "message_thread_id": 500, "messages": [root],
        "reply_info": {"@type": "messageReplyInfo", "reply_count": 100,
            "last_read_inbox_message_id": 1_099, "last_message_id": 1_099}}),
    );
    s.driver.start_thread_in_open_chat().unwrap();
    s.serve();
    s.driver
        .jump_to_message_with(MessageId(3_001), crate::state::DateJumpMode::Next)
        .unwrap();
    s.serve();
    assert!(s.driver.session.thread_for_chat(CHAT).is_some(), "stays");
}

/// Issue 1689: the calendar of a Saved Messages sublist counts its days,
/// and a day picked there stays in it.
#[test]
fn a_sublists_calendar_and_date_are_its_own() {
    let topic = json!({"@type": "messageTopicSavedMessages", "saved_messages_topic_id": 77});
    let rows: Vec<Row> = (1_000..1_100)
        .chain(4_000..4_100)
        .map(|id| (id, topic.clone()))
        .chain((3_000..3_100).map(|id| (id, Value::Null)))
        .collect();
    let mut s = Server::new(ME, rows);
    s.ingest(&json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": ME.to_string()}}));
    s.ingest(
        &json!({"@type": "updateNewChat", "chat": {"id": ME, "title": "Me",
        "type": {"@type": "chatTypePrivate", "user_id": ME}, "unread_count": 0}}),
    );
    s.open(None);
    s.driver.open_saved_sublist(77).unwrap();
    s.serve();
    // Days are only counted for a media tab of the search.
    assert!(s.driver.open_chat_search().unwrap());
    s.driver
        .set_chat_search_media(crate::search_filters::SearchMediaKind::Photos)
        .unwrap();
    s.driver.open_history_calendar().unwrap();
    let asked = s
        .recorder
        .snapshot()
        .iter()
        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
        .find(|ask| ask["@type"] == "getChatMessageCalendar")
        .expect("the calendar is asked for");
    assert_eq!(asked["topic_id"]["saved_messages_topic_id"], 77, "{asked}");
    s.driver.close_history_calendar();
    s.served = s.recorder.snapshot().len();
    s.driver
        .jump_to_message_with(MessageId(3_050), crate::state::DateJumpMode::Next)
        .unwrap();
    s.serve();
    assert!(s.driver.session.threads.saved.sublist.is_some(), "stays");
    // The message found is of another topic: the sublist's next one.
    let jump = s.driver.session.search.chat_search.jump;
    assert!(jump.is_ready_at(MessageId(4_000)), "{jump:?}");
}

/// Types `query` in the open search and lets its quiet window end.
fn search_for(s: &mut Server, query: &str) {
    let ChatSearchQueryOutcome::Debounced { token } =
        s.driver.set_chat_search_query(query).unwrap()
    else {
        panic!("a typed query waits");
    };
    s.driver.commit_debounced_chat_search(token).unwrap();
}

/// Issue 1689: on a forum's "All" tab the messages are on screen, so the
/// newest hit is scrolled to there.
#[test]
fn results_on_the_all_tab_scroll_without_leaving_it() {
    let mut s = Server::supergroup(true, true, true, forum_rows());
    s.open(None);
    assert!(s.driver.open_chat_search().unwrap());
    search_for(&mut s, "m");
    s.serve();
    assert_eq!(s.driver.session.open_forum_topic(), None, "stays on All");
    let jump = s.driver.session.search.chat_search.jump;
    assert!(jump.is_ready_at(MessageId(2_099)), "{jump:?}");
}

/// Issue 1689: an answer for the topic left moves nothing.
#[test]
fn a_late_answer_of_the_topic_left_moves_nothing() {
    let mut s = Server::forum();
    s.open(Some(3));
    assert!(s.driver.open_chat_search().unwrap());
    search_for(&mut s, "m");
    s.driver.select_topic(7).unwrap();
    s.serve();
    assert_eq!(s.driver.session.open_forum_topic(), Some(7));
}

/// Issue 1689: a sublist picked while all of Saved Messages is searched
/// narrows the search to it.
#[test]
fn picking_a_sublist_narrows_the_search() {
    let topic = json!({"@type": "messageTopicSavedMessages", "saved_messages_topic_id": 77});
    let rows: Vec<Row> = (1..5).map(|id| (id, topic.clone())).collect();
    let mut s = Server::new(ME, rows);
    s.ingest(&json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": ME.to_string()}}));
    s.ingest(
        &json!({"@type": "updateNewChat", "chat": {"id": ME, "title": "Me",
        "type": {"@type": "chatTypePrivate", "user_id": ME}, "unread_count": 0}}),
    );
    s.open(None);
    assert!(s.driver.open_chat_search().unwrap());
    search_for(&mut s, "m");
    s.serve();
    s.driver.open_saved_sublist(77).unwrap();
    let asked = s
        .recorder
        .snapshot()
        .iter()
        .rev()
        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
        .find(|ask| ask["@type"] == "searchChatMessages" && ask["query"] == "m")
        .expect("the search");
    assert_eq!(asked["topic_id"]["saved_messages_topic_id"], 77, "{asked}");
}

/// Results from a forum's topic list are not on screen: the first press of
/// either button goes to the selected one, and from then on they step.
#[test]
fn the_first_press_shows_the_result_not_yet_shown() {
    for older_first in [true, false] {
        let mut s = Server::forum();
        s.open(None);
        assert!(s.driver.open_chat_search().unwrap());
        search_for(&mut s, "m");
        s.serve();
        assert_eq!(s.driver.session.open_forum_topic(), None);
        let press = |s: &mut Server, older: bool| {
            if older {
                s.driver.chat_search_older().unwrap();
            } else {
                s.driver.chat_search_newer().unwrap();
            }
            s.serve();
            s.driver.session.search.chat_search.selected()
        };
        assert_eq!(press(&mut s, older_first), Some(0), "older: {older_first}");
        let jump = s.driver.session.search.chat_search.jump;
        assert!(jump.is_ready_at(MessageId(2_099)), "{jump:?}");
        assert_eq!(press(&mut s, true), Some(1));
        assert_eq!(press(&mut s, false), Some(0));
    }
}
