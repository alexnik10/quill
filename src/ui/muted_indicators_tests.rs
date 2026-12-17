//! GPUI UI tests for consistent muted notification indicators across
//! explicitly muted chats, scope-muted channels, and explicit exceptions.
#![cfg(test)]

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, px, size};
use quill::chat_swipe::{SwipeAction, SwipeLabel};
use quill::ids::ChatId;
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

#[gpui_kit::test]
fn muted_indicators_match_across_explicitly_muted_bot_and_scope_muted_channel(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();

    let seq = AtomicU64::new(10_000);
    app.update_in(&mut vcx, |app, _, cx| {
        app.appearance.swipe_action = SwipeAction::Mute;
        let session = app.demo_session.as_mut().unwrap();
        let setup = [
            r#"{"@type":"updateUser","user":{"@type":"user","id":901,"first_name":"Muted","last_name":"Bot","type":{"@type":"userTypeBot"}}}"#,
            r#"{"@type":"updateNewChat","chat":{"id":901,"title":"Muted Bot","type":{"@type":"chatTypePrivate","user_id":901},"unread_count":2,"positions":[{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"9000000000000000004","is_pinned":false}],"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":2147483647}}}"#,
            r#"{"@type":"updateNewChat","chat":{"id":902,"title":"Scope Muted Channel","type":{"@type":"chatTypeSupergroup","supergroup_id":902,"is_channel":true},"unread_count":1,"positions":[{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"9000000000000000003","is_pinned":false}],"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
            r#"{"@type":"updateNewChat","chat":{"id":903,"title":"Exception Channel","type":{"@type":"chatTypeSupergroup","supergroup_id":903,"is_channel":true},"unread_count":3,"positions":[{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"9000000000000000002","is_pinned":false}],"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":0}}}"#,
            r#"{"@type":"updateNewChat","chat":{"id":904,"title":"Unmuted Contact","type":{"@type":"chatTypePrivate","user_id":904},"unread_count":4,"positions":[{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"9000000000000000001","is_pinned":false}],"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
            r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeChannelChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":2147483647,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
        ];
        for json in setup {
            apply(session, &seq, json);
        }
        cx.notify();
    });
    vcx.run_until_parked();

    app.update_in(&mut vcx, |app, _, cx| {
        let session = app.demo_session.as_ref().unwrap();
        let bot = session.chats.get(&901).unwrap();
        let scope_channel = session.chats.get(&902).unwrap();
        let exception_channel = session.chats.get(&903).unwrap();
        let contact = session.chats.get(&904).unwrap();

        // Explicitly muted bot and scope-muted channel behave identically.
        assert!(session.effective_muted(bot));
        assert!(session.effective_muted(scope_channel));
        assert!(session.effective_muted_forever(scope_channel));
        assert_eq!(app.chat_swipe_label(bot), SwipeLabel::Unmute);
        assert_eq!(app.chat_swipe_label(scope_channel), SwipeLabel::Unmute);
        assert!(app.bottom_bar_facts(session, bot).muted);
        assert!(app.bottom_bar_facts(session, scope_channel).muted);

        // Exception channel overrides muted Channels scope and stays unmuted.
        assert!(!session.effective_muted(exception_channel));
        assert!(!session.effective_muted(contact));
        assert_eq!(app.chat_swipe_label(exception_channel), SwipeLabel::Mute);
        assert_eq!(app.chat_swipe_label(contact), SwipeLabel::Mute);
        assert!(!app.bottom_bar_facts(session, exception_channel).muted);
        assert!(!app.bottom_bar_facts(session, contact).muted);

        // Bulk selection facts see the scope-muted channel as muted.
        app.chat_list.selected.clear();
        app.chat_list.selected.insert(902);
        assert!(!app.selection_facts().any_unmuted);
        app.chat_list.selected.clear();
        app.chat_list.selected.insert(903);
        assert!(app.selection_facts().any_unmuted);
        app.chat_list.selected.clear();

        // Opening the scope-muted channel renders its header/bars cleanly.
        app.demo_session.as_mut().unwrap().open_chat(ChatId(902));
        let _ = app.history_bars(cx);
    });
    vcx.run_until_parked();

    // Runtime scope unmute flips the inheriting channel back to unmuted while
    // keeping the explicitly muted bot muted.
    app.update_in(&mut vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().unwrap();
        apply(
            session,
            &seq,
            r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeChannelChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":0,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
        );
        cx.notify();
    });
    vcx.run_until_parked();

    app.read_with(&vcx, |app, _| {
        let session = app.demo_session.as_ref().unwrap();
        let bot = session.chats.get(&901).unwrap();
        let scope_channel = session.chats.get(&902).unwrap();
        assert!(session.effective_muted(bot));
        assert_eq!(app.chat_swipe_label(bot), SwipeLabel::Unmute);
        assert!(!session.effective_muted(scope_channel));
        assert_eq!(app.chat_swipe_label(scope_channel), SwipeLabel::Mute);
    });
}

