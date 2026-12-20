#![cfg(test)]
#![cfg(feature = "demo-capture")]
//! Confirm boxes act on what the user confirmed, not on what is live when
//! they press OK (sweep 09-050, 10-087, 10-068, 12-049).

use super::dispatch_delete_or_leave;
use crate::ui::app::QuillApp;
use crate::ui::dialogs::{ForumTopicAction, GroupConfirmAction};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::connect::{ConnectDriver, RecordingSender};
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{AccountKey, ChatId, UserId};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::ChatKind;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext, Vec<i64>) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    let chats = app.read_with(&vcx, |app, _| {
        let session = app.demo_session.as_ref().expect("a demo session");
        let mut ids: Vec<i64> = session
            .chats
            .values()
            .filter(|chat| chat.in_main_list())
            .map(|chat| chat.id.0)
            .collect();
        ids.sort_unstable();
        ids
    });
    assert!(chats.len() >= 2, "two chats to select");
    (app, vcx, chats)
}

#[gpui_kit::test]
fn bulk_delete_acts_on_the_chats_that_were_selected_when_it_opened(cx: &mut TestAppContext) {
    let (app, mut vcx, chats) = open(cx);
    let (first, second) = (chats[0], chats[1]);
    app.update(&mut vcx, |app, cx| {
        app.chat_list.selected = [first, second].into_iter().collect();
        app.delete_selected_chats(cx);
        // The selection changes while the box is up.
        app.chat_list.selected.clear();
    });
    let targets = app.read_with(&vcx, |app, _| {
        match app.admin.group_confirm_dialog.as_ref().map(|d| &d.action) {
            Some(GroupConfirmAction::RemoveSelectedChats { ids, .. }) => ids.clone(),
            _ => Vec::new(),
        }
    });
    let mut ids: Vec<i64> = targets.iter().map(|chat| chat.0).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec![first, second],
        "the confirmed chats, not the live selection"
    );
}

#[gpui_kit::test]
fn deleting_a_forum_topic_asks_first(cx: &mut TestAppContext) {
    let (app, mut vcx, chats) = open(cx);
    let chat = ChatId(chats[0]);
    app.update(&mut vcx, |app, cx| {
        app.forum_topic_action(chat, 42, ForumTopicAction::Delete, cx);
    });
    let asked = app.read_with(&vcx, |app, _| {
        app.admin.group_confirm_dialog.as_ref().map(|dialog| {
            (
                dialog.action.chat_id(),
                matches!(
                    dialog.action,
                    GroupConfirmAction::DeleteForumTopic {
                        forum_topic_id: 42,
                        ..
                    }
                ),
            )
        })
    });
    assert_eq!(
        asked,
        Some((Some(chat), true)),
        "a confirm box, nothing deleted yet"
    );
}

#[gpui_kit::test]
fn a_chat_windows_menus_use_its_own_chat(cx: &mut TestAppContext) {
    let (app, mut vcx, chats) = open(cx);
    let (main, window_chat) = (ChatId(chats[0]), ChatId(chats[1]));
    app.update(&mut vcx, |app, _| {
        if let Some(session) = app.demo_session.as_mut() {
            session.open = quill::state::OpenView::of(Some(main));
        }
        assert_eq!(app.viewed_chat(), Some(main));
        app.windows.scope = Some(window_chat);
        assert_eq!(
            app.viewed_chat(),
            Some(window_chat),
            "the window in scope, not the main window's chat"
        );
        app.windows.scope = None;
    });
}

