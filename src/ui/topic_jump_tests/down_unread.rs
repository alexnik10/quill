//! The round down button with unread messages below (issue 1689, @BateauSD
//! on v2026.1223.7533): the reader's own tall messages between the read
//! position and the first unread one. Telegram Desktop's button goes to the
//! first unread message (`CornerButtons::downClick` →
//! `ShowAtUnreadMsgId`), whose bar sits above the first incoming message
//! (`History::calculateFirstUnreadMessage`, `ChatWidget::listMessagesBar`
//! both skip `out()` ones), and a second press goes to the end
//! (`insideJumpToEndInsteadOfToUnread`, `jumpToBottomInsteadOfUnread`).
use super::down_unread_server::*;
use super::*;
use gpui_kit::ElementId;
use gpui_kit::test::TestWindowExt as _;

fn label(unread: usize) -> String {
    quill::lang::tr_with(
        quill::lang::keys::Q_CHAT_JUMP_TO_BOTTOM,
        &[("unread_count", &unread.to_string())],
    )
}

fn moved_down(before: &Shown, after: &Shown) -> bool {
    (after.top.0, after.top.1) > (before.top.0, before.top.1)
}

/// Scrolled up above the unread messages: a press shows the first of them
/// under the bar, the next the end.
fn first_unread_then_end(run: &mut Run, first: i64) {
    let short = run.with(|server| {
        server
            .msgs
            .iter()
            .any(|m| m.id == first && matches!(m.body, Body::Short | Body::Service))
    });
    let newest = run.with(|server| server.newest());
    let unread = run.with(|server| server.unread()) as usize;
    let before = run.shown();
    assert!(
        !before.on_screen.contains(&first),
        "below the view: {before:?}"
    );

    assert_eq!(run.press(), label(unread), "the count");
    let shown = run.shown();
    assert!(shown.on_screen.contains(&first), "first press: {shown:?}");
    assert!(moved_down(&before, &shown), "{before:?} then {shown:?}");
    if !shown.on_screen.contains(&newest) {
        assert_eq!(shown.bar, Some(first), "under the bar: {shown:?}");
    }
    // Telegram Desktop reads a message once its bottom edge is shown.
    if short {
        assert!(
            run.with(|server| server.read) >= first,
            "what was shown is read"
        );
    }
    if !shown.on_screen.contains(&newest) {
        run.press();
    }
    let end = run.shown();
    assert!(end.on_screen.contains(&newest), "second press: {end:?}");
    assert_eq!(run.with(|server| server.unread()), 0, "all read at the end");
}

/// A view with `own` messages after the read position and `unread` below,
/// the reader a little above the end: the unread ones arrive below the
/// view.
fn arriving(cx: &mut TestAppContext, case: Case) {
    let first = FIRST + case.read + case.own.len() as i64 + 1;
    let mut run = Run::open(cx, case);
    // Off the tail, so the new messages do not scroll into view.
    run.wheel(120.);
    run.receive();
    first_unread_then_end(&mut run, first);
}

/// The issue's video: the reader's own two tall messages under the read
/// position, the view at the end of the second, new messages below.
fn video(view: View) -> Case {
    Case::new(view)
        .own(&[Body::Photo, Body::Photo])
        .unread(&[Body::Tall; 3])
}

fn in_own_window(mut case: Case) -> Case {
    case.own_window = true;
    case
}

macro_rules! cases {
    ($($name:ident => $case:expr;)*) => {$(
        #[gpui_kit::test]
        fn $name(cx: &mut TestAppContext) {
            arriving(cx, $case);
        }
    )*};
}

