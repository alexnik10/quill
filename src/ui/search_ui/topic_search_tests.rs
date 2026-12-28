//! Searching with a forum topic open stays in that topic (issue 1689;
//! tdesktop `ChatWidget::searchInTopic`): the real window over a live driver
//! whose `tdjson` answers as TDLib does. Needs the `demo-capture` feature.

use crate::ui::topic_jump_tests::{FORUM, Forum, PHOTOS, TALK, message};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};
use std::time::Duration;

/// The search's quiet window passes and everything asked is answered.
fn settle(forum: &mut Forum) {
    forum.vcx.executor().advance_clock(Duration::from_secs(2));
    forum.serve();
}

fn topic_open(forum: &mut Forum) -> Option<i32> {
    forum.app.read_with(&forum.vcx, |app, _| {
        app.session().and_then(|s| s.open_forum_topic())
    })
}

/// The `topic_id` of every message search sent so far.
fn searched(forum: &mut Forum) -> Vec<Value> {
    forum
        .sent()
        .into_iter()
        .filter(|ask| ask["@type"] == "searchChatMessages" && ask["query"] == "mes")
        .map(|ask| ask["topic_id"].clone())
        .collect()
}

fn type_keys(forum: &mut Forum, keys: &str) {
    forum.vcx.simulate_keystrokes(keys);
    forum.serve();
}

fn assert_stays(forum: &mut Forum, step: &str) {
    assert_eq!(topic_open(forum), Some(PHOTOS), "{step}: the open topic");
}

fn in_photos() -> Value {
    json!({"@type": "messageTopicForum", "forum_topic_id": PHOTOS})
}

fn in_topic(forum: &mut Forum) -> Hits {
    forum.app.read_with(&forum.vcx, |app, _| {
        let session = app.session().expect("session");
        let search = &session.search.chat_search;
        Hits {
            total: search.total_count(),
            ids: search.hits().iter().map(|hit| hit.message_id.0).collect(),
        }
    })
}

struct Hits {
    total: i32,
    ids: Vec<i64>,
}

fn search_from_the_header(cx: &mut TestAppContext, way: &str) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    match way {
        "button" => {
            forum.vcx.update(|window, cx| window.click("chat-find", cx));
            forum.serve();
        }
        "shortcut" => {
            // The shortcut acts on the chat that holds the keyboard.
            forum.update(|app, window, cx| app.focus_opened_chat(window, cx));
            type_keys(&mut forum, "secondary-f");
        }
        _ => forum.update(|app, window, cx| app.open_chat_search_ui(window, cx)),
    }
    assert!(
        forum
            .app
            .read_with(&forum.vcx, |app, _| app.chat_search_is_open()),
        "{way}: the search opened"
    );
    assert_stays(&mut forum, "opening the search");
    type_keys(&mut forum, "m e s");
    assert_stays(&mut forum, "typing");
    settle(&mut forum);
    assert_stays(&mut forum, "results arriving");
    assert_eq!(
        searched(&mut forum),
        [in_photos()],
        "the request names the topic"
    );
    let hits = in_topic(&mut forum);
    assert!(!hits.ids.is_empty());
    assert!(hits.ids.iter().all(|id| *id < 2_000), "only this topic's");
    assert_eq!(
        usize::try_from(hits.total).ok(),
        Some(hits.ids.len()),
        "the counter too"
    );
    forum.update(|app, _, cx| app.chat_search_older(cx));
    assert_stays(&mut forum, "going through results");
    forum.update(|app, _, cx| app.chat_search_newer(cx));
    assert_stays(&mut forum, "back down");
    let second = in_topic(&mut forum).ids[1];
    forum.update(|app, _, cx| app.jump_chat_search_message(quill::ids::MessageId(second), cx));
    assert_stays(&mut forum, "clicking a result");
    forum.update(|app, window, cx| app.close_chat_search_ui(window, cx));
    assert_stays(&mut forum, "closing the search");
}

#[gpui_kit::test]
fn a_topic_search_stays_in_the_topic(cx: &mut TestAppContext) {
    search_from_the_header(cx, "button");
}

#[gpui_kit::test]
fn a_topic_search_opened_by_shortcut_stays(cx: &mut TestAppContext) {
    search_from_the_header(cx, "shortcut");
}

