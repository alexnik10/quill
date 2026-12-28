#![cfg(test)]
#![cfg(feature = "demo-capture")]
//! GPUI UI tests for Saved Messages in global search and pickers (issue #1640).

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, AppContext, Entity, Focusable, Role, TestAppContext, VisualTestContext, px,
    size,
};
use quill::composer::ForwardDraft;
use quill::ids::{ChatId, MessageId, TopicId, UserId};
use quill::telegram::envelope::{ChatKind, ParsedUser};

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (app, vcx)
}

fn seed_self_user(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.my_user_id = Some(11);
            if let Some(chat) = session.chats.get_mut(&11) {
                chat.kind = ChatKind::Private {
                    user_id: UserId(11),
                };
                chat.title = "Alice Park".into();
            }
            session.users.insert(
                11,
                ParsedUser {
                    id: 11,
                    first_name: "Alice".into(),
                    last_name: "Park".into(),
                    username: "alicepark".into(),
                    active_usernames: vec!["alicepark".into()],
                    ..Default::default()
                },
            );
            // Leave another chat open so selecting Saved Messages switches to chat 11.
            session.open_chat(ChatId(12));
        }
        app.sync_chat_ui(cx);
        cx.notify();
    });
    frames(vcx);
}

fn find_role_matching(
    vcx: &mut VisualTestContext,
    role: Role,
    needle: &str,
) -> Option<A11yNodeSnapshot> {
    vcx.update(|window, _| {
        let tree = window.a11y_tree_snapshot()?;
        tree.nodes.into_iter().find(|node| {
            node.role == role
                && node
                    .label
                    .as_deref()
                    .is_some_and(|label| label.contains(needle))
        })
    })
}

fn find_button_matching(vcx: &mut VisualTestContext, needle: &str) -> Option<A11yNodeSnapshot> {
    find_role_matching(vcx, Role::Button, needle)
}

fn find_option_matching(vcx: &mut VisualTestContext, needle: &str) -> Option<A11yNodeSnapshot> {
    find_role_matching(vcx, Role::ListBoxOption, needle)
}

#[gpui_kit::test]
fn searching_saved_messages_shows_bookmark_row_and_opens_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed_self_user(&app, vcx);

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        app.search_ui.input.update(cx, |input, cx| {
            input.set_value("Saved Messages", window, cx)
        });
        app.sync_search_query("Saved Messages", cx);
    });
    frames(vcx);

    let chat_ids = app.read_with(vcx, |app, _| {
        app.session()
            .map(|s| s.search.search.merged_chat_ids())
            .unwrap_or_default()
    });
    assert_eq!(chat_ids, vec![ChatId(11)]);
    assert!(find_option_matching(vcx, "Saved Messages").is_some());
    assert!(find_option_matching(vcx, "Alice Park").is_none());

    // Own @username also finds Saved Messages and displays "Saved Messages".
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .update(cx, |input, cx| input.set_value("@alicepark", window, cx));
        app.sync_search_query("@alicepark", cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| {
            app.session()
                .map(|s| s.search.search.merged_chat_ids())
                .unwrap_or_default()
        }),
        vec![ChatId(11)]
    );
    assert!(find_option_matching(vcx, "Saved Messages").is_some());

    // Pressing Enter opens Saved Messages.
    app.update_in(vcx, |app, window, cx| {
        app.activate_first_search_result(window, cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(ChatId(11))
    );
}

#[gpui_kit::test]
fn forward_picker_search_finds_saved_messages_by_localized_name(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed_self_user(&app, vcx);

    app.update_in(vcx, |app, window, cx| {
        app.share.forward =
            ForwardDraft::from_message(ChatId(12), TopicId::None, MessageId(40), false).map_or(
                crate::ui::forward_stage::ForwardStage::None,
                crate::ui::forward_stage::ForwardStage::Selecting,
            );
        app.open_forward_picker(window, cx);
        app.share.search_input.update(cx, |input, cx| {
            input.set_value("Saved Messages", window, cx)
        });
        cx.notify();
    });
    frames(vcx);

    let rows: Vec<ChatId> = app.read_with(vcx, |app, _| {
        app.chooser_rows("Saved Messages")
            .into_iter()
            .map(|row| row.id)
            .collect()
    });
    assert_eq!(rows, vec![ChatId(11)]);
    assert!(find_button_matching(vcx, "Saved Messages").is_some());
}

#[gpui_kit::test]
fn clicking_uncreated_saved_messages_in_search_falls_back_cleanly(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        app.search_ui.input.update(cx, |input, cx| {
            input.set_value("Saved Messages", window, cx)
        });
        if let Some(session) = app.demo_session.as_mut() {
            session.my_user_id = Some(999);
            session.apply_local_search_filter("Saved Messages");
        }
        cx.notify();
    });
    frames(vcx);

    assert_eq!(
        app.read_with(vcx, |app, _| {
            app.session()
                .map(|s| s.search.search.merged_chat_ids())
                .unwrap_or_default()
        }),
        vec![ChatId(999)]
    );
    assert!(find_option_matching(vcx, "Saved Messages").is_some());

    app.update_in(vcx, |app, window, cx| {
        app.select_search_chat(ChatId(999), window, cx);
    });
    frames(vcx);

    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));
    assert_eq!(
        app.read_with(vcx, |app, cx| app
            .search_ui
            .input
            .read(cx)
            .value()
            .to_string()),
        ""
    );
    assert_ne!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(ChatId(999))
    );
}
