//! A click on a reaction's notification goes to the message reacted to.
use super::*;
use quill::notify::NotificationAction;
use quill::notify::custom::NotifyPlatform;

/// `OLD_PHOTO` of "Photos" got a reaction while nothing was open; its
/// notification is up.
fn notified(cx: &mut TestAppContext) -> Forum {
    let root = quill::scratch::process_dir("quill-notified");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    let mut forum = Forum::new(cx);
    // Quill's own notification windows: nothing leaves the process.
    forum.app.update(&mut forum.vcx, |app, _| {
        app.delivery.windows.platform = NotifyPlatform::Windows;
    });
    forum.take(
        json!({"@type": "updateUser", "user": {"@type": "user", "id": 81,
        "first_name": "Ada", "type": {"@type": "userTypeRegular"},
        "status": {"@type": "userStatusEmpty"}}}),
    );
    forum.take(json!({"@type": "updateReactionNotificationSettings",
        "notification_settings": {"@type": "reactionNotificationSettings",
            "message_reaction_source": {"@type": "reactionNotificationSourceAll"},
            "story_reaction_source": {"@type": "reactionNotificationSourceNone"},
            "poll_vote_source": {"@type": "reactionNotificationSourceNone"},
            "sound_id": "0", "show_preview": true}}));
    forum.take(
        json!({"@type": "updateMessageUnreadReactions", "chat_id": FORUM.0,
        "message_id": OLD_PHOTO, "unread_reaction_count": 1,
        "unread_reactions": [{"@type": "unreadReaction", "is_big": false,
            "type": {"@type": "reactionTypeEmoji", "emoji": "\u{2764}"},
            "sender_id": {"@type": "messageSenderUser", "user_id": 81}}]}),
    );
    forum.serve();
    forum
}

#[gpui_kit::test]
fn a_reactions_notification_opens_the_reacted_message_in_its_topic(cx: &mut TestAppContext) {
    let mut forum = notified(cx);
    forum.update(|app, window, cx| {
        app.run_notification_action(FORUM, NotificationAction::Open, window, cx)
    });
    forum.assert_shows(PHOTOS, OLD_PHOTO);
}

#[gpui_kit::test]
fn a_reactions_notification_goes_to_the_message_in_the_chats_own_window(cx: &mut TestAppContext) {
    let mut forum = notified(cx);
    forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
    forum.update(|app, window, cx| {
        app.run_notification_action(FORUM, NotificationAction::Open, window, cx)
    });
    let (topic, row, highlighted) = forum.app.update(&mut forum.vcx, |app, cx| {
        app.in_window_scope(Some(FORUM), cx, |app, _| {
            (
                app.session().and_then(|s| s.open_forum_topic()),
                app.history
                    .rows
                    .iter()
                    .any(|row| row.contains(MessageId(OLD_PHOTO))),
                app.history.highlight_fade.get().is_some(),
            )
        })
        .expect("the chat window's state")
    });
    assert_eq!(topic, Some(PHOTOS));
    assert!(row && highlighted, "row {row}, highlighted {highlighted}");
}

/// Withdrawing the notification forgets where its click would go.
#[gpui_kit::test]
fn a_dismissed_notification_leaves_no_message_to_go_to(cx: &mut TestAppContext) {
    let mut forum = notified(cx);
    forum.update(|app, _, cx| {
        assert!(!app.delivery.reaction_targets.is_empty());
        app.dismiss_os_notification(FORUM, cx);
        assert!(app.delivery.reaction_targets.is_empty());
    });
}