#[gpui_kit::test]
fn typing_in_the_field_above_the_list_moves_no_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.update(|app, window, cx| app.open_search_ui(window, cx));
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    assert_stays(&mut forum, "the global search");
}

#[gpui_kit::test]
fn picking_another_topic_closes_the_search_of_the_one_left(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.update(|app, window, cx| app.open_chat_search_ui(window, cx));
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    forum.open_topic(TALK);
    forum.app.read_with(&forum.vcx, |app, _| {
        assert!(!app.chat_search_is_open());
    });
    assert_eq!(topic_open(&mut forum), Some(TALK));
}

#[gpui_kit::test]
fn the_general_topic_is_searched_alone(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(1);
    forum.update(|app, window, cx| app.open_chat_search_ui(window, cx));
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    assert_eq!(
        searched(&mut forum),
        [json!({"@type": "messageTopicForum", "forum_topic_id": 1})]
    );
    assert_eq!(topic_open(&mut forum), Some(1));
}

#[gpui_kit::test]
fn a_forum_read_as_one_list_searches_every_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::viewed(cx, false);
    forum.open_forum();
    forum.update(|app, window, cx| app.open_chat_search_ui(window, cx));
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    assert_eq!(searched(&mut forum), [Value::Null]);
    assert_eq!(topic_open(&mut forum), None);
}

#[gpui_kit::test]
fn results_from_the_topic_list_open_a_topic_only_on_click(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.update(|app, window, cx| app.open_chat_search_ui(window, cx));
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    assert_eq!(topic_open(&mut forum), None, "no topic opens by itself");
    let first = in_topic(&mut forum).ids[0];
    forum.update(|app, _, cx| app.jump_chat_search_message(quill::ids::MessageId(first), cx));
    assert_eq!(
        topic_open(&mut forum),
        Some(TALK),
        "the clicked hit's topic"
    );
}

/// A chat window with "Talk" open searches "Talk", whatever the main
/// window shows.
#[gpui_kit::test]
fn a_separate_window_searches_its_own_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    let main = forum.vcx.update(|window, _| window.window_handle());
    forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
    let own = forum
        .vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    let app = forum.app.clone();
    let mut vcx = gpui_kit::VisualTestContext::from_window(own, &forum.vcx);
    vcx.run_until_parked();
    let in_window = |vcx: &mut gpui_kit::VisualTestContext,
                     run: &dyn Fn(
        &mut crate::ui::app::QuillApp,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<crate::ui::app::QuillApp>,
    )| {
        vcx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| {
                app.in_window_of(window, cx, |app, window, cx| run(app, window, cx));
                cx.notify();
            });
        });
        vcx.run_until_parked();
    };
    in_window(&mut vcx, &|app, _, cx| app.select_topic_ui(TALK, cx));
    forum.serve();
    in_window(&mut vcx, &|app, window, cx| {
        app.open_chat_search_ui(window, cx)
    });
    vcx.simulate_keystrokes("m e s");
    vcx.run_until_parked();
    settle(&mut forum);
    vcx.run_until_parked();
    assert_eq!(
        searched(&mut forum),
        [json!({"@type": "messageTopicForum", "forum_topic_id": TALK})]
    );
    let shown = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, _, _| {
                app.session().and_then(|s| s.open_forum_topic())
            })
        })
    });
    assert_eq!(shown, Some(Some(TALK)), "the window stays in its topic");
}

/// The `topic_id` of the last message search for `query`.
fn last_searched(forum: &mut Forum, query: &str) -> Option<Value> {
    forum
        .sent()
        .into_iter()
        .rev()
        .find(|ask| ask["@type"] == "searchChatMessages" && ask["query"] == query)
        .map(|ask| ask["topic_id"].clone())
}

fn typed(forum: &mut Forum) -> String {
    forum.app.read_with(&forum.vcx, |app, cx| {
        app.search_ui.chat_input.read(cx).value().to_string()
    })
}

/// A forum on its topic list with the in-chat search open.
fn searching_from_the_list(cx: &mut TestAppContext) -> Forum {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.update(|app, window, cx| app.open_chat_search_ui(window, cx));
    forum
}

