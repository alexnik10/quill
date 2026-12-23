//! The round down button in a topic, pressed after scrolling up by hand
//! (@BateauSD on issue 1689: "86 unread, nothing happens").
use super::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, ScrollDelta, ScrollEvent, point};

const LONG: i32 = 9;
const FIRST: i64 = 10_000;
const UNREAD: i64 = 86;

fn long_message(id: i64) -> Value {
    let mut message = message(id);
    message["topic_id"]["forum_topic_id"] = json!(LONG);
    message
}

/// A topic of `len` messages with `unread` of them unread, answered as
/// TDLib answers it.
fn long_topic(len: i64, unread: i64) -> Box<dyn Fn(&Value) -> Option<Value>> {
    let ids: Vec<i64> = (FIRST..FIRST + len).collect();
    let newest = FIRST + len - 1;
    Box::new(move |ask| {
        let number = |key: &str| ask[key].as_i64().unwrap_or(0);
        let topic_asked = ask["topic_id"]["forum_topic_id"]
            .as_i64()
            .or_else(|| ask["forum_topic_id"].as_i64());
        let rows = |ids: Vec<i64>| -> Vec<Value> { ids.into_iter().map(long_message).collect() };
        match ask["@type"].as_str()? {
            "getForumTopics" | "getForumTopic" => {
                let mut long = topic(LONG, "Long");
                long["unread_count"] = json!(unread);
                long["last_read_inbox_message_id"] = json!(newest - unread);
                long["last_message"] = long_message(newest);
                long["unread_mention_count"] = json!(0);
                if ask["@type"] == "getForumTopic" {
                    return (number("forum_topic_id") == i64::from(LONG)).then_some(long);
                }
                Some(
                    json!({"@type": "forumTopics", "total_count": 1, "topics": [long],
                    "next_offset_date": 0, "next_offset_message_id": 0,
                    "next_offset_forum_topic_id": 0}),
                )
            }
            "searchChatMessages"
                if topic_asked == Some(i64::from(LONG)) && ask["filter"].is_null() =>
            {
                let from = number("from_message_id");
                let offset = number("offset");
                if offset < 0 {
                    // A newer page: `-offset` messages above `from`, and it.
                    let found = page(ids.clone(), from, offset, number("limit"));
                    return Some(json!({"@type": "foundChatMessages",
                        "total_count": ids.len(), "messages": rows(found),
                        "next_from_message_id": 0}));
                }
                let older: Vec<i64> = ids
                    .iter()
                    .copied()
                    .filter(|id| from == 0 || *id < from)
                    .collect();
                let found = page(older, 0, 0, number("limit"));
                let next = found.last().copied().filter(|id| *id > FIRST).unwrap_or(0);
                Some(
                    json!({"@type": "foundChatMessages", "total_count": ids.len(),
                    "messages": rows(found), "next_from_message_id": next}),
                )
            }
            "getForumTopicHistory" if topic_asked == Some(i64::from(LONG)) => {
                let found = page(
                    ids.clone(),
                    number("from_message_id"),
                    number("offset"),
                    number("limit"),
                );
                Some(json!({"@type": "messages", "total_count": ids.len(),
                    "messages": rows(found)}))
            }
            _ => None,
        }
    })
}

/// One window of the app: the main one, or the forum's own.
struct Window {
    scope: Option<ChatId>,
    handle: AnyWindowHandle,
    vcx: VisualTestContext,
}

struct Shown {
    /// The messages on screen, oldest first.
    visible: Vec<i64>,
    newest_loaded: i64,
    oldest_loaded: i64,
}

impl Forum {
    /// The forum whose list holds only a topic of `len` messages.
    fn with_long_topic(cx: &mut TestAppContext, len: i64, unread: i64) -> Self {
        let mut forum = Self::new(cx);
        forum.custom = Some(long_topic(len, unread));
        // The list was preloaded before the answers above were in place.
        forum.update(|app, _, _| {
            let live = app.live.as_mut().expect("live");
            live.driver.refresh_forum_topics(FORUM).expect("asked");
        });
        forum
    }

    fn main_view(&mut self) -> Window {
        let handle = self.vcx.update(|window, _| window.window_handle());
        Window {
            scope: None,
            handle,
            vcx: VisualTestContext::from_window(handle, &self.vcx.cx),
        }
    }

    fn own_window(&mut self) -> Window {
        let main = self.vcx.update(|window, _| window.window_handle());
        self.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
        let handle = self
            .vcx
            .windows()
            .into_iter()
            .find(|window| *window != main)
            .expect("the chat window");
        Window {
            scope: Some(FORUM),
            handle,
            vcx: VisualTestContext::from_window(handle, &self.vcx.cx),
        }
    }

    fn select_long(&mut self, at: &Window) {
        let app = self.app.clone();
        let scope = at.scope;
        self.vcx
            .cx
            .update_window(at.handle, |_, _, cx| {
                app.update(cx, |app, cx| {
                    app.in_window_scope(scope, cx, |app, cx| app.select_topic_ui(LONG, cx));
                });
            })
            .expect("the window");
        self.serve();
    }

    fn shown(&mut self, at: &Window) -> Shown {
        self.serve();
        let scope = at.scope;
        self.app.update(&mut self.vcx, |app, cx| {
            app.in_window_scope(scope, cx, |app, _| {
                let (first, last) = app.history.scroll_view_probe.get().expect("painted");
                let rows = &app.history.rows;
                let visible = rows
                    .iter()
                    .enumerate()
                    .filter(|(ix, _)| (first..=last).contains(ix))
                    .filter_map(|(_, row)| row.last_id())
                    .map(|id| id.0)
                    .collect();
                Shown {
                    visible,
                    newest_loaded: rows
                        .iter()
                        .rev()
                        .find_map(|r| r.last_id())
                        .map_or(0, |i| i.0),
                    oldest_loaded: rows.iter().find_map(|r| r.last_id()).map_or(0, |i| i.0),
                }
            })
            .expect("the window's state")
        })
    }

