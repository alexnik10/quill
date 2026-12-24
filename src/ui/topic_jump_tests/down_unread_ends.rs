//! What a press of the down button ends, and what ends a press.
use super::down_unread_server::*;
use super::*;
use crate::ui::conversation::unread_jump::UnreadSeek;
use crate::ui::history_state::{ScrollAim, ScrollGoal};
use crate::ui::shortcut_pack::HistoryKey;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, Modifiers, point};

/// A reply tapped, or another control of the open view, pointing at
/// `target`.
fn tap(run: &mut Run, target: i64) {
    run.in_view(|app, _, cx| {
        let live = app.live.as_mut().expect("live");
        live.driver
            .jump_to_chat_search_message(MessageId(target))
            .expect("asked");
        cx.notify();
    });
    run.pump();
}

/// Nothing unread, a window around a message near the end that stops short
/// of the latest one: the press goes to the end, not back to that message.
fn end_after_a_jump(cx: &mut TestAppContext, view: View) {
    let mut case = Case::new(view).unread(&[]);
    case.read = 300;
    let mut run = Run::open(cx, case);
    let newest = run.with(|server| server.newest());
    // The pages that would carry the window on to the end are still out.
    run.with(|server| server.hold = Hold::Newer);
    for target in [FIRST + 20, newest - 30] {
        tap(&mut run, target);
    }
    let before = run.shown();
    assert!(!before.on_screen.contains(&newest), "{before:?}");
    run.press();
    let end = run.shown();
    assert!(end.on_screen.contains(&newest), "{end:?}");
}

#[gpui_kit::test]
fn down_after_a_jump_goes_to_the_end_of_a_chat(cx: &mut TestAppContext) {
    end_after_a_jump(cx, View::Private);
}

#[gpui_kit::test]
fn down_after_a_jump_goes_to_the_end_of_a_topic(cx: &mut TestAppContext) {
    end_after_a_jump(cx, View::Topic);
}

#[gpui_kit::test]
fn down_after_a_jump_goes_to_the_end_of_a_thread(cx: &mut TestAppContext) {
    end_after_a_jump(cx, View::Thread);
}

#[gpui_kit::test]
fn down_after_a_jump_goes_to_the_end_of_direct_messages(cx: &mut TestAppContext) {
    end_after_a_jump(cx, View::Direct);
}

/// The window already ends at the latest message, so the press only
/// scrolls: the jump's target goes all the same.
#[gpui_kit::test]
fn down_that_only_scrolls_ends_the_jump(cx: &mut TestAppContext) {
    let case = Case::new(View::Private).unread(&[]);
    let mut run = Run::open(cx, case);
    tap(&mut run, FIRST + 20);
    run.press();
    let jump = run.in_view(|app, _, _| {
        app.session()
            .map(|session| session.search.chat_search.jump.message_id())
    });
    assert_eq!(jump, Some(None));
}

/// "@" or a date picked, then down before the lookup answers: the late
/// answer moves nothing.
fn late_lookup(cx: &mut TestAppContext, view: View, date: bool) {
    let case = Case::new(view).unread(&[]);
    let mut run = Run::open(cx, case);
    run.with(|server| server.hold = Hold::Lookup);
    for _ in 0..3 {
        run.wheel(1_500.);
    }
    run.in_view(|app, _, cx| {
        if date {
            let live = app.live.as_mut().expect("live");
            live.driver.open_history_calendar().expect("open");
            live.driver.jump_to_date(1_790_000_005).expect("asked");
            cx.notify();
        } else {
            app.jump_to_unread_marker(quill::state::UnreadJumpKind::Mention, cx);
        }
    });
    run.pump();
    assert!(
        !run.with(|server| server.held.is_empty()),
        "the lookup is out"
    );
    run.press();
    let end = run.shown();
    let newest = run.with(|server| server.newest());
    assert!(end.on_screen.contains(&newest), "{end:?}");
    run.release();
    let after = run.shown();
    assert_eq!(after.top, end.top, "the late answer");
}

#[gpui_kit::test]
fn down_ends_a_mention_lookup_in_a_chat(cx: &mut TestAppContext) {
    late_lookup(cx, View::Group, false);
}

#[gpui_kit::test]
fn down_ends_a_mention_lookup_in_a_topic(cx: &mut TestAppContext) {
    late_lookup(cx, View::Topic, false);
}

#[gpui_kit::test]
fn down_ends_a_date_lookup(cx: &mut TestAppContext) {
    late_lookup(cx, View::Group, true);
}

