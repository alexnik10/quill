//! Headless GPUI AccessKit tests for chat-list row accessible label wiring:
//! chat rows (effective mute, secret preview without Online, drafts, bot flag,
//! single-unread mention deferral, Saved Messages filtering), archive rows,
//! community row + clear button, and forum rows with no dead inner badge nodes.
#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::Role;
use gpui_kit::component::Root;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AppContext as _, Entity, TestAppContext, VisualTestContext,
    px, size,
};
use quill::telegram::OwnedEnvelope;
use quill::telegram::envelope::parse_envelope;
use std::sync::atomic::{AtomicU64, Ordering};

fn apply(session: &mut quill::state::Session, seq: &AtomicU64, json: &str) {
    let n = seq.fetch_add(1, Ordering::Relaxed) + 1;
    let envelope = parse_envelope(json).expect("valid test TDLib JSON");
    session.apply(OwnedEnvelope {
        seq: n,
        client_id: None,
        envelope,
    });
}

fn open_demo(cx: &mut TestAppContext, name: &'static str) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(name))));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app entity");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    (app, vcx)
}

fn draw_a11y_tree(vcx: &mut VisualTestContext) -> A11yTreeSnapshot {
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window
            .a11y_tree_snapshot()
            .expect("a11y tree snapshot after forced draw")
    })
}

fn node_by_tag<'a>(tree: &'a A11yTreeSnapshot, tag: &str) -> &'a A11yNodeSnapshot {
    tree.nodes
        .iter()
        .find(|node| node.tag.as_deref() == Some(tag))
        .unwrap_or_else(|| panic!("missing a11y node with tag `{tag}` in {:?}", tree.nodes))
}