fn assert_searches_photos(forum: &mut Forum, step: &str) {
    assert_eq!(topic_open(forum), Some(PHOTOS), "{step}: the open topic");
    assert_eq!(last_searched(forum, "mes"), Some(in_photos()), "{step}");
    assert!(
        in_topic(forum).ids.iter().all(|id| *id < 2_000),
        "{step}: only this topic's"
    );
}

#[gpui_kit::test]
fn a_topic_picked_after_the_search_opened_is_the_one_searched(cx: &mut TestAppContext) {
    let mut forum = searching_from_the_list(cx);
    forum.open_topic(PHOTOS);
    forum.update(|app, window, cx| {
        app.search_ui
            .chat_input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    assert_searches_photos(&mut forum, "typed after the pick");
}

#[gpui_kit::test]
fn picking_a_topic_narrows_a_search_of_the_whole_forum(cx: &mut TestAppContext) {
    let mut forum = searching_from_the_list(cx);
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    forum.open_topic(PHOTOS);
    settle(&mut forum);
    assert!(
        forum
            .app
            .read_with(&forum.vcx, |app, _| app.chat_search_is_open()),
        "the bar stays"
    );
    assert_eq!(typed(&mut forum), "mes", "with what was typed");
    assert_searches_photos(&mut forum, "typed before the pick");
}

#[gpui_kit::test]
fn a_topic_picked_while_the_typing_waits_is_the_one_searched(cx: &mut TestAppContext) {
    let mut forum = searching_from_the_list(cx);
    type_keys(&mut forum, "m e s");
    forum.open_topic(PHOTOS);
    settle(&mut forum);
    assert_searches_photos(&mut forum, "picked before the query went out");
}

/// After a click opens a hit's topic, the search is still of the whole forum
/// and more typing moves nothing.
#[gpui_kit::test]
fn typing_after_a_clicked_hit_keeps_the_view(cx: &mut TestAppContext) {
    let mut forum = searching_from_the_list(cx);
    // The newest hit is in "Talk", the older one in "Photos".
    forum.answer_with(|ask| {
        (ask["@type"] == "searchChatMessages" && ask["query"] != "").then(|| {
            json!({"@type": "foundChatMessages", "total_count": 2,
                "messages": [message(2_000), message(1_050)],
                "next_from_message_id": 0})
        })
    });
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    forum.update(|app, _, cx| app.jump_chat_search_message(quill::ids::MessageId(1_050), cx));
    assert_stays(&mut forum, "the clicked hit's topic");
    forum.update(|app, window, cx| {
        app.search_ui
            .chat_input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    type_keys(&mut forum, "s a");
    settle(&mut forum);
    assert_stays(&mut forum, "results of the longer query");
    assert_eq!(
        last_searched(&mut forum, "messa"),
        Some(Value::Null),
        "still the whole forum"
    );
    forum.update(|app, _, cx| app.chat_search_older(cx));
    assert_eq!(in_topic(&mut forum).ids, [2_000, 1_050]);
    assert!(
        forum
            .app
            .read_with(&forum.vcx, |app, _| app.chat_search_is_open())
    );
}

#[gpui_kit::test]
fn a_chat_window_narrows_to_the_topic_picked_in_it(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    let main = forum.vcx.update(|window, _| window.window_handle());
    forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
    let own = forum
        .vcx
        .windows()
        .into_iter()
        .find(|window| window.window_id() != main.window_id())
        .expect("the chat window");
    let app = forum.app.clone();
    let mut vcx = gpui_kit::VisualTestContext::from_window(own, &forum.vcx);
    vcx.run_until_parked();
    let in_window = |vcx: &mut gpui_kit::VisualTestContext,
                     run: &dyn Fn(
        &mut crate::ui::app::QuillApp,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<crate::ui::app::QuillApp>,
    )| {
        vcx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| {
                app.in_window_of(window, cx, |app, window, cx| run(app, window, cx));
                cx.notify();
            });
        });
        vcx.run_until_parked();
    };
    in_window(&mut vcx, &|app, window, cx| {
        app.open_chat_search_ui(window, cx)
    });
    vcx.simulate_keystrokes("m e s");
    vcx.run_until_parked();
    in_window(&mut vcx, &|app, _, cx| app.select_topic_ui(PHOTOS, cx));
    forum.serve();
    settle(&mut forum);
    vcx.run_until_parked();
    assert_eq!(last_searched(&mut forum, "mes"), Some(in_photos()));
    let shown = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_of(window, cx, |app, _, _| {
                app.session().and_then(|s| s.open_forum_topic())
            })
        })
    });
    assert_eq!(shown, Some(Some(PHOTOS)));
}