    /// Wheel up over the history, as a person does, until `done`.
    fn scroll_up_until(&mut self, at: &mut Window, done: impl Fn(&Shown) -> bool) {
        for _ in 0..600 {
            let shown = self.shown(at);
            if done(&shown) {
                return;
            }
            let size = at.vcx.update(|window, _| window.viewport_size());
            at.vcx.simulate_event(ScrollEvent {
                position: point(size.width / 2., size.height / 2.),
                delta: ScrollDelta::Pixels(point(px(0.), px(2_000.))),
                ..Default::default()
            });
            at.vcx
                .executor()
                .advance_clock(std::time::Duration::from_millis(500));
            at.vcx.run_until_parked();
        }
        panic!("scrolling up never got there");
    }

    /// The number on the button, then a click on it.
    fn press(&mut self, at: &mut Window) -> String {
        self.serve();
        let button = || (ElementId::from("topic-history"), "jump-to-latest");
        at.vcx.update(|window, cx| window.render_frame(cx));
        let (centre, label) = at.vcx.update(|window, _| {
            let found = window.find(button());
            (
                found.bounds().center(),
                found.label().unwrap_or_default().to_string(),
            )
        });
        at.vcx
            .simulate_click(centre, gpui_kit::Modifiers::default());
        for _ in 0..3 {
            self.serve();
            at.vcx
                .executor()
                .advance_clock(std::time::Duration::from_secs(1));
            at.vcx.run_until_parked();
        }
        label
    }
}

fn label(unread: i64) -> String {
    quill::lang::tr_with(
        quill::lang::keys::Q_CHAT_JUMP_TO_BOTTOM,
        &[("unread_count", &unread.to_string())],
    )
}

/// `len` messages, scrolled up until `far` says so, then two presses.
fn first_unread_then_newest(
    cx: &mut TestAppContext,
    len: i64,
    own_window: bool,
    far: impl Fn(&Shown) -> bool,
    newest_dropped: bool,
) {
    let mut forum = Forum::with_long_topic(cx, len, UNREAD);
    forum.open_forum();
    let mut at = if own_window {
        forum.own_window()
    } else {
        forum.main_view()
    };
    forum.select_long(&at);
    let newest = FIRST + len - 1;
    let first_unread = newest - UNREAD + 1;
    // The forum's own count and read position, as TDLib gives a chat whose
    // topics have unread messages.
    forum.take(json!({"@type": "updateChatReadInbox", "chat_id": FORUM.0,
        "last_read_inbox_message_id": newest - UNREAD, "unread_count": UNREAD}));
    forum.serve();
    forum.scroll_up_until(&mut at, far);
    let before = forum.shown(&at);
    assert_eq!(before.newest_loaded < newest, newest_dropped, "the case");
    assert!(
        before.visible.iter().all(|id| *id < first_unread),
        "above it"
    );

    assert_eq!(forum.press(&mut at), label(UNREAD), "the topic's count");
    let shown = forum.shown(&at);
    assert!(
        shown.visible.contains(&first_unread),
        "first press: {:?} should show {first_unread}",
        shown.visible
    );
    assert!(!shown.visible.contains(&newest), "{:?}", shown.visible);

    forum.press(&mut at);
    let shown = forum.shown(&at);
    assert!(
        shown.visible.contains(&newest),
        "second press: {:?} should show {newest}",
        shown.visible
    );
}

#[gpui_kit::test]
fn down_with_the_newest_not_loaded(cx: &mut TestAppContext) {
    // Past the window's cap (1500 rows), scrolling up drops the newest.
    first_unread_then_newest(cx, 1_700, false, |shown| shown.oldest_loaded == FIRST, true);
}

#[gpui_kit::test]
fn down_with_every_message_loaded(cx: &mut TestAppContext) {
    first_unread_then_newest(
        cx,
        150,
        false,
        |shown| shown.oldest_loaded == FIRST && shown.visible.contains(&(FIRST + 1)),
        false,
    );
}

#[gpui_kit::test]
fn down_in_a_chat_window_with_the_newest_not_loaded(cx: &mut TestAppContext) {
    first_unread_then_newest(cx, 1_700, true, |shown| shown.oldest_loaded == FIRST, true);
}

#[gpui_kit::test]
fn down_in_a_read_topic_of_an_unread_chat(cx: &mut TestAppContext) {
    let mut forum = Forum::with_long_topic(cx, 150, 0);
    forum.open_forum();
    forum.take(json!({"@type": "updateChatReadInbox", "chat_id": FORUM.0,
        "last_read_inbox_message_id": 1_001, "unread_count": 40}));
    let mut at = forum.main_view();
    forum.select_long(&at);
    let newest = FIRST + 149;
    forum.scroll_up_until(&mut at, |shown| {
        !shown.visible.contains(&(FIRST + 100)) && shown.visible.iter().all(|id| *id < FIRST + 100)
    });
    let label = forum.press(&mut at);
    assert_eq!(
        label,
        quill::lang::tr(quill::lang::keys::Q_CHAT_JUMP_TO_BOTTOM_2),
        "no number: the topic has nothing unread"
    );
    let shown = forum.shown(&at);
    assert!(shown.visible.contains(&newest), "{:?}", shown.visible);
}