fn recording_driver(
    updates: &[&str],
) -> (ConnectDriver<Arc<RecordingSender>>, Arc<RecordingSender>) {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let credentials = quill::credentials::TelegramCredentials {
        api_id: 99,
        api_hash: "unit-test-hash-not-for-network".into(),
    };
    let dir = quill::scratch::unique_dir("quill-group-confirm-test");
    let store = quill::platform::MemorySecretStore::new();
    let prepared =
        quill::connect::prepare_connect(&dir, AccountKey::primary(), &store, &credentials)
            .expect("prepare");
    let session = quill::state::Session::new(AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), credentials, prepared);
    let seq = AtomicU64::new(0);
    for json in updates {
        if let Some(parsed) = copy_and_parse(json, &seq, &sink) {
            let _ = driver.ingest(parsed);
        }
    }
    (driver, recorder)
}

fn sent_json(recorder: &RecordingSender) -> Vec<Value> {
    recorder
        .snapshot()
        .into_iter()
        .filter_map(|j| serde_json::from_str(&j).ok())
        .collect()
}

fn set_demo_chat(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    chat_id: ChatId,
    kind: ChatKind,
    only_for_self: bool,
    for_all: bool,
) {
    app.update(vcx, |app, cx| {
        if let Some(chat) = app
            .demo_session
            .as_mut()
            .and_then(|s| s.chats.get_mut(&chat_id.0))
        {
            chat.kind = kind;
            chat.can_be_deleted_only_for_self = only_for_self;
            chat.can_be_deleted_for_all_users = for_all;
        }
        cx.notify();
    });
}

#[gpui_kit::test]
fn private_delete_chat_checkbox_toggles_and_dispatches_revoke(cx: &mut TestAppContext) {
    let (app, mut vcx, chats) = open(cx);
    let chat_id = ChatId(chats[0]);
    let peer_first = app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        let chat_title = {
            let chat = session.chats.get_mut(&chat_id.0).expect("chat");
            chat.kind = ChatKind::Private {
                user_id: UserId(chat_id.0),
            };
            chat.can_be_deleted_only_for_self = true;
            chat.can_be_deleted_for_all_users = true;
            chat.title.clone()
        };
        let name = session
            .user(chat_id.0)
            .map(|u| u.first_name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or(chat_title);
        cx.notify();
        name
    });
    app.update(&mut vcx, |app, cx| {
        app.open_delete_chat_confirm(chat_id, cx);
    });
    frames(&mut vcx);

    let (checked, label) = vcx.update(|window, _| {
        let cb = window.find("delete-chat-revoke");
        (cb.checked(), cb.label().map(str::to_string))
    });
    assert_eq!(checked, Some(false), "checkbox defaults to unchecked");
    assert_eq!(
        label.as_deref(),
        Some(format!("Also delete for {peer_first}").as_str())
    );

    vcx.update(|window, cx| window.click("delete-chat-revoke", cx));
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| window.find("delete-chat-revoke").checked()),
        Some(true)
    );
    let action_checked = app.read_with(&vcx, |app, _| {
        app.admin
            .group_confirm_dialog
            .as_ref()
            .map(|d| d.action.clone())
    });
    assert_eq!(
        action_checked,
        Some(GroupConfirmAction::RemoveFromList {
            chat_id,
            revoke: true
        })
    );

    // Toggle back to unchecked, and also test Cancel resets cleanly.
    vcx.update(|window, cx| window.click("delete-chat-revoke", cx));
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| window.find("delete-chat-revoke").checked()),
        Some(false)
    );

    // Dispatch both revoke=false and revoke=true through the production dispatcher.
    let init = [
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        &format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{},"title":"Peer","type":{{"@type":"chatTypePrivate","user_id":{}}},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}}}"#,
            chat_id.0, chat_id.0
        ),
    ];
    let (mut driver_no, rec_no) = recording_driver(&init);
    dispatch_delete_or_leave(
        &mut driver_no,
        &GroupConfirmAction::RemoveFromList {
            chat_id,
            revoke: false,
        },
    )
    .expect("dispatch false");
    let req_no = sent_json(&rec_no)
        .into_iter()
        .find(|v| v["@type"] == "deleteChatHistory")
        .expect("deleteChatHistory");
    assert_eq!(req_no["remove_from_chat_list"], true);
    assert_eq!(req_no["revoke"], false);

    let (mut driver_yes, rec_yes) = recording_driver(&init);
    dispatch_delete_or_leave(
        &mut driver_yes,
        &GroupConfirmAction::RemoveFromList {
            chat_id,
            revoke: true,
        },
    )
    .expect("dispatch true");
    let req_yes = sent_json(&rec_yes)
        .into_iter()
        .find(|v| v["@type"] == "deleteChatHistory")
        .expect("deleteChatHistory");
    assert_eq!(req_yes["remove_from_chat_list"], true);
    assert_eq!(req_yes["revoke"], true);

    // Toggle on, dismiss via Cancel, and reopen -> must start unchecked again.
    vcx.update(|window, cx| window.click("delete-chat-revoke", cx));
    frames(&mut vcx);
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.admin.group_confirm_dialog.is_none()));
    app.update(&mut vcx, |app, cx| {
        app.open_delete_chat_confirm(chat_id, cx);
    });
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| window.find("delete-chat-revoke").checked()),
        Some(false),
        "reopening after dismiss resets revoke to false"
    );
}

