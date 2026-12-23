//! A row counts as seen only in the view it was painted in: leaving a reply
//! thread or a topic reports none of its rows for what is shown next.
use super::*;
use gpui_kit::{AnyWindowHandle, Context, Window};

const GROUP: ChatId = ChatId(-1_000_000_000_014);
const ROOT: i64 = 1_001;
const REPLY: i64 = 2_900;
const LAST_READ: i64 = 1_050;

fn group_message(id: i64) -> Value {
    json!({"@type": "message", "id": id, "chat_id": GROUP.0, "is_outgoing": false,
        "date": 1_790_000_000 + id,
        "sender_id": {"@type": "messageSenderUser", "user_id": 81},
        "content": {"@type": "messageText", "text":
            {"@type": "formattedText", "text": format!("message {id}"), "entities": []}}})
}

fn thread_message(id: i64) -> Value {
    let mut message = group_message(id);
    message["topic_id"] = json!({"@type": "messageTopicThread", "message_thread_id": ROOT});
    message
}

fn group_answer(ask: &Value) -> Option<Value> {
    if ask["@type"] == "viewMessages" {
        return Some(json!({"@type": "ok"}));
    }
    if ask["chat_id"] != GROUP.0 {
        return None;
    }
    let messages = |ids: Vec<i64>| {
        let rows: Vec<Value> = ids.into_iter().map(group_message).collect();
        json!({"@type": "messages", "total_count": rows.len(), "messages": rows})
    };
    let number = |key: &str| ask[key].as_i64().unwrap_or(0);
    Some(match ask["@type"].as_str()? {
        "getChatHistory" => messages(page(
            (1_001..=1_100).collect(),
            number("from_message_id"),
            number("offset"),
            number("limit"),
        )),
        "getMessageThread" => json!({"@type": "messageThreadInfo", "chat_id": GROUP.0,
            "message_thread_id": ROOT, "unread_message_count": 1,
            "messages": [group_message(ROOT)]}),
        "getMessageThreadHistory" => {
            let rows: Vec<Value> = page(
                vec![ROOT, REPLY],
                number("from_message_id"),
                number("offset"),
                number("limit"),
            )
            .into_iter()
            .map(thread_message)
            .collect();
            json!({"@type": "messages", "total_count": rows.len(), "messages": rows})
        }
        _ => return None,
    })
}

/// The `viewMessages` sent from `from` on, as (source, ids).
fn views(forum: &mut Forum, from: usize) -> Vec<(String, Vec<i64>)> {
    forum
        .sent()
        .into_iter()
        .skip(from)
        .filter(|ask| ask["@type"] == "viewMessages")
        .map(|ask| {
            (
                ask["source"]["@type"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                ask["message_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_i64)
                    .collect(),
            )
        })
        .collect()
}

type Server = Box<dyn Fn(&Value) -> Option<Value>>;

/// Which window a case drives: the main one, or the group's own.
#[derive(Clone, Copy)]
struct Pane {
    window: AnyWindowHandle,
    scope: Option<ChatId>,
}

impl Forum {
    /// Run `f` in `pane`, and draw what it changed, answering nothing.
    fn in_pane<R>(
        &mut self,
        pane: Pane,
        f: impl FnOnce(&mut QuillApp, &mut Window, &mut Context<QuillApp>) -> R,
    ) -> R {
        let app = self.app.clone();
        let out = self
            .vcx
            .cx
            .update_window(pane.window, |_, window, cx| {
                app.update(cx, |app, cx| {
                    app.in_window_scope(pane.scope, cx, |app, cx| f(app, window, cx))
                        .expect("the window's state")
                })
            })
            .expect("the window");
        self.frames();
        out
    }

    /// The group, 50 messages unread, in the main window or its own.
    fn open_unread_group(&mut self, own_window: bool) -> Pane {
        self.open_group_with(own_window, Box::new(group_answer))
    }

    /// The same, with `server` answering for the group.
    fn open_group_with(&mut self, own_window: bool, server: Server) -> Pane {
        self.custom = Some(server);
        self.take(
            json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
            "id": 14, "status": {"@type": "chatMemberStatusMember"}}}),
        );
        self.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": GROUP.0,
            "title": "Group", "unread_count": 50, "last_read_inbox_message_id": LAST_READ,
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 14, "is_channel": false},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "8", "is_pinned": false}]}}),
        );
        self.serve();
        let main = self.vcx.update(|window, _| window.window_handle());
        if !own_window {
            self.update(|app, window, cx| app.select_listed_chat(GROUP, window, cx));
            return Pane {
                window: main,
                scope: None,
            };
        }
        self.update(|app, window, cx| app.open_chat_in_new_window(GROUP, window, cx));
        let other = self
            .vcx
            .windows()
            .into_iter()
            .find(|window| *window != main)
            .expect("the chat window");
        self.vcx
            .cx
            .update_window(other, |_, window, _| window.activate_window())
            .expect("the chat window");
        self.serve();
        Pane {
            window: other,
            scope: Some(GROUP),
        }
    }
}

