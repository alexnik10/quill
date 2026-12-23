//! A topic's pinned bar, and group info asked for from a chat window.
use super::*;

impl Forum {
    /// The ids the pinned bar of the main window's view lists.
    fn pins(&mut self) -> Vec<i64> {
        self.serve();
        self.app.read_with(&self.vcx, |app, _| {
            let session = app.session().expect("session");
            session
                .pinned_list(FORUM)
                .iter()
                .map(|message| message.id.0)
                .collect()
        })
    }
}

#[gpui_kit::test]
fn a_topics_pinned_bar_shows_its_own_pins(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    assert_eq!(forum.pins(), [OLD_PHOTO]);
    forum.open_topic(TALK);
    assert_eq!(forum.pins(), [2_001], "not Photos' pin");
    forum.open_topic(PHOTOS);
    assert_eq!(forum.pins(), [OLD_PHOTO]);
}

#[gpui_kit::test]
fn unpin_all_in_a_topic_unpins_that_topic_only(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.open_topic(TALK);
    forum.update(|app, _, cx| app.unpin_all_messages(FORUM, cx));
    let asks = forum.sent();
    assert!(
        !asks
            .iter()
            .any(|ask| ask["@type"] == "unpinAllChatMessages"),
        "the whole chat's pins stay"
    );
    let ask = asks
        .iter()
        .find(|ask| ask["@type"] == "unpinAllForumTopicMessages")
        .expect("the topic's unpin");
    assert_eq!(ask["forum_topic_id"], TALK);
    forum.take(json!({"@type": "ok", "@extra": ask["@extra"]}));
    assert!(forum.pins().is_empty());
    forum.open_topic(PHOTOS);
    assert_eq!(forum.pins(), [OLD_PHOTO]);
}

/// Group info asked for in the forum's chat window on Talk, while the main
/// window, which draws it, is on another chat.
fn group_info_from_a_window_on_talk(cx: &mut TestAppContext) -> Forum {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
    let main = forum.vcx.update(|window, _| window.window_handle());
    let other = forum
        .vcx
        .windows()
        .into_iter()
        .find(|window| *window != main)
        .expect("the chat window");
    let app = forum.app.clone();
    forum
        .vcx
        .cx
        .update_window(other, |_, _, cx| {
            app.update(cx, |app, cx| {
                app.in_window_scope(Some(FORUM), cx, |app, cx| app.select_topic_ui(TALK, cx));
            });
        })
        .expect("the chat window's topic");
    forum.serve();
    // The main window moves on to another chat.
    forum.take(
        json!({"@type": "updateUser", "user": {"@type": "user", "id": 55,
        "first_name": "Other", "type": {"@type": "userTypeRegular"},
        "status": {"@type": "userStatusEmpty"}}}),
    );
    forum.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": 55,
        "title": "Other", "unread_count": 0,
        "type": {"@type": "chatTypePrivate", "user_id": 55}, "positions": []}}),
    );
    forum.update(|app, window, cx| app.select_listed_chat(ChatId(55), window, cx));

    let mut window = VisualTestContext::from_window(other, &forum.vcx.cx);
    window.run_until_parked();
    // "⋮" > "View group info", in the chat window.
    use gpui_kit::test::TestWindowExt as _;
    let menu = window.update(|window, _| window.find("chat-more-menu").bounds().center());
    window.simulate_click(menu, gpui_kit::Modifiers::default());
    window.run_until_parked();
    let row = window.update(|window, _| {
        (0..40usize).find_map(|ix| {
            window
                .find_all(ix)
                .into_iter()
                .find(|row| row.label() == Some("View group info"))
                .map(|row| row.bounds().center())
        })
    });
    window.simulate_click(row.expect("the menu row"), gpui_kit::Modifiers::default());
    forum.serve();

    forum
}

#[gpui_kit::test]
fn group_info_from_a_chat_window_is_about_that_windows_topic(cx: &mut TestAppContext) {
    let mut forum = group_info_from_a_window_on_talk(cx);
    let counts = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "getChatMessageCounts" && ask["chat_id"] == FORUM.0)
        .expect("the forum's counts");
    assert_eq!(counts["topic_id"]["forum_topic_id"], TALK);
    let row = forum
        .vcx
        .debug_bounds("info-media-count-0")
        .expect("Talk's photos row");
    forum
        .vcx
        .simulate_click(row.center(), gpui_kit::Modifiers::default());
    forum.serve();
    let page = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "searchChatMessages" && !ask["filter"].is_null())
        .expect("the gallery's page");
    assert_eq!(page["chat_id"], FORUM.0);
    assert_eq!(page["topic_id"]["forum_topic_id"], TALK);
    forum.update(|app, window, cx| {
        app.shared_media_menu_action(
            quill::state::MediaMenuItem::GoToMessage,
            MessageId(2_001),
            FileId(2_001),
            window,
            cx,
        )
    });
    forum.serve();
    // The window that shows the chat takes the jump.
    let (topic, row, highlighted) = forum.app.update(&mut forum.vcx, |app, cx| {
        app.in_window_scope(Some(FORUM), cx, |app, _| {
            (
                app.session().and_then(|s| s.open_forum_topic()),
                app.history
                    .rows
                    .iter()
                    .any(|row| row.contains(MessageId(2_001))),
                app.history.highlight_fade.get().is_some(),
            )
        })
        .expect("the chat window's state")
    });
    assert_eq!(topic, Some(TALK));
    assert!(row && highlighted, "row {row}, highlighted {highlighted}");
}

/// A member's profile over that panel is closed, or left by one of its
/// buttons: the panel is still about the window's chat and topic.
#[gpui_kit::test]
fn closing_a_members_profile_keeps_the_panels_chat_and_topic(cx: &mut TestAppContext) {
    let mut forum = group_info_from_a_window_on_talk(cx);
    let subject = |forum: &mut Forum| {
        forum.app.read_with(&forum.vcx, |app, _| {
            let session = app.session().expect("session");
            (session.panel_chat(), session.panel_topic(FORUM))
        })
    };
    let before = subject(&mut forum);
    assert_eq!(before.0, Some(FORUM));
    for close in [true, false] {
        forum.update(|app, window, cx| {
            app.open_avatar_profile(
                quill::telegram::envelope::MessageSender::User { user_id: 55 },
                window,
                cx,
            )
        });
        if close {
            forum.update(|app, _, cx| app.close_profile_modal(cx));
            forum
                .vcx
                .executor()
                .advance_clock(std::time::Duration::from_secs(1));
        } else {
            forum.update(|app, _, cx| {
                app.dismiss_profile_modal();
                cx.notify();
            });
        }
        forum.serve();
        assert_eq!(subject(&mut forum), before, "closed {close}");
        assert!(
            forum.vcx.debug_bounds("info-media-count-0").is_some(),
            "Talk's photos row, closed {close}"
        );
    }
}