cases! {
    video_in_a_forum_topic => video(View::Topic);
    video_in_a_forum_topic_window => in_own_window(video(View::Topic));
    video_in_a_private_chat => video(View::Private);
    video_in_a_group => video(View::Group);
    video_in_a_group_window => in_own_window(video(View::Group));
    video_in_a_comment_thread => video(View::Thread);
    video_in_direct_messages => video(View::Direct);
    one_own_message_in_a_topic => Case::new(View::Topic).own(&[Body::Short]);
    many_own_messages_in_a_topic => Case::new(View::Topic).own(&[Body::Short; 70]);
    many_own_messages_in_a_private_chat => Case::new(View::Private).own(&[Body::Short; 70]);
    many_own_messages_in_a_thread => Case::new(View::Thread).own(&[Body::Short; 70]);
    many_own_messages_in_direct_messages => Case::new(View::Direct).own(&[Body::Short; 70]);
    no_own_messages_in_a_topic => Case::new(View::Topic).unread(&[Body::Tall; 3]);
    no_own_messages_in_a_channel => Case::new(View::Channel).unread(&[Body::Tall; 3]);
    no_own_messages_in_a_thread => Case::new(View::Thread).unread(&[Body::Tall; 3]);
    tall_first_unread => Case::new(View::Group).unread(&[Body::Tall, Body::Short]);
    service_first_unread => video(View::Group).unread(&[Body::Service, Body::Tall, Body::Tall]);
    album_first_unread => video(View::Group).unread(&[Body::Album, Body::Album, Body::Tall, Body::Tall]);
    long_unread_run_in_a_topic => Case::new(View::Topic).unread(&[Body::Short; 80]);
}

/// The reader above the end of a view opened on unread messages that lie
/// past its window, the next page still on the way: the press waits for it,
/// a second press changes nothing, then the first unread one is shown.
fn past_the_window(cx: &mut TestAppContext, view: View, own_window: bool) {
    let mut case = Case::new(view).own(&[Body::Short; 70]);
    case.own_window = own_window;
    let first = FIRST + 60 + 70 + 1;
    let mut run = Run::open_unread(cx, case, Hold::Newer);
    run.wheel(600.);
    let before = run.shown();
    assert!(!before.on_screen.contains(&first), "{before:?}");

    assert_eq!(run.press(), label(3), "the count");
    let waiting = run.shown();
    assert_eq!(waiting.top, before.top, "nothing to show yet");
    let asked = run.page_requests();
    run.press();
    assert_eq!(run.shown().top, before.top, "still waiting");
    // The click on the button itself does not end the press.
    let waiting = run.in_view(|app, _, _| {
        !matches!(
            app.chat_ui.unread_seek,
            crate::ui::conversation::unread_jump::UnreadSeek::Idle
        )
    });
    assert!(waiting);
    assert_eq!(run.page_requests(), asked, "not asked twice");

    run.release();
    let shown = run.shown();
    assert!(shown.on_screen.contains(&first), "{shown:?}");
    assert!(moved_down(&before, &shown), "{before:?} then {shown:?}");
    let newest = run.with(|server| server.newest());
    if !shown.on_screen.contains(&newest) {
        run.press();
    }
    let end = run.shown();
    assert!(end.on_screen.contains(&newest), "{end:?}");
}

#[gpui_kit::test]
fn past_the_window_of_a_private_chat(cx: &mut TestAppContext) {
    past_the_window(cx, View::Private, false);
}

#[gpui_kit::test]
fn past_the_window_of_a_group_window(cx: &mut TestAppContext) {
    past_the_window(cx, View::Group, true);
}

#[gpui_kit::test]
fn past_the_window_of_a_thread(cx: &mut TestAppContext) {
    past_the_window(cx, View::Thread, false);
}

#[gpui_kit::test]
fn past_the_window_of_direct_messages(cx: &mut TestAppContext) {
    past_the_window(cx, View::Direct, false);
}

/// The page around the read position is still loading: a second press asks
/// nothing more, and the first unread one is shown when it lands.
fn press_while_loading(cx: &mut TestAppContext, view: View) {
    let case = Case::new(view).own(&[Body::Short; 200]);
    let first = FIRST + 60 + 200 + 1;
    let mut run = Run::open(cx, case);
    run.wheel(120.);
    run.receive();
    run.with(|server| server.hold = Hold::Pages);
    run.press();
    let asked = run.page_requests();
    assert!(!run.with(|server| server.held.is_empty()), "a page is out");
    // The window is being replaced: the button may be gone with it.
    let button = (ElementId::from(run.list), "jump-to-latest");
    run.vcx.update(|window, cx| window.render_frame(cx));
    if run
        .vcx
        .update(|window, _| window.try_find(button).is_some())
    {
        run.press();
        assert_eq!(run.page_requests(), asked, "not asked twice");
    }
    run.release();
    let shown = run.shown();
    assert!(shown.on_screen.contains(&first), "{shown:?}");
}