/// Open the thread under `ROOT`, then go back to the group and draw.
fn leave_a_read_thread(cx: &mut TestAppContext, own_window: bool, marked: bool) {
    let mut forum = Forum::new(cx);
    let pane = forum.open_unread_group(own_window);
    forum.in_pane(pane, |app, window, cx| {
        app.open_thread_view(GROUP, MessageId(ROOT), window, cx)
    });
    forum.serve();
    let painted = forum.in_pane(pane, |app, _, _| format!("{:?}", app.history.seen.borrow()));
    let asked: Vec<String> = forum
        .sent()
        .iter()
        .filter(|ask| ask["chat_id"] == GROUP.0)
        .map(|ask| ask.to_string())
        .collect();
    assert!(
        painted.contains(&REPLY.to_string()),
        "painted: {painted} {asked:#?}"
    );
    if marked {
        forum.take(
            json!({"@type": "updateChatIsMarkedAsUnread", "chat_id": GROUP.0,
            "is_marked_as_unread": true}),
        );
        forum.serve();
    }
    let before = forum.sent().len();
    forum.in_pane(pane, |app, window, cx| app.leave_thread_view(window, cx));
    let leaked = views(&mut forum, before)
        .into_iter()
        .any(|(source, ids)| source == "messageSourceChatHistory" && ids.contains(&REPLY));
    assert!(!leaked, "{:?}", views(&mut forum, before));
    // Ordinary reading goes on: the group's rows on screen, and only those.
    forum.serve();
    let after = views(&mut forum, before);
    let on_screen: Vec<i64> = forum.in_pane(pane, |app, _, _| {
        app.history
            .on_screen
            .borrow()
            .iter()
            .map(|id| id.0)
            .collect()
    });
    assert!(!after.is_empty(), "the group is read again");
    for (source, ids) in &after {
        assert_eq!(source, "messageSourceChatHistory");
        assert!(
            ids.iter().all(|id| on_screen.contains(id)),
            "viewed {ids:?}, on screen {on_screen:?}"
        );
    }
}

#[gpui_kit::test]
fn leaving_a_thread_reads_none_of_it_in_the_group(cx: &mut TestAppContext) {
    leave_a_read_thread(cx, false, false);
}

#[gpui_kit::test]
fn leaving_a_thread_of_a_marked_group_reads_none_of_it(cx: &mut TestAppContext) {
    leave_a_read_thread(cx, false, true);
}

#[gpui_kit::test]
fn leaving_a_thread_in_a_chat_window_reads_none_of_it(cx: &mut TestAppContext) {
    leave_a_read_thread(cx, true, false);
}

#[gpui_kit::test]
fn leaving_a_thread_of_a_marked_group_in_its_window_reads_none_of_it(cx: &mut TestAppContext) {
    leave_a_read_thread(cx, true, true);
}

/// Talk's rows, newer than Photos', are never sent for another view.
fn leave_talk_for(cx: &mut TestAppContext, leave: fn(&mut QuillApp, &mut Context<QuillApp>)) {
    let mut forum = Forum::new(cx);
    forum.custom = Some(Box::new(|ask| {
        (ask["@type"] == "viewMessages").then(|| json!({"@type": "ok"}))
    }));
    forum.open_forum();
    forum.open_topic(TALK);
    let before = forum.sent().len();
    forum.app.update(&mut forum.vcx, leave);
    forum.frames();
    let talk =
        |(source, ids): &(String, Vec<i64>)| (source.clone(), ids.iter().any(|id| *id >= 2_000));
    let leaked: Vec<_> = views(&mut forum, before)
        .iter()
        .map(talk)
        .filter(|(_, talk)| *talk)
        .collect();
    assert!(leaked.is_empty(), "{:?}", views(&mut forum, before));
}

#[gpui_kit::test]
fn leaving_a_topic_for_another_sends_none_of_its_rows(cx: &mut TestAppContext) {
    leave_talk_for(cx, |app, cx| app.select_topic_ui(PHOTOS, cx));
}

#[gpui_kit::test]
fn leaving_a_topic_for_view_as_messages_sends_none_of_its_rows(cx: &mut TestAppContext) {
    leave_talk_for(cx, |app, cx| {
        app.deselect_topic_ui(cx);
        if let Some(live) = app.live.as_mut() {
            let _ = live.driver.toggle_view_as_topics(FORUM, false);
        }
        cx.notify();
    });
}

/// `viewMessages` from `from` on: the ids each source was sent, merged.
fn sent_as(forum: &mut Forum, from: usize, source: &str) -> Vec<i64> {
    let mut ids: Vec<i64> = views(forum, from)
        .into_iter()
        .filter(|(sent, _)| sent == source)
        .flat_map(|(_, ids)| ids)
        .collect();
    ids.sort_unstable();
    ids
}