#[gpui_kit::test]
fn non_revocable_private_saved_bot_and_closed_secret_hide_checkbox(cx: &mut TestAppContext) {
    let (app, mut vcx, chats) = open(cx);
    let chat_id = ChatId(chats[0]);

    // 1. Self-only private chat.
    set_demo_chat(
        &app,
        &mut vcx,
        chat_id,
        ChatKind::Private {
            user_id: UserId(500),
        },
        true,
        false,
    );
    app.update(&mut vcx, |app, cx| {
        app.open_delete_chat_confirm(chat_id, cx)
    });
    frames(&mut vcx);
    assert!(vcx.update(|window, _| window.try_find("delete-chat-revoke").is_none()));
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);

    // 2. Saved Messages (even if TDLib flags report both true).
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session.my_user_id = Some(501);
        let mut saved_chat = session.chats.get(&chat_id.0).expect("chat").clone();
        saved_chat.id = ChatId(501);
        saved_chat.kind = ChatKind::Private {
            user_id: UserId(501),
        };
        saved_chat.can_be_deleted_only_for_self = true;
        saved_chat.can_be_deleted_for_all_users = true;
        session.chats.insert(501, saved_chat);
        app.open_delete_chat_confirm(ChatId(501), cx);
    });
    frames(&mut vcx);
    assert!(vcx.update(|window, _| window.try_find("delete-chat-revoke").is_none()));
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);

    // 3. Regular bot.
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session.users.insert(
            502,
            quill::telegram::envelope::ParsedUser {
                id: 502,
                first_name: "Helper".into(),
                is_bot: true,
                ..Default::default()
            },
        );
        let chat = session.chats.get_mut(&chat_id.0).expect("chat");
        chat.kind = ChatKind::Private {
            user_id: UserId(502),
        };
        chat.can_be_deleted_only_for_self = true;
        chat.can_be_deleted_for_all_users = true;
        app.open_delete_chat_confirm(chat_id, cx);
    });
    frames(&mut vcx);
    assert!(vcx.update(|window, _| window.try_find("delete-chat-revoke").is_none()));
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);

    // 4. Pending, Closed, and unknown-state secret chats have no checkbox; Ready
    // secret chat (with TDLib's real active flags: only_for_self=false, for_all=true)
    // shows the checkbox unchecked by default, and toggles on click.
    for (state, only_for_self, tdlib_for_all) in [
        (
            Some(quill::telegram::envelope::SecretChatState::Pending),
            false,
            true,
        ),
        (
            Some(quill::telegram::envelope::SecretChatState::Pending),
            true,
            false,
        ),
        (
            Some(quill::telegram::envelope::SecretChatState::Closed),
            true,
            false,
        ),
        (
            Some(quill::telegram::envelope::SecretChatState::Closed),
            true,
            true,
        ),
        (None, false, true),
    ] {
        set_demo_chat(
            &app,
            &mut vcx,
            chat_id,
            ChatKind::Secret {
                secret_chat_id: 77,
                user_id: UserId(500),
            },
            only_for_self,
            tdlib_for_all,
        );
        app.update(&mut vcx, |app, cx| {
            if let Some(chat) = app
                .demo_session
                .as_mut()
                .and_then(|s| s.chats.get_mut(&chat_id.0))
            {
                chat.secret_state = state.clone();
            }
            app.open_delete_chat_confirm(chat_id, cx);
        });
        frames(&mut vcx);
        assert!(vcx.update(|window, _| window.try_find("delete-chat-revoke").is_none()));
        vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
        frames(&mut vcx);
    }

    set_demo_chat(
        &app,
        &mut vcx,
        chat_id,
        ChatKind::Secret {
            secret_chat_id: 77,
            user_id: UserId(500),
        },
        false,
        true,
    );
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.users.insert(
                500,
                quill::telegram::envelope::ParsedUser {
                    id: 500,
                    first_name: "Alice".into(),
                    ..Default::default()
                },
            );
            if let Some(chat) = session.chats.get_mut(&chat_id.0) {
                chat.secret_state = Some(quill::telegram::envelope::SecretChatState::Ready);
            }
        }
        app.open_delete_chat_confirm(chat_id, cx);
    });
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| (
            window.find("delete-chat-revoke").checked(),
            window
                .find("delete-chat-revoke")
                .label()
                .map(str::to_string),
        )),
        (Some(false), Some("Also delete for Alice".into()))
    );
    vcx.update(|window, cx| window.click("delete-chat-revoke", cx));
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| window.find("delete-chat-revoke").checked()),
        Some(true)
    );
}