/// A message of the reader's own still sending, or failed.
fn local_send(run: &mut Run, id: i64, state: Value) {
    let mut message = run.with(|server| {
        server.json(Msg {
            id,
            own: true,
            body: Body::Short,
        })
    });
    message["sending_state"] = state;
    run.forum
        .take(json!({"@type": "updateNewMessage", "message": message}));
    run.pump();
}

/// Own sends that never reached the server do not stand for the page around
/// the read position.
fn with_local_sends(cx: &mut TestAppContext, view: View) {
    // More unread than one page: the latest page alone does not hold the
    // first of them.
    let case = Case::new(view)
        .own(&[Body::Short; 200])
        .unread(&[Body::Short; 80]);
    let first = FIRST + 60 + 200 + 1;
    let mut run = Run::open(cx, case);
    local_send(
        &mut run,
        first + 100,
        json!({"@type": "messageSendingStatePending", "sending_id": 0}),
    );
    local_send(
        &mut run,
        first + 101,
        json!({"@type": "messageSendingStateFailed",
            "error": {"@type": "error", "code": 400, "message": "no"},
            "can_retry": true, "need_another_sender": false,
            "need_another_reply_quote": false, "need_drop_reply": false,
            "required_paid_message_star_count": 0, "retry_after": 0.0}),
    );
    run.wheel(600.);
    run.receive();
    assert!(run.with(|server| server.unread()) > 0, "the case");
    run.press();
    let shown = run.shown();
    assert!(shown.on_screen.contains(&first), "{shown:?}");
}

#[gpui_kit::test]
fn unsent_messages_in_a_topic(cx: &mut TestAppContext) {
    with_local_sends(cx, View::Topic);
}

#[gpui_kit::test]
fn unsent_messages_in_a_chat(cx: &mut TestAppContext) {
    with_local_sends(cx, View::Private);
}

/// A press waiting for a newer page, in a view of `view`.
fn waiting(cx: &mut TestAppContext, view: View) -> Run {
    let case = Case::new(view).own(&[Body::Short; 70]);
    let mut run = Run::open_unread(cx, case, Hold::Newer);
    run.wheel(600.);
    run.press();
    assert!(waits(&mut run), "the press waits");
    run
}

fn waits(run: &mut Run) -> bool {
    run.in_view(|app, _, _| !matches!(app.chat_ui.unread_seek, UnreadSeek::Idle))
}

/// `take_over` ends the press, so its page moves nothing.
fn ends_the_press(run: &mut Run, take_over: impl FnOnce(&mut Run)) {
    take_over(run);
    assert!(!waits(run), "the press is over");
}

/// And the page that lands later leaves the reader where they are.
fn and_stays(run: &mut Run) {
    let reader = run.shown();
    run.release();
    assert_eq!(run.shown().top, reader.top, "the reader keeps the view");
}

#[gpui_kit::test]
fn page_up_ends_the_press(cx: &mut TestAppContext) {
    let mut run = waiting(cx, View::Private);
    ends_the_press(&mut run, |run| {
        run.in_view(|app, window, cx| {
            app.scroll_history_by_key(HistoryKey::PageUp, window, cx);
        });
        run.pump();
    });
    and_stays(&mut run);
}

#[gpui_kit::test]
fn a_click_in_the_history_ends_the_press(cx: &mut TestAppContext) {
    let mut run = waiting(cx, View::Private);
    ends_the_press(&mut run, |run| {
        let size = run.vcx.update(|window, _| window.viewport_size());
        run.vcx.simulate_click(
            point(size.width / 2., size.height / 2.),
            Modifiers::default(),
        );
        run.pump();
    });
    and_stays(&mut run);
}

#[gpui_kit::test]
fn moving_to_a_row_by_keyboard_ends_the_press(cx: &mut TestAppContext) {
    let mut run = waiting(cx, View::Private);
    ends_the_press(&mut run, |run| {
        run.in_view(|app, _, cx| app.scroll_row_to_view_top(1, cx));
        run.pump();
    });
    and_stays(&mut run);
}

#[gpui_kit::test]
fn a_thread_jump_to_root_ends_the_press(cx: &mut TestAppContext) {
    let mut run = waiting(cx, View::Thread);
    ends_the_press(&mut run, |run| {
        run.in_view(|app, _, cx| {
            app.history.aim = ScrollAim::Goal(ScrollGoal::ThreadRoot { thread_id: ROOT });
            cx.notify();
        });
        run.pump();
    });
}

