//! Trackpad swipes in a chat window of its own (`section_swipe_ui`).
#![cfg(feature = "demo-capture")]

use super::tests::new_demo_app;
use crate::ui::demos::composer::{FORUM_CHAT, RELEASES_TOPIC};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, VisualTestContext, point, px, size,
};

fn wheel(cx: &mut VisualTestContext, at: Point<Pixels>, phase: TouchPhase, dx: f32) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
        modifiers: Modifiers::default(),
        touch_phase: phase,
        source: gpui_kit::ScrollSource::Pointer,
    });
}

fn draw(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, window, cx| {
        for _ in 0..2 {
            window.render_frame(cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
}

/// A narrow forum window shows a topic in place of its topic list: fingers
/// moving right go back to the topics, as the strip's "Topics" button does.
#[gpui_kit::test]
fn a_right_swipe_in_a_narrow_forum_window_goes_back_to_the_topics(cx: &mut TestAppContext) {
    let h = new_demo_app(cx, "ready-composer-bars");
    let chat_window = h.open_in_new_window(FORUM_CHAT, cx);
    cx.simulate_window_resize(chat_window, size(px(700.), px(700.)));
    let app = h.app.clone();
    cx.update_window(chat_window, |_, window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            app.in_window_scope(Some(FORUM_CHAT), cx, |app, cx| {
                app.select_topic_ui(RELEASES_TOPIC, cx);
                // The topic's one message, as its history answer brings it.
                let session = app.demo_session.as_mut().expect("demo session");
                let message = session
                    .histories
                    .get(&FORUM_CHAT.0)
                    .and_then(|history| history.messages.values().next().cloned())
                    .expect("the forum's message");
                let mut history = quill::state::TopicHistory::default();
                history.messages.insert(message.id.0, message);
                session
                    .threads
                    .topic_histories
                    .insert((FORUM_CHAT.0, RELEASES_TOPIC), history);
            })
        })
    })
    .unwrap();
    cx.run_until_parked();
    draw(chat_window, cx);
    let topic = |cx: &mut TestAppContext| {
        h.app
            .update(cx, |app, cx| {
                app.in_window_scope(Some(FORUM_CHAT), cx, |app, _| {
                    app.session().and_then(|s| s.open_forum_topic())
                })
            })
            .flatten()
    };
    assert!(topic(cx).is_some(), "the window shows a topic");
    let at = cx
        .update_window(chat_window, |_, window, _| {
            window
                .try_find("chat-window-history")
                .map(|h| h.bounds().center())
        })
        .unwrap()
        .expect("the topic's history, the topic list hidden");
    let mut vcx = VisualTestContext::from_window(chat_window, cx);
    wheel(&mut vcx, at, TouchPhase::Started, 0.);
    for _ in 0..14 {
        wheel(&mut vcx, at, TouchPhase::Moved, 10.);
    }
    wheel(&mut vcx, at, TouchPhase::Ended, 0.);
    draw(chat_window, cx);
    assert_eq!(topic(cx), None, "back to the topics");
    let forum = h.app.update(cx, |app, cx| {
        app.in_window_scope(Some(FORUM_CHAT), cx, |app, _| app.open_chat_id())
    });
    assert_eq!(forum, Some(Some(FORUM_CHAT)), "the forum stays open");
}