#[gpui_kit::test]
fn chat_rows_wire_effective_muted_secret_online_bot_saved_and_mention_rules(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = open_demo(cx, "ready-chats");
    // Fixed historical timestamp so the test does not depend on wall-clock drift.
    let msg_date = 1_767_254_400; // 2026-01-01 08:00 UTC
    let seq = AtomicU64::new(50_000);

    const MY_ID: i64 = 919;
    app.update_in(&mut vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.my_user_id = Some(MY_ID);
        let my_id = MY_ID;
        let setup = [
            // Online peer for secret chat, online private peer, Alice for group, bot, and self.
            r#"{"@type":"updateUser","user":{"@type":"user","id":910,"first_name":"Oleg","last_name":"","type":{"@type":"userTypeRegular"},"status":{"@type":"userStatusOnline","expires":2147483647}}}"#.to_string(),
            r#"{"@type":"updateUser","user":{"@type":"user","id":911,"first_name":"Ivan","last_name":"Petrov","type":{"@type":"userTypeRegular"},"status":{"@type":"userStatusOnline","expires":2147483647}}}"#.to_string(),
            r#"{"@type":"updateUser","user":{"@type":"user","id":912,"first_name":"Alice","last_name":"","type":{"@type":"userTypeRegular"}}}"#.to_string(),
            r#"{"@type":"updateUser","user":{"@type":"user","id":913,"first_name":"HelperBot","last_name":"","type":{"@type":"userTypeBot"},"status":{"@type":"userStatusOnline","expires":2147483647}}}"#.to_string(),
            format!(
                r#"{{"@type":"updateUser","user":{{"@type":"user","id":{my_id},"first_name":"Self","last_name":"","is_premium":true,"verification_status":{{"@type":"verificationStatus","is_verified":true,"is_scam":false,"is_fake":false,"bot_verification_icon_custom_emoji_id":"0"}},"type":{{"@type":"userTypeRegular"}},"status":{{"@type":"userStatusOnline","expires":2147483647}}}}}}"#
            ),
            // 1. Scope-muted channel (`chat.is_muted() == false`, `effective_muted == true`).
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":920,"title":"Scope Muted Channel","type":{{"@type":"chatTypeSupergroup","supergroup_id":920,"is_channel":true}},"unread_count":2,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"9000000000000000006","is_pinned":false}}],"notification_settings":{{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}},"last_message":{{"id":9201,"chat_id":920,"date":{msg_date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Channel post","entities":[]}}}}}}}}}}"#
            ),
            r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeChannelChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":2147483647,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#.to_string(),
            // 2. Secret chat with online peer: matches visual row (preview, no "Online").
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":921,"title":"Oleg","type":{{"@type":"chatTypeSecret","secret_chat_id":921,"user_id":910}},"unread_count":0,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"9000000000000000005","is_pinned":false}}],"last_message":{{"id":9211,"chat_id":921,"date":{msg_date},"is_outgoing":true,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Encrypted note","entities":[]}}}}}}}}}}"#
            ),
            // 3. Private chat with online peer + draft (no status/date).
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":922,"title":"Ivan Petrov","type":{{"@type":"chatTypePrivate","user_id":911}},"unread_count":0,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"9000000000000000004","is_pinned":false}}],"last_message":{{"id":9221,"chat_id":922,"date":{msg_date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Old message","entities":[]}}}}}},"draft_message":{{"@type":"draftMessage","date":0,"content":{{"@type":"draftMessageContentText","text":{{"@type":"formattedText","text":"Call me back","entities":[]}},"link_preview_options":null}}}}}}}}"#
            ),
            // 4. Group with 1 unread + 1 mention (defers count to @ badge) + sender.
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":923,"title":"Design Team","type":{{"@type":"chatTypeBasicGroup","basic_group_id":923}},"unread_count":1,"unread_mention_count":1,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"9000000000000000007","is_pinned":true}}],"last_message":{{"id":9231,"chat_id":923,"date":{msg_date},"is_outgoing":false,"sender_id":{{"@type":"messageSenderUser","user_id":912}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Ping","entities":[]}}}}}}}}}}"#
            ),
            // 5. Bot chat: announces "bot", never "Online" even when status is Online.
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":924,"title":"HelperBot","type":{{"@type":"chatTypePrivate","user_id":913}},"unread_count":0,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"9000000000000000003","is_pinned":false}}],"last_message":{{"id":9242,"chat_id":924,"date":{msg_date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Ready","entities":[]}}}}}}}}}}"#
            ),
            // 6. Saved Messages (self chat): omits "You:", Premium, Verified, and Online.
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":{my_id},"title":"Self","type":{{"@type":"chatTypePrivate","user_id":{my_id}}},"unread_count":0,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"9000000000000000002","is_pinned":false}}],"last_message":{{"id":9241,"chat_id":{my_id},"date":{msg_date},"is_outgoing":true,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Remember milk","entities":[]}}}}}}}}}}"#
            ),
        ];
        for json in &setup {
            apply(session, &seq, json);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    vcx.run_until_parked();

    let tree = draw_a11y_tree(&mut vcx);

    let scope_label = node_by_tag(&tree, "chat=920")
        .label
        .as_deref()
        .expect("scope channel label");
    assert!(
        scope_label.starts_with(
            "Channel, Scope Muted Channel, 2 new messages, Muted, Channel post, Received "
        ),
        "unexpected scope-muted channel label: {scope_label}"
    );

    let secret_label = node_by_tag(&tree, "chat=921")
        .label
        .as_deref()
        .expect("secret chat label");
    assert!(
        secret_label.starts_with("Secret chat. Oleg, Encrypted note, Sent "),
        "unexpected secret chat label: {secret_label}"
    );
    assert!(!secret_label.contains("Online"));

    let draft_label = node_by_tag(&tree, "chat=922")
        .label
        .as_deref()
        .expect("draft chat label");
    assert_eq!(draft_label, "Ivan Petrov, Online, Draft: Call me back");

    let group_label = node_by_tag(&tree, "chat=923")
        .label
        .as_deref()
        .expect("group label");
    assert!(
        group_label.starts_with("Group, Design Team, Pinned, 1 mention, Alice: Ping, Received "),
        "unexpected group label: {group_label}"
    );

    let bot_label = node_by_tag(&tree, "chat=924")
        .label
        .as_deref()
        .expect("bot label");
    assert!(
        bot_label.starts_with("bot, HelperBot, Ready, Received "),
        "unexpected bot label: {bot_label}"
    );
    assert!(!bot_label.contains("Online"));

    let saved_tag = format!("chat={MY_ID}");
    let saved_label = node_by_tag(&tree, &saved_tag)
        .label
        .as_deref()
        .expect("saved messages label");
    assert!(
        saved_label.starts_with("Saved Messages, Remember milk, Sent "),
        "unexpected Saved Messages label: {saved_label}"
    );
    assert!(!saved_label.contains("You:"));
    assert!(!saved_label.contains("Premium"));
    assert!(!saved_label.contains("Verified"));
    assert!(!saved_label.contains("Online"));
}