/// An own message sent from the end of the view takes it there.
#[gpui_kit::test]
fn sending_ends_the_press(cx: &mut TestAppContext) {
    let case = Case::new(View::Group).unread(&[Body::Tall; 3]);
    let mut run = Run::open(cx, case);
    run.wheel(120.);
    run.receive();
    run.press();
    assert!(waits(&mut run), "the press is remembered");
    let next = run.with(|server| server.newest()) + 1;
    ends_the_press(&mut run, |run| {
        local_send(
            run,
            next,
            json!({"@type": "messageSendingStatePending", "sending_id": 0}),
        );
    });
}

/// TDLib does not promise that a page asked from message 1 starts the chat:
/// the older messages stay loadable.
#[gpui_kit::test]
fn a_never_read_chat_still_loads_older_messages(cx: &mut TestAppContext) {
    let mut case = Case::new(View::Private).own(&[Body::Short; 120]);
    case.read = 0;
    case.unread_first = true;
    let mut run = Run::open(cx, case);
    run.with(|server| server.short_start = true);
    for _ in 0..40 {
        run.wheel(-600.);
    }
    run.wheel(600.);
    run.press();
    for _ in 0..60 {
        run.wheel(2_000.);
    }
    let top = run.shown();
    assert!(top.on_screen.contains(&(FIRST + 1)), "{top:?}");
}

/// Every history request the app has sent since `from`, as (type, chat,
/// message asked from).
fn asked_since(run: &mut Run, from: usize) -> Vec<(String, i64, i64)> {
    run.forum
        .sent()
        .into_iter()
        .skip(from)
        .filter_map(|ask| {
            let kind = ask["@type"].as_str()?.to_owned();
            (kind.ends_with("History") || kind == "searchChatMessages").then(|| {
                (
                    kind,
                    ask["chat_id"].as_i64().unwrap_or(0),
                    ask["from_message_id"].as_i64().unwrap_or(-1),
                )
            })
        })
        .collect()
}

/// A view never read, one incoming message and then a page and more of the
/// reader's own: nothing walks back for it, and the press goes to the end.
fn never_read_with_own_messages_after(cx: &mut TestAppContext, view: View) {
    let mut case = Case::new(view)
        .own(&[Body::Short; 70])
        .unread(&[Body::Short]);
    case.read = 0;
    case.unread_first = true;
    let mut run = Run::open(cx, case);
    for _ in 0..40 {
        run.wheel(-600.);
    }
    // Far enough from the end for the button to show without a count.
    run.wheel(1_500.);
    run.wheel(1_500.);
    let before = run.forum.sent().len();
    let button = (ElementId::from(run.list), "jump-to-latest");
    run.vcx.update(|window, cx| window.render_frame(cx));
    assert!(
        run.vcx
            .update(|window, _| window.try_find(button).is_some())
    );
    run.press();
    let asked = asked_since(&mut run, before);
    assert!(
        asked
            .iter()
            .all(|(kind, _, from)| kind != "getChatHistory" && *from != 0),
        "{asked:?}"
    );
    let newest = run.with(|server| server.newest());
    let end = run.shown();
    assert!(end.on_screen.contains(&newest), "{end:?}");
}

#[gpui_kit::test]
fn a_topic_never_read_walks_no_history(cx: &mut TestAppContext) {
    never_read_with_own_messages_after(cx, View::Topic);
}

#[gpui_kit::test]
fn a_thread_never_read_walks_no_history(cx: &mut TestAppContext) {
    never_read_with_own_messages_after(cx, View::Thread);
}

#[gpui_kit::test]
fn direct_messages_never_read_walk_no_history(cx: &mut TestAppContext) {
    never_read_with_own_messages_after(cx, View::Direct);
}

/// The pages of the chat's own history asked since `from`, by the message
/// each was asked from.
fn chat_pages_since(run: &mut Run, from: usize) -> Vec<i64> {
    asked_since(run, from)
        .into_iter()
        .filter(|(kind, _, _)| kind == "getChatHistory")
        .map(|(_, _, from)| from)
        .collect()
}