#[gpui_kit::test]
fn basic_group_and_channel_creator_checkbox_switches_leave_to_delete(cx: &mut TestAppContext) {
    let (app, mut vcx, chats) = open(cx);
    let chat_id = ChatId(chats[0]);

    // Basic group creator (`only_for_self: true, for_all: true`).
    set_demo_chat(
        &app,
        &mut vcx,
        chat_id,
        ChatKind::BasicGroup { basic_group_id: 88 },
        true,
        true,
    );
    app.update(&mut vcx, |app, cx| {
        app.open_delete_chat_confirm(chat_id, cx)
    });
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| (
            window.find("delete-chat-revoke").checked(),
            window
                .find("delete-chat-revoke")
                .label()
                .map(str::to_string),
            window.find("g1-confirm-submit").label().map(str::to_string),
        )),
        (
            Some(false),
            Some("Delete for everyone".into()),
            Some("Leave".into())
        )
    );
    vcx.update(|window, cx| window.click("delete-chat-revoke", cx));
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| window.find("g1-confirm-submit").label().map(str::to_string)),
        Some("Delete".into())
    );
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);

    // Non-creator basic group has no checkbox and keeps "Leave".
    set_demo_chat(
        &app,
        &mut vcx,
        chat_id,
        ChatKind::BasicGroup { basic_group_id: 88 },
        true,
        false,
    );
    app.update(&mut vcx, |app, cx| {
        app.open_delete_chat_confirm(chat_id, cx)
    });
    frames(&mut vcx);
    assert!(vcx.update(|window, _| window.try_find("delete-chat-revoke").is_none()));
    assert_eq!(
        vcx.update(|window, _| window.find("g1-confirm-submit").label().map(str::to_string)),
        Some("Leave".into())
    );
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);

    // Channel creator (`for_all: true`, non-monoforum).
    set_demo_chat(
        &app,
        &mut vcx,
        chat_id,
        ChatKind::Supergroup {
            supergroup_id: 99,
            is_channel: true,
        },
        false,
        true,
    );
    app.update(&mut vcx, |app, cx| app.open_leave_chat_confirm(chat_id, cx));
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| (
            window.find("delete-chat-revoke").checked(),
            window.find("g1-confirm-submit").label().map(str::to_string),
        )),
        (Some(false), Some("Leave".into()))
    );
    vcx.update(|window, cx| window.click("delete-chat-revoke", cx));
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| window.find("g1-confirm-submit").label().map(str::to_string)),
        Some("Delete".into())
    );
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);

    // Direct messages monoforum hides the checkbox even when `for_all: true`.
    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        let chat = session.chats.get_mut(&chat_id.0).expect("chat");
        chat.kind = ChatKind::Supergroup {
            supergroup_id: 199,
            is_channel: false,
        };
        chat.can_be_deleted_for_all_users = true;
        session
            .groups
            .supergroup_direct_messages
            .insert(199, quill::suggested_posts::DirectMessagesRole::Member);
        app.open_leave_chat_confirm(chat_id, cx);
    });
    frames(&mut vcx);
    assert!(vcx.update(|window, _| window.try_find("delete-chat-revoke").is_none()));

    // Verify dispatch sends leaveChat when unchecked and deleteChat when checked.
    let (mut drv_grp_leave, rec_grp_leave) = recording_driver(&[
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-50,"title":"Grp","type":{"@type":"chatTypeBasicGroup","basic_group_id":50},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
    ]);
    dispatch_delete_or_leave(
        &mut drv_grp_leave,
        &GroupConfirmAction::RemoveFromList {
            chat_id: ChatId(-50),
            revoke: false,
        },
    )
    .expect("dispatch group leave");
    assert!(
        sent_json(&rec_grp_leave)
            .iter()
            .any(|v| v["@type"] == "leaveChat")
    );

    let (mut drv_grp_del, rec_grp_del) = recording_driver(&[
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-50,"title":"Grp","type":{"@type":"chatTypeBasicGroup","basic_group_id":50},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
    ]);
    dispatch_delete_or_leave(
        &mut drv_grp_del,
        &GroupConfirmAction::RemoveFromList {
            chat_id: ChatId(-50),
            revoke: true,
        },
    )
    .expect("dispatch group delete");
    assert!(
        sent_json(&rec_grp_del)
            .iter()
            .any(|v| v["@type"] == "deleteChat")
    );

    let (mut drv_ch_leave, rec_ch_leave) = recording_driver(&[
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-60,"title":"Ch","type":{"@type":"chatTypeSupergroup","supergroup_id":60,"is_channel":true},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
    ]);
    dispatch_delete_or_leave(
        &mut drv_ch_leave,
        &GroupConfirmAction::LeaveChat {
            chat_id: ChatId(-60),
            revoke: false,
        },
    )
    .expect("dispatch channel leave");
    assert!(
        sent_json(&rec_ch_leave)
            .iter()
            .any(|v| v["@type"] == "leaveChat")
    );

    let (mut drv_ch_del, rec_ch_del) = recording_driver(&[
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-60,"title":"Ch","type":{"@type":"chatTypeSupergroup","supergroup_id":60,"is_channel":true},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
    ]);
    dispatch_delete_or_leave(
        &mut drv_ch_del,
        &GroupConfirmAction::LeaveChat {
            chat_id: ChatId(-60),
            revoke: true,
        },
    )
    .expect("dispatch channel delete");
    assert!(
        sent_json(&rec_ch_del)
            .iter()
            .any(|v| v["@type"] == "deleteChat")
    );
}