/// A forced redraw of the same view with the same rows sends nothing.
fn expect_no_second_report(forum: &mut Forum) {
    let before = forum.sent().len();
    for _ in 0..3 {
        forum.app.update(&mut forum.vcx, |_, cx| cx.notify());
        forum.frames();
    }
    assert_eq!(views(forum, before), []);
}

const SMALL: ChatId = ChatId(-1_000_000_000_017);
const SAME: [i64; 3] = [1_010, 1_011, 1_012];

/// A forum of three messages, all of "Photos".
fn small_forum_answer(ask: &Value) -> Option<Value> {
    if ask["@type"] == "viewMessages" {
        return Some(json!({"@type": "ok"}));
    }
    if ask["chat_id"] != SMALL.0 {
        return None;
    }
    let number = |key: &str| ask[key].as_i64().unwrap_or(0);
    Some(match ask["@type"].as_str()? {
        // A topic's page is a search with no filter.
        "getChatHistory" | "getForumTopicHistory" | "searchChatMessages"
            if ask["filter"].is_null() =>
        {
            let rows: Vec<Value> = page(
                SAME.to_vec(),
                number("from_message_id"),
                number("offset"),
                number("limit"),
            )
            .into_iter()
            .map(|id| {
                let mut row = message(id);
                row["chat_id"] = json!(SMALL.0);
                row
            })
            .collect();
            let kind = if ask["@type"] == "searchChatMessages" {
                "foundChatMessages"
            } else {
                "messages"
            };
            json!({"@type": kind, "total_count": rows.len(), "messages": rows,
                "next_from_message_id": 0})
        }
        "getForumTopics" => {
            let mut photos = topic(PHOTOS, "Photos");
            photos["info"]["chat_id"] = json!(SMALL.0);
            json!({"@type": "forumTopics", "total_count": 1, "topics": [photos],
                "next_offset_date": 0, "next_offset_message_id": 0,
                "next_offset_forum_topic_id": 0})
        }
        _ => return None,
    })
}

/// Every row loaded is in one topic and on screen: "All" and the topic
/// paint the same ids, and each view reads them as itself.
#[gpui_kit::test]
fn the_same_rows_in_all_and_in_their_topic_are_read_in_each(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.custom = Some(Box::new(small_forum_answer));
    forum.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 17, "is_forum": true, "status": {"@type": "chatMemberStatusMember"}}}),
    );
    forum.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": SMALL.0,
        "title": "Small", "view_as_topics": false, "unread_count": 0,
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 17, "is_channel": false},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "7", "is_pinned": false}]}}),
    );
    forum.serve();
    forum.update(|app, window, cx| app.select_listed_chat(SMALL, window, cx));
    assert_eq!(sent_as(&mut forum, 0, "messageSourceChatHistory"), SAME);
    expect_no_second_report(&mut forum);

    let before = forum.sent().len();
    forum.open_topic(PHOTOS);
    assert_eq!(
        sent_as(&mut forum, before, "messageSourceForumTopicHistory"),
        SAME
    );
    expect_no_second_report(&mut forum);

    let before = forum.sent().len();
    forum.update(|app, _, cx| app.deselect_topic_ui(cx));
    assert_eq!(
        sent_as(&mut forum, before, "messageSourceChatHistory"),
        SAME
    );
    expect_no_second_report(&mut forum);
}

/// A thread opened from its own group, when both paint the same rows.
#[gpui_kit::test]
fn the_same_rows_in_a_group_and_its_thread_are_read_in_each(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_group_with(
        false,
        Box::new(|ask| {
            if ask["@type"] == "getChatHistory" && ask["chat_id"] == GROUP.0 {
                let number = |key: &str| ask[key].as_i64().unwrap_or(0);
                let rows: Vec<Value> = page(
                    vec![ROOT, REPLY],
                    number("from_message_id"),
                    number("offset"),
                    number("limit"),
                )
                .into_iter()
                .map(group_message)
                .collect();
                return Some(
                    json!({"@type": "messages", "total_count": rows.len(), "messages": rows}),
                );
            }
            // No root ahead of the history, so the thread's first painted
            // rows are already the group's two.
            let mut answer = group_answer(ask)?;
            if ask["@type"] == "getMessageThread" {
                answer["messages"] = json!([]);
            }
            Some(answer)
        }),
    );
    assert_eq!(
        sent_as(&mut forum, 0, "messageSourceChatHistory"),
        [ROOT, REPLY]
    );
    let before = forum.sent().len();
    forum.update(|app, window, cx| app.open_thread_view(GROUP, MessageId(ROOT), window, cx));
    assert_eq!(
        sent_as(&mut forum, before, "messageSourceMessageThreadHistory"),
        [ROOT, REPLY]
    );
    expect_no_second_report(&mut forum);
}