#[gpui_kit::test]
fn press_while_a_topic_loads(cx: &mut TestAppContext) {
    press_while_loading(cx, View::Topic);
}

#[gpui_kit::test]
fn press_while_a_chat_loads(cx: &mut TestAppContext) {
    press_while_loading(cx, View::Private);
}

#[gpui_kit::test]
fn a_refused_newer_page_ends_the_press(cx: &mut TestAppContext) {
    let case = Case::new(View::Private).own(&[Body::Short; 70]);
    let mut run = Run::open_unread(cx, case, Hold::Newer);
    run.wheel(600.);
    let before = run.shown();
    run.press();
    let asked = run.page_requests();
    // `refuse` returns only once the app asks nothing more.
    run.refuse();
    assert_eq!(run.shown().top, before.top);
    assert!(run.page_requests() <= asked + 1, "no retry loop");
}

#[gpui_kit::test]
fn scrolling_while_a_page_loads_ends_the_press(cx: &mut TestAppContext) {
    let case = Case::new(View::Private).own(&[Body::Short; 70]);
    let mut run = Run::open_unread(cx, case, Hold::Newer);
    run.wheel(600.);
    run.press();
    run.wheel(300.);
    let reader = run.shown();
    run.release();
    assert_eq!(run.shown().top, reader.top, "the reader keeps the view");
}

/// The unread messages are above the reader, who is among their own ones
/// at the end: the press does not move up to them.
fn unread_above(cx: &mut TestAppContext, view: View, own: usize) {
    let mut case = Case::new(view).own(&vec![Body::Short; own]);
    case.unread_first = true;
    let mut run = Run::open(cx, case);
    // A chat opens at its bar: go to the end by hand, then a little up.
    for _ in 0..40 {
        run.wheel(-600.);
    }
    run.wheel(120.);
    assert!(run.with(|server| server.unread()) > 0, "the case");
    let before = run.shown();
    run.press();
    let after = run.shown();
    let newest = run.with(|server| server.newest());
    assert!(after.on_screen.contains(&newest), "{after:?}");
    assert!(moved_down(&before, &after), "{before:?} then {after:?}");
}

#[gpui_kit::test]
fn unread_above_the_view_in_a_topic_window_past_them(cx: &mut TestAppContext) {
    unread_above(cx, View::Topic, 70);
}

#[gpui_kit::test]
fn unread_above_the_view_in_a_topic(cx: &mut TestAppContext) {
    unread_above(cx, View::Topic, 30);
}

#[gpui_kit::test]
fn a_private_chat_never_read(cx: &mut TestAppContext) {
    let mut case = Case::new(View::Private).own(&[Body::Short; 60]);
    case.read = 0;
    arriving(cx, case);
}

/// A topic with no read position shows a dot, not a number: the button goes
/// to the end, as before.
#[gpui_kit::test]
fn a_topic_never_read(cx: &mut TestAppContext) {
    let mut case = Case::new(View::Topic).own(&[Body::Short; 30]);
    case.read = 0;
    let mut run = Run::open(cx, case);
    run.wheel(600.);
    run.receive();
    assert_eq!(
        run.press(),
        quill::lang::tr(quill::lang::keys::Q_CHAT_JUMP_TO_BOTTOM_2)
    );
    let newest = run.with(|server| server.newest());
    assert!(run.shown().on_screen.contains(&newest));
}

#[gpui_kit::test]
fn saved_messages_have_nothing_unread(cx: &mut TestAppContext) {
    let case = Case::new(View::Saved).own(&[Body::Short; 30]).unread(&[]);
    let mut run = Run::open(cx, case);
    for _ in 0..3 {
        run.wheel(1_500.);
    }
    assert_eq!(
        run.press(),
        quill::lang::tr(quill::lang::keys::Q_CHAT_JUMP_TO_BOTTOM_2)
    );
    let newest = run.with(|server| server.newest());
    assert!(run.shown().on_screen.contains(&newest));
}