#[gpui_kit::test]
fn bulk_delete_checkbox_and_chat_and_account_switch_resets(cx: &mut TestAppContext) {
    let (app, mut vcx, chats) = open(cx);
    let first = ChatId(chats[0]);
    let second = ChatId(chats[1]);

    set_demo_chat(
        &app,
        &mut vcx,
        first,
        ChatKind::Private {
            user_id: UserId(first.0),
        },
        true,
        true,
    );
    set_demo_chat(
        &app,
        &mut vcx,
        second,
        ChatKind::BasicGroup { basic_group_id: 22 },
        true,
        true,
    );
    app.update(&mut vcx, |app, cx| {
        app.chat_list.selected = [first.0, second.0].into_iter().collect();
        app.delete_selected_chats(cx);
    });
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| (
            window.find("delete-chat-revoke").checked(),
            window
                .find("delete-chat-revoke")
                .label()
                .map(str::to_string),
        )),
        (Some(false), Some("Delete for everyone".into()))
    );
    vcx.update(|window, cx| window.click("delete-chat-revoke", cx));
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| window.find("delete-chat-revoke").checked()),
        Some(true)
    );

    // Bulk dispatch sends revoke=true for revocable private & ready secret chats, and leaveChat for basic group.
    let (mut driver, rec) = recording_driver(&[
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":1,"title":"Saved","type":{"@type":"chatTypePrivate","user_id":1},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"1"}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":2,"title":"Alice","type":{"@type":"chatTypePrivate","user_id":2},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-3,"title":"Grp","type":{"@type":"chatTypeBasicGroup","basic_group_id":3},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":4,"title":"SecretReady","type":{"@type":"chatTypeSecret","secret_chat_id":4,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":4,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":true,"key_hash":"","layer":144}}"#,
    ]);
    dispatch_delete_or_leave(
        &mut driver,
        &GroupConfirmAction::RemoveSelectedChats {
            ids: vec![ChatId(1), ChatId(2), ChatId(-3), ChatId(4)],
            revoke: true,
        },
    )
    .expect("dispatch bulk delete");
    let packets = sent_json(&rec);
    assert!(
        packets.iter().any(|v| v["@type"] == "deleteChatHistory"
            && v["chat_id"] == 1
            && v["revoke"] == false)
    );
    assert!(
        packets
            .iter()
            .any(|v| v["@type"] == "deleteChatHistory" && v["chat_id"] == 2 && v["revoke"] == true)
    );
    assert!(
        packets
            .iter()
            .any(|v| v["@type"] == "leaveChat" && v["chat_id"] == -3)
    );
    assert!(
        packets
            .iter()
            .any(|v| v["@type"] == "deleteChatHistory" && v["chat_id"] == 4 && v["revoke"] == true)
    );

    // Bulk delete with a single Ready secret chat (real TDLib flags: only_for_self=false, for_all=true)
    // shows the checkbox labeled "Also delete for Alice".
    set_demo_chat(
        &app,
        &mut vcx,
        first,
        ChatKind::Secret {
            secret_chat_id: 88,
            user_id: UserId(500),
        },
        false,
        true,
    );
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.users.insert(
                500,
                quill::telegram::envelope::ParsedUser {
                    id: 500,
                    first_name: "Alice".into(),
                    ..Default::default()
                },
            );
            if let Some(chat) = session.chats.get_mut(&first.0) {
                chat.secret_state = Some(quill::telegram::envelope::SecretChatState::Ready);
            }
        }
        app.chat_list.selected = [first.0].into_iter().collect();
        app.delete_selected_chats(cx);
    });
    frames(&mut vcx);
    assert_eq!(
        vcx.update(|window, _| (
            window.find("delete-chat-revoke").checked(),
            window
                .find("delete-chat-revoke")
                .label()
                .map(str::to_string),
        )),
        (Some(false), Some("Also delete for Alice".into()))
    );
    vcx.update(|window, cx| window.click("g1-confirm-cancel", cx));
    frames(&mut vcx);

    // Chat switch closes an open chat-scoped GroupConfirm dialog.
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.open = quill::state::OpenView::of(Some(first));
        }
        app.sync_chat_ui(cx);
        app.open_delete_chat_confirm(first, cx);
        app.set_group_confirm_revoke(true, cx);
    });
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.admin.group_confirm_dialog.is_some()));
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.open = quill::state::OpenView::of(Some(second));
        }
        app.sync_chat_ui(cx);
    });
    frames(&mut vcx);
    assert!(
        app.read_with(&vcx, |app, _| app.admin.group_confirm_dialog.is_none()),
        "switching chats closes the old chat's delete dialog"
    );

    // Account switch closes any open delete dialog cleanly.
    app.update(&mut vcx, |app, cx| {
        app.open_delete_chat_confirm(second, cx);
        app.set_group_confirm_revoke(true, cx);
    });
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.admin.group_confirm_dialog.is_some()));
    app.update_in(&mut vcx, |app, window, cx| {
        app.switch_account(&AccountKey("other".into()), "", window, cx);
    });
    frames(&mut vcx);
    assert!(
        app.read_with(&vcx, |app, _| app.admin.group_confirm_dialog.is_none()),
        "switching accounts drops the delete dialog"
    );
}