#[gpui_kit::test]
fn mute_menu_reports_muted_forever_for_scope_muted_channel_and_inherited_forum_topic(
    cx: &mut TestAppContext,
) {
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
    let app = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();

    let seq = AtomicU64::new(20_000);
    app.update_in(&mut vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().unwrap();
        let setup = [
            r#"{"@type":"updateNewChat","chat":{"id":910,"title":"Scope Forever Channel","type":{"@type":"chatTypeSupergroup","supergroup_id":910,"is_channel":true},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}"#,
            r#"{"@type":"updateScopeNotificationSettings","scope":{"@type":"notificationSettingsScopeChannelChats"},"notification_settings":{"@type":"scopeNotificationSettings","mute_for":2147483647,"sound_id":"0","show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"story_sound_id":"0","show_story_poster":true,"disable_pinned_message_notifications":false,"disable_mention_notifications":false}}"#,
            r#"{"@type":"updateNewChat","chat":{"id":911,"title":"Forever Forum","type":{"@type":"chatTypeSupergroup","supergroup_id":911,"is_channel":false},"unread_count":0,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":2147483647}}}"#,
        ];
        for json in setup {
            apply(session, &seq, json);
        }
        let extra = session.ask_forum_topics(ChatId(911));
        apply(
            session,
            &seq,
            &format!(
                r#"{{"@type":"forumTopics","@extra":"{}","total_count":1,"topics":[{{"info":{{"@type":"forumTopicInfo","chat_id":911,"forum_topic_id":1,"name":"Inherited Topic","icon":{{"@type":"forumTopicIcon","color":0,"custom_emoji_id":"0"}},"is_general":true,"is_closed":false,"is_hidden":false}},"order":"1","is_pinned":false,"unread_count":0,"last_read_inbox_message_id":0,"notification_settings":{{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0}}}}],"next_offset_date":0,"next_offset_message_id":0,"next_offset_forum_topic_id":0}}"#,
                extra.0
            ),
        );

        // Open scope-muted-forever channel and render mute menu.
        session.open_chat(ChatId(910));
        app.open_mute_menu(cx);
        cx.notify();
    });
    vcx.run_until_parked();

    app.read_with(&vcx, |app, _| {
        let session = app.demo_session.as_ref().unwrap();
        let channel = session.chats.get(&910).unwrap();
        assert!(session.effective_muted(channel));
        assert!(session.effective_muted_forever(channel));
        let topic = session.threads.forum_topics.topic(911, 1).unwrap();
        assert!(session.effective_forum_topic_muted(ChatId(911), topic));
        assert!(session.effective_forum_topic_muted_forever(ChatId(911), topic));
    });

    // Switch to forum topic inheriting forever-muted parent and render mute menu.
    app.update_in(&mut vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().unwrap();
        session.open = quill::state::OpenView::Topic {
            chat: ChatId(911),
            topic: 1,
        };
        app.open_mute_menu(cx);
        cx.notify();
    });
    vcx.run_until_parked();
}
