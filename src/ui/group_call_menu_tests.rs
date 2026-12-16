//! GPUI UI tests for the group video chat kebab menu, default muted join,
//! and leave/end confirmation box (needs `demo-capture` for test support).
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput,
    TestAppContext, VisualTestContext, point, px, size,
};
use quill::state::ActiveGroupCall;
use quill::telegram::envelope::{MessageSender, ParsedGroupCallParticipant};

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn self_participant(force_muted: bool, hand_raised: bool) -> ParsedGroupCallParticipant {
    ParsedGroupCallParticipant {
        participant_id: MessageSender::User { user_id: 1 },
        audio_source_id: 10,
        screen_sharing_audio_source_id: 0,
        is_current_user: true,
        is_speaking: false,
        is_hand_raised: hand_raised,
        can_be_muted_for_all_users: false,
        can_be_unmuted_for_all_users: false,
        can_be_muted_for_current_user: false,
        can_be_unmuted_for_current_user: false,
        is_muted_for_all_users: force_muted,
        is_muted_for_current_user: false,
        can_unmute_self: !force_muted,
        volume_level: 10_000,
        order: "100".into(),
        video_info: None,
        screen_sharing_video_info: None,
    }
}

fn open_group_call(
    cx: &mut TestAppContext,
    can_be_managed: bool,
    joined: bool,
) -> (Entity<QuillApp>, VisualTestContext, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-channels")),
            )
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
    let mut main = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut main);
    app.update_in(&mut main, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session.calls.active_group_call = Some(ActiveGroupCall {
            is_video_chat: true,
            is_joined: joined,
            can_be_managed,
            participant_count: 1,
            participants: vec![self_participant(false, false)].into(),
            title: "Design review".into(),
            ..ActiveGroupCall::fresh(4401)
        });
        cx.notify();
    });
    frames(&mut main);
    frames(&mut main);
    let window = app
        .read_with(&main, |app, _| app.group_call.window.handle())
        .expect("group call window opens");
    let mut call = VisualTestContext::from_window(window, cx);
    frames(&mut call);
    (app, main, call)
}

#[gpui_kit::test]
fn group_call_join_defaults_to_muted_even_without_ptt(cx: &mut TestAppContext) {
    let (app, mut main, mut call) = open_group_call(cx, true, false);
    app.update_in(&mut main, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session.calls.prefs.push_to_talk.enabled = false;
        session.set_group_call_self_muted(false);
        app.join_active_group_call(cx);
    });
    frames(&mut call);
    app.read_with(&call, |app, _| {
        let tracked = app
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .expect("tracked call");
        assert!(tracked.is_joined);
        assert!(tracked.is_muted_self, "joining must start muted by default");
    });
}

#[gpui_kit::test]
fn group_call_kebab_menu_opens_populated_and_not_covered_by_pin(cx: &mut TestAppContext) {
    let (app, _main, mut call) = open_group_call(cx, true, true);
    let menu_btn = call
        .debug_bounds("group-call-menu")
        .expect("group-call-menu button is rendered");
    let pin_btn = call
        .debug_bounds("group-call-pin-on-top")
        .expect("pin button is rendered");
    assert!(
        pin_btn.right() <= menu_btn.left(),
        "pin button ({pin_btn:?}) must sit to the left of group-call-menu ({menu_btn:?})"
    );
    assert!(
        call.debug_bounds("group-call-member-user:1-more").is_none(),
        "own normal participant row must not render an empty member kebab button"
    );

    call.simulate_click(menu_btn.center(), Modifiers::default());
    frames(&mut call);

    let popup = call
        .update(|window, _| gpui_kit::base::test_support::find(window, &[], &"popup-menu".into()))
        .expect("clicking group-call-menu opens popup-menu");
    assert!(
        popup.bounds().size.height > px(60.),
        "kebab menu popup must be populated, not empty: {:?}",
        popup.bounds()
    );
    app.read_with(&call, |app, _| {
        assert!(app.leave_box_end().is_none());
    });
}

#[gpui_kit::test]
fn group_call_leave_and_end_confirmation_flow(cx: &mut TestAppContext) {
    let (app, mut main, mut call) = open_group_call(cx, true, true);
    let leave_btn = call
        .debug_bounds("group-call-leave")
        .expect("leave button is rendered");
    call.simulate_click(leave_btn.center(), Modifiers::default());
    frames(&mut call);

    assert!(call.debug_bounds("group-call-leave-box").is_some());
    app.read_with(&call, |app, _| {
        assert_eq!(app.leave_box_end(), Some(false));
    });

    // Toggle "End video chat" checkbox on.
    let checkbox = call
        .debug_bounds("group-call-also-end")
        .expect("also-end checkbox is rendered for manager");
    call.simulate_click(checkbox.center(), Modifiers::default());
    frames(&mut call);
    app.read_with(&call, |app, _| {
        assert_eq!(app.leave_box_end(), Some(true));
    });

    // Escape dismisses the confirmation box cleanly.
    call.simulate_keystrokes("escape");
    frames(&mut call);
    assert!(call.debug_bounds("group-call-leave-box").is_none());
    app.read_with(&call, |app, _| {
        assert!(app.leave_box_end().is_none());
        assert!(
            app.session()
                .and_then(|s| s.calls.active_group_call.as_ref())
                .is_some()
        );
    });

    // Open via "End Video Chat" action and confirm.
    app.update_in(&mut call, |app, _, cx| {
        app.open_group_call_end_dialog(cx);
    });
    frames(&mut call);
    app.read_with(&call, |app, _| {
        assert_eq!(app.leave_box_end(), Some(true));
    });
    let confirm = call
        .debug_bounds("group-call-leave-confirm")
        .expect("confirm button");
    let pos = confirm.center();
    call.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: pos,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    });
    frames(&mut main);
    app.read_with(&main, |app, _| {
        assert!(app.leave_box_end().is_none());
        assert!(
            app.session()
                .and_then(|s| s.calls.active_group_call.as_ref())
                .is_none(),
            "confirming End video chat ends the active call"
        );
    });
    let _ = point(0., 0.);
}