#[gpui_kit::test]
fn closed_secret_chat_hides_composer_updates_header_and_offers_delete_button(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx, chats) = open(cx);
    let chat_id = ChatId(chats[0]);
    set_demo_chat(
        &app,
        &mut vcx,
        chat_id,
        ChatKind::Secret {
            secret_chat_id: 91,
            user_id: UserId(500),
        },
        false,
        true,
    );
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.users.insert(
                500,
                quill::telegram::envelope::ParsedUser {
                    id: 500,
                    first_name: "Alice".into(),
                    ..Default::default()
                },
            );
            if let Some(chat) = session.chats.get_mut(&chat_id.0) {
                chat.secret_state = Some(quill::telegram::envelope::SecretChatState::Pending);
            }
            session.open = quill::state::OpenView::of(Some(chat_id));
        }
        app.sync_chat_ui(cx);
        cx.notify();
    });
    frames(&mut vcx);

    assert_eq!(
        app.read_with(&vcx, |app, _| (
            app.composer_available(app.pane_mode()),
            app.secret_status_subtitle(chat_id)
                .map(|(_, accent)| accent),
        )),
        (false, Some(true))
    );

    // Remote peer closes the secret chat: composer stays hidden, subtitle turns muted
    // "Secret chat closed", delete flags normalize to (true, false), and the footer
    // shows a Delete chat button that opens the self-only delete confirm dialog.
    let next_seq = app.read_with(&vcx, |app, _| {
        app.demo_session
            .as_ref()
            .map_or(0, |s| s.last_seq.saturating_add(1))
    });
    let seq = AtomicU64::new(next_seq);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let closed_env = copy_and_parse(
        r#"{"@type":"updateSecretChat","secret_chat":{"id":91,"user_id":500,"state":{"@type":"secretChatStateClosed"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        &seq,
        &sink,
    )
    .expect("parse updateSecretChat");
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.apply(closed_env);
        }
        cx.notify();
    });
    frames(&mut vcx);

    assert_eq!(
        app.read_with(&vcx, |app, _| (
            app.composer_available(app.pane_mode()),
            app.secret_status_subtitle(chat_id),
        )),
        (
            false,
            Some((
                quill::lang::tr(quill::lang::keys::Q_OPS_SECRET_CHAT_CLOSED).to_string(),
                false,
            ))
        )
    );
    assert!(vcx.update(|window, _| window.try_find("secret-chat-closed-delete").is_some()));

    vcx.update(|window, cx| window.click("secret-chat-closed-delete", cx));
    frames(&mut vcx);
    assert!(vcx.update(|window, _| window.try_find("delete-chat-revoke").is_none()));
    assert_eq!(
        app.read_with(&vcx, |app, _| {
            app.admin
                .group_confirm_dialog
                .as_ref()
                .map(|d| d.action.clone())
        }),
        Some(GroupConfirmAction::RemoveFromList {
            chat_id,
            revoke: false,
        })
    );
}
