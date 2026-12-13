//! A round video message's speed dial in a chat window of its own, over a
//! window layer (a pending reply): Escape closes the dial and nothing
//! under it, the next Escape closes the layer, and a preset picked there
//! sets the speed.

use super::{Script, queue_backend};
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::round_speed::SPEED_PILL;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, Modifiers, MouseButton, Pixels, TestAppContext,
    VisualTestContext, px, size,
};
use quill::composer::ComposerReplyTo;
use quill::ids::{ChatId, MessageId};
use quill::telegram::envelope::MessageContent;
use std::cell::RefCell;
use std::rc::Rc;

const CHAT: ChatId = ChatId(11);
/// Another chat of the demo, with no clips: the main window shows it.
const OTHER: ChatId = ChatId(12);
const ROUND: (i64, i64) = (11, 611);
const REPLY_TO: MessageId = MessageId(204);
const PILL: (&str, usize) = (SPEED_PILL, 0);
/// The dial's 0.5× preset row.
const SLOW_ROW: (&str, usize) = (SPEED_PILL, 5);

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    // Tall enough that the chat window (3/4 of it) shows the round video.
    let handle = cx.open_window(size(px(1100.), px(1400.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-video-inline")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..4 {
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
    }
}

/// Redraw the chat window `times` times.
fn draw(chat: &mut VisualTestContext, times: usize) {
    for _ in 0..times {
        chat.update(|window, cx| window.render_frame(cx));
        chat.run_until_parked();
    }
}

fn pill(chat: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    chat.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(PILL).map(|pill| pill.bounds())
    })
}

fn dial_open(chat: &mut VisualTestContext) -> bool {
    chat.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(SLOW_ROW).is_some()
    })
}

fn right_click(chat: &mut VisualTestContext, at: Bounds<Pixels>) {
    chat.simulate_mouse_down(at.center(), MouseButton::Right, Modifiers::none());
    chat.simulate_mouse_up(at.center(), MouseButton::Right, Modifiers::none());
    draw(chat, 2);
}

/// The chat window's pending reply, the note heard, and the app's speed.
fn state(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (bool, bool, f64) {
    app.update_in(vcx, |app, _, cx| {
        let reply = app
            .in_window_scope(Some(CHAT), cx, |app, _| app.chat_ui.has_reply())
            .expect("the chat window's scope");
        let heard = app.players.inline_videos.is_sounding(ROUND);
        (reply, heard, app.players.speed)
    })
}

fn open_chat_window(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> AnyWindowHandle {
    // Read, so it opens at the bottom, where the round video is.
    app.update(vcx, |app, _| {
        if let Some(chat) = app
            .demo_session
            .as_mut()
            .and_then(|session| session.chats.get_mut(&CHAT.0))
        {
            chat.unread_count = 0;
        }
    });
    app.update_in(vcx, |app, window, cx| {
        app.open_chat_window_at(CHAT, None, window, cx)
    });
    vcx.run_until_parked();
    let main = vcx.update(|window, _| window.window_handle().window_id());
    vcx.windows()
        .into_iter()
        .find(|handle| handle.window_id() != main)
        .expect("the chat window")
}

#[gpui_kit::test]
fn escape_in_a_chat_window_closes_the_dial_before_its_layers(cx: &mut TestAppContext) {
    for _ in 0..64 {
        queue_backend(&Rc::new(RefCell::new(Script {
            ready: true,
            picture: true,
            ..Script::default()
        })));
    }
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    vcx.update(|window, _| window.activate_window());
    settle(vcx);
    let note = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|session| session.histories.get(&ROUND.0))
            .and_then(|history| history.messages.get(&ROUND.1))
            .map(|message| message.content.clone())
    });
    let Some(MessageContent::VideoNote(note)) = note else {
        panic!("message 611 is a round video");
    };
    let handle = open_chat_window(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(OTHER, window, cx)
    });
    settle(vcx);
    let mut chat = VisualTestContext::from_window(handle, cx);
    let chat = &mut chat;
    chat.update(|window, _| window.activate_window());
    draw(chat, 3);

    let looping = app.read_with(vcx, |app, _| {
        app.players.inline_videos.player(ROUND).is_some()
    });
    assert!(looping, "the round video loops in the chat window");
    // The round video plays with sound in the chat window, a reply waits
    // in its composer (a window layer).
    app.update_in(vcx, |app, _, cx| {
        app.in_window_scope(Some(CHAT), cx, |app, cx| {
            app.play_video_note(CHAT, MessageId(ROUND.1), &note, cx);
            app.chat_ui
                .set_reply(Some(ComposerReplyTo::new(CHAT, REPLY_TO)));
        })
        .expect("the chat window's scope");
    });
    draw(chat, 3);
    assert_eq!(state(&app, vcx), (true, true, 1.0));
    let at = pill(chat).expect("the pill in the chat window");

    // Escape closes the dial; the reply and the note stay.
    right_click(chat, at);
    assert!(dial_open(chat), "a right click opens the dial");
    chat.simulate_keystrokes("escape");
    draw(chat, 2);
    assert!(!dial_open(chat), "Escape closes the dial");
    assert_eq!(state(&app, vcx), (true, true, 1.0), "only the dial closed");

    // A preset picked in the chat window's dial sets the speed.
    right_click(chat, at);
    assert!(dial_open(chat));
    chat.update(|window, cx| window.click(SLOW_ROW, cx));
    draw(chat, 2);
    assert!(!dial_open(chat), "a pick closes the dial");
    assert_eq!(state(&app, vcx), (true, true, 0.5));
    let rate = app
        .read_with(vcx, |app, _| app.players.inline_videos.player(ROUND))
        .expect("the round video's player")
        .transport()
        .rate;
    assert_eq!(rate, 0.5);

    // With the dial shut, Escape reaches the window layer.
    chat.simulate_keystrokes("escape");
    draw(chat, 2);
    assert_eq!(state(&app, vcx), (false, true, 0.5), "the reply went");
}