#[gpui_kit::test]
fn archive_row_and_collapsed_archive_bar_both_have_archive_tag_and_labels(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_demo(cx, "ready-chats");
    let seq = AtomicU64::new(60_000);
    app.update_in(&mut vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let setup = [
            r#"{"@type":"updateNewChat","chat":{"id":930,"title":"Old Project","type":{"@type":"chatTypeBasicGroup","basic_group_id":930},"unread_count":4,"positions":[{"@type":"chatPosition","list":{"@type":"chatListArchive"},"order":"9000000000000000002","is_pinned":false}]}}"#,
            r#"{"@type":"updateNewChat","chat":{"id":931,"title":"Receipts","type":{"@type":"chatTypeBasicGroup","basic_group_id":931},"unread_count":0,"positions":[{"@type":"chatPosition","list":{"@type":"chatListArchive"},"order":"9000000000000000001","is_pinned":false}]}}"#,
        ];
        for json in setup {
            apply(session, &seq, json);
        }
        app.appearance.archive_collapsed = false;
        cx.notify();
    });
    vcx.run_until_parked();

    let expanded = draw_a11y_tree(&mut vcx);
    let expanded_node = node_by_tag(&expanded, "archive");
    assert_eq!(
        expanded_node.label.as_deref(),
        Some("Archived chats, 1 unread chat, Old Project, Receipts")
    );

    app.update_in(&mut vcx, |app, _, cx| {
        app.appearance.archive_collapsed = true;
        cx.notify();
    });
    vcx.run_until_parked();

    let collapsed = draw_a11y_tree(&mut vcx);
    let collapsed_node = node_by_tag(&collapsed, "archive");
    assert_eq!(
        collapsed_node.label.as_deref(),
        Some("Archived chats, 1 unread chat")
    );
}

#[gpui_kit::test]
fn community_row_label_and_community_mode_clear_label(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_demo(cx, "ready-communities");

    let tree = draw_a11y_tree(&mut vcx);
    let community_node = tree
        .nodes
        .iter()
        .find(|node| {
            node.role == Role::ListBoxOption
                && node
                    .label
                    .as_deref()
                    .is_some_and(|label| label.starts_with("Community, Rustaceans"))
        })
        .unwrap_or_else(|| panic!("missing collapsed community row in {:?}", tree.nodes));
    let label = community_node.label.as_deref().expect("community label");
    let date_tail = label
        .strip_prefix("Community, Rustaceans, 1 unread chat, Rust Weekly, Rust Help, ")
        .unwrap_or_else(|| panic!("unexpected community label: {label}"));
    assert!(
        date_tail.contains(" at "),
        "community label missing readable audio date: {label}"
    );

    // Enter community chat-list mode and verify `community-mode-clear` has clean AccName + no dup description.
    app.update_in(&mut vcx, |app, _, cx| {
        app.enter_community_chat_list_mode(900, cx);
    });
    vcx.run_until_parked();

    let mode_tree = draw_a11y_tree(&mut vcx);
    let clear_btn = mode_tree
        .nodes
        .iter()
        .find(|node| node.role == Role::Button && node.label.as_deref() == Some("Show all chats"))
        .unwrap_or_else(|| {
            panic!(
                "missing community-mode-clear button in {:?}",
                mode_tree.nodes
            )
        });
    assert_eq!(clear_btn.description, None);
}

#[gpui_kit::test]
fn forum_row_announces_forum_unread_topics_active_topic_and_no_inner_badge_nodes(
    cx: &mut TestAppContext,
) {
    let (_app, mut vcx) = open_demo(cx, "ready-forum-row-topics");
    let tree = draw_a11y_tree(&mut vcx);

    let dev_forum = node_by_tag(&tree, "chat=71")
        .label
        .as_deref()
        .expect("Dev Forum label");
    assert!(
        dev_forum.starts_with(
            "Forum, Dev Forum, 2 unread topics, Topic Off topic, Maya: Latest in Off topic, Received "
        ),
        "unexpected forum label: {dev_forum}"
    );
    assert!(
        !dev_forum.contains("Topic Off topic:"),
        "forum topic segment must not produce double colons: {dev_forum}"
    );

    let loading_forum = node_by_tag(&tree, "chat=73")
        .label
        .as_deref()
        .expect("New Forum label");
    assert!(
        loading_forum.starts_with("Forum, New Forum, Loading…, ")
            && loading_forum.contains(", Received "),
        "loading forum should keep both topic status and last message preview: {loading_forum}"
    );

    // No dead inner badge nodes (such as "2 unread" or "Marked as unread") exist as separate AccessKit nodes.
    let dead_badge = tree.nodes.iter().find(|node| {
        node.label
            .as_deref()
            .is_some_and(|label| label.ends_with(" unread") || label == "Marked as unread")
    });
    assert!(
        dead_badge.is_none(),
        "unexpected inner badge node in AccessKit tree: {dead_badge:?}"
    );
}