/// A chat never read whose page from message 1 is not its start, and whose
/// one older page holds no incoming message: two requests, and the view is
/// left at the end. The rest still loads on the way up.
#[gpui_kit::test]
fn a_never_read_chat_asks_one_older_page(cx: &mut TestAppContext) {
    let mut case = Case::new(View::Private)
        .own(&[Body::Short; 200])
        .unread(&[Body::Short; 3]);
    case.read = 0;
    case.unread_first = true;
    let mut run = Run::open(cx, case);
    run.with(|server| server.short_start = true);
    for _ in 0..3 {
        run.wheel(-600.);
    }
    run.wheel(600.);
    let before = run.forum.sent().len();
    run.press();
    let asked = chat_pages_since(&mut run, before);
    assert_eq!(asked.len(), 2, "one around, one older: {asked:?}");
    assert_eq!(asked[0], 1, "{asked:?}");
    let newest = run.with(|server| server.newest());
    let end = run.shown();
    assert!(end.on_screen.contains(&newest), "{end:?}");
    assert_eq!(end.bar, None);
    for _ in 0..60 {
        run.wheel(2_000.);
    }
    let top = run.shown();
    assert!(top.on_screen.contains(&(FIRST + 1)), "{top:?}");
}

/// The same with incoming messages in what the two pages hold: the first of
/// them goes under the bar.
#[gpui_kit::test]
fn a_never_read_chat_shows_the_first_incoming_of_the_older_page(cx: &mut TestAppContext) {
    let mut case = Case::new(View::Private)
        .own(&[Body::Short; 200])
        .unread(&[Body::Tall; 3]);
    case.read = 0;
    let first = FIRST + 200 + 1;
    let mut run = Run::open(cx, case);
    run.with(|server| server.short_start = true);
    run.wheel(600.);
    run.receive();
    let before = run.forum.sent().len();
    run.press();
    let asked = chat_pages_since(&mut run, before);
    assert_eq!(asked.len(), 2, "one around, one older: {asked:?}");
    let shown = run.shown();
    assert!(shown.on_screen.contains(&first), "{shown:?}");
    assert_eq!(shown.bar, Some(first), "{shown:?}");
}

/// A newer page that failed on the way to the first unread message: the next
/// press is a new wish, and asks again.
fn down_after_a_failed_newer_page(cx: &mut TestAppContext, view: View) {
    let case = Case::new(view).own(&[Body::Short; 70]);
    let first = FIRST + 60 + 70 + 1;
    let mut run = Run::open_unread(cx, case, Hold::Newer);
    run.wheel(600.);
    run.press();
    run.refuse();
    let failed = run.shown();
    assert!(!failed.on_screen.contains(&first), "{failed:?}");
    run.press();
    let shown = run.shown();
    assert!(shown.on_screen.contains(&first), "{shown:?}");
}

#[gpui_kit::test]
fn down_asks_again_after_a_failed_page_in_a_chat(cx: &mut TestAppContext) {
    down_after_a_failed_newer_page(cx, View::Private);
}

/// The step a press takes in a topic whose newer page failed: it asks for
/// the page again instead of having nothing to wait for. (A topic's window
/// can't be held short of its unread messages by clicks alone.)
#[gpui_kit::test]
fn down_asks_again_after_a_failed_page_in_a_topic(cx: &mut TestAppContext) {
    let mut case = Case::new(View::Topic).unread(&[]);
    case.read = 300;
    let mut run = Run::open(cx, case);
    tap(&mut run, FIRST + 20);
    run.in_view(|app, _, _| {
        let live = app.live.as_mut().expect("live");
        let mut short = 0;
        for history in live.driver.session.threads.topic_histories.values_mut() {
            history.fail_newer();
            short += usize::from(history.has_newer());
        }
        assert!(short > 0, "the window stops short of the topic's end");
        let found = quill::state::FirstUnread::After { read: MessageId(0) };
        let sent = live.driver.step_to_first_unread(found).expect("a step");
        assert!(sent.is_some(), "the failed page is asked for again");
    });
}

#[gpui_kit::test]
fn down_asks_again_after_a_failed_page_in_a_thread(cx: &mut TestAppContext) {
    down_after_a_failed_newer_page(cx, View::Thread);
}

/// In a Saved Messages sublist the chat's own history, left short of its
/// end by a jump, is not what the down button goes to.
#[gpui_kit::test]
fn down_in_a_saved_sublist_leaves_the_chat_history_alone(cx: &mut TestAppContext) {
    let mut case = Case::new(View::Saved).unread(&[]);
    case.read = 300;
    let mut run = Run::open(cx, case);
    tap(&mut run, FIRST + 20);
    run.in_view(|app, _, cx| {
        let live = app.live.as_mut().expect("live");
        let chat = live.driver.session.open_chat_id().expect("open");
        assert!(live.driver.session.history_has_newer(chat), "left short");
        live.driver.session.open_saved_sublist(5);
        cx.notify();
    });
    let asked = run.page_requests();
    run.in_view(|app, _, cx| app.jump_to_latest_messages(cx));
    run.pump();
    assert_eq!(run.page_requests(), asked, "no page of the chat is asked");
}