#[gpui_kit::test]
fn a_deleted_first_unread_gives_way_to_the_next(cx: &mut TestAppContext) {
    for view in [View::Private, View::Topic] {
        let case = video(view);
        let first = FIRST + 63;
        let mut run = Run::open(cx, case);
        run.wheel(120.);
        run.receive();
        run.delete(first);
        first_unread_then_end(&mut run, first + 1);
    }
}

/// A message arriving between the two presses: the second still goes to the
/// end, the new one included.
fn arriving_between(cx: &mut TestAppContext, view: View, unread: &[Body]) {
    let case = Case::new(view).own(&[Body::Tall]).unread(unread);
    let mut run = Run::open(cx, case);
    run.wheel(120.);
    run.receive();
    let before = run.shown();
    run.press();
    let first = run.shown();
    assert!(moved_down(&before, &first), "{before:?} then {first:?}");
    let next = run.with(|server| server.newest()) + 1;
    run.new = vec![Msg {
        id: next,
        own: false,
        body: Body::Short,
    }];
    run.receive();
    run.press();
    let end = run.shown();
    assert!(end.on_screen.contains(&next), "{end:?}");
}

#[gpui_kit::test]
fn a_message_between_presses_in_a_topic(cx: &mut TestAppContext) {
    arriving_between(cx, View::Topic, &[Body::Short; 80]);
}

#[gpui_kit::test]
fn a_message_between_presses_in_a_chat(cx: &mut TestAppContext) {
    arriving_between(cx, View::Group, &[Body::Short; 80]);
}

#[gpui_kit::test]
fn a_message_between_presses_in_a_thread(cx: &mut TestAppContext) {
    arriving_between(cx, View::Thread, &[Body::Tall; 3]);
}

/// Two reads while the topic's count is being asked: the number on the
/// button ends where TDLib's does.
#[gpui_kit::test]
fn the_topic_count_follows_reads_made_while_it_is_asked(cx: &mut TestAppContext) {
    let case = Case::new(View::Topic).unread(&[Body::Short; 80]);
    let mut run = Run::open(cx, case);
    run.wheel(120.);
    run.receive();
    run.press();
    let read = run.with(|server| server.read);
    run.with(|server| server.hold = Hold::Topic);
    run.wheel(-200.);
    run.wheel(-200.);
    assert!(run.with(|server| server.read) > read, "more was read");
    run.release();
    let left = run.with(|server| server.unread()) as usize;
    assert!(left > 0, "the case");
    assert_eq!(run.click(), label(left));
}

/// The video in an ordinary chat: earlier the reader went to their own
/// 21:23 photo (a reply tap, the pinned bar, a search hit), then read on to
/// the end of the 21:24 one. The jump's target must not take the view back.
fn video_after_a_jump(cx: &mut TestAppContext, view: View, own_window: bool) {
    let mut case = video(view);
    case.own_window = own_window;
    let own_first = FIRST + 61;
    let mut run = Run::open(cx, case);
    let chat = run.with(|server| server.chat_id());
    run.in_view(|app, window, cx| app.go_to_message_in(chat, MessageId(own_first), window, cx));
    run.pump();
    for _ in 0..40 {
        run.wheel(-200.);
    }
    run.wheel(120.);
    run.receive();
    let before = run.shown();
    assert_eq!(before.on_screen, vec![own_first + 1], "{before:?}");
    first_unread_then_end(&mut run, own_first + 2);
}

#[gpui_kit::test]
fn video_after_a_jump_in_a_private_chat(cx: &mut TestAppContext) {
    video_after_a_jump(cx, View::Private, false);
}

#[gpui_kit::test]
fn video_after_a_jump_in_a_group(cx: &mut TestAppContext) {
    video_after_a_jump(cx, View::Group, false);
}

#[gpui_kit::test]
fn video_after_a_jump_in_a_chat_window(cx: &mut TestAppContext) {
    video_after_a_jump(cx, View::Private, true);
}