/// Ctrl/Cmd+F again after a clicked hit opened its topic: the field and the
/// search still say the same.
#[gpui_kit::test]
fn opening_the_search_again_keeps_text_and_search_together(cx: &mut TestAppContext) {
    let mut forum = searching_from_the_list(cx);
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    let first = in_topic(&mut forum).ids[0];
    forum.update(|app, _, cx| app.jump_chat_search_message(quill::ids::MessageId(first), cx));
    forum.update(|app, window, cx| app.open_chat_search_ui(window, cx));
    let query = forum.app.read_with(&forum.vcx, |app, _| {
        app.session()
            .map(|s| s.search.chat_search.query().to_string())
    });
    assert_eq!(query, Some(typed(&mut forum)));
    assert!(!in_topic(&mut forum).ids.is_empty(), "its results too");
}

/// A channel's direct messages with no conversation open show the "All"
/// history, not a list of conversations: results scroll there.
#[gpui_kit::test]
fn direct_messages_with_no_conversation_open_show_their_history(cx: &mut TestAppContext) {
    const DIRECT: i64 = -1_000_082;
    let row = |id: i64| {
        json!({"@type": "message", "id": id, "chat_id": DIRECT, "is_outgoing": false,
            "date": 1_790_000_000 + id,
            "sender_id": {"@type": "messageSenderUser", "user_id": 81},
            "topic_id": {"@type": "messageTopicDirectMessages",
                "direct_messages_chat_topic_id": 501},
            "content": {"@type": "messageText",
                "text": {"@type": "formattedText", "text": format!("message {id}"),
                    "entities": []}}})
    };
    let mut forum = Forum::new(cx);
    forum.answer_with(move |ask| {
        let kind = ask["@type"].as_str()?;
        (ask["chat_id"] == DIRECT && ["getChatHistory", "searchChatMessages"].contains(&kind)).then(
            || {
                let from = ask["from_message_id"].as_i64().unwrap_or(0);
                let rows: Vec<Value> = (100..110)
                    .rev()
                    .filter(|id| from == 0 || *id < from)
                    .map(row)
                    .collect();
                if kind == "getChatHistory" {
                    json!({"@type": "messages", "total_count": rows.len(), "messages": rows})
                } else {
                    json!({"@type": "foundChatMessages", "total_count": rows.len(),
                        "messages": rows, "next_from_message_id": 0})
                }
            },
        )
    });
    forum.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 82, "is_channel": false, "is_direct_messages_group": true,
        "is_administered_direct_messages_group": true,
        "status": {"@type": "chatMemberStatusAdministrator",
            "rights": {"@type": "chatAdministratorRights", "can_manage_direct_messages": true}}}}),
    );
    forum.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": DIRECT,
        "title": "Direct", "unread_count": 0,
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 82, "is_channel": false},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "50", "is_pinned": false}]}}),
    );
    forum.update(|app, window, cx| app.select_listed_chat(quill::ids::ChatId(DIRECT), window, cx));
    let drawn = |forum: &mut Forum| {
        forum.app.read_with(&forum.vcx, |app, _| {
            assert!(
                app.session()
                    .is_some_and(|s| s.is_direct_messages_admin(quill::ids::ChatId(DIRECT))
                        && s.open_direct_topic(quill::ids::ChatId(DIRECT)).is_none()),
                "no conversation open"
            );
            app.history
                .rows
                .iter()
                .any(|row| row.contains(quill::ids::MessageId(109)))
        })
    };
    assert!(drawn(&mut forum), "the history is on screen");
    forum.update(|app, window, cx| app.open_chat_search_ui(window, cx));
    type_keys(&mut forum, "m e s");
    settle(&mut forum);
    assert!(drawn(&mut forum), "and stays, scrolled to the newest hit");
}
