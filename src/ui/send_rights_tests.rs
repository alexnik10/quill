//! Who has a message field: comments, and topics for owners.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::forum_rig_tests::*;
use crate::ui::topic_jump_tests::{FORUM, Forum, TALK};
use gpui_kit::TestAppContext;
use quill::ids::{ChatId, MessageId};
use serde_json::json;

/// Comments of a channel post are open to people who never joined
/// the discussion group (tdesktop `Data::CanSendAnyOf`: `HasLink` and not
/// `JoinToWrite`; `BottomControls::isJoinGroup` is false then).
#[gpui_kit::test]
fn comments_can_be_written_without_joining_the_group(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    chat(&mut forum, CHANNEL, true, "News");
    status(&mut forum, CHANNEL, true, member());
    chat(&mut forum, DISCUSSION, false, "News chat");
    status(
        &mut forum,
        DISCUSSION,
        false,
        json!({"@type": "chatMemberStatusLeft"}),
    );
    open(&mut forum, CHANNEL);
    act(&mut forum, |app, window, cx| {
        app.open_thread_view(ChatId(CHANNEL), MessageId(POST), window, cx)
    });
    let ask = sent(&mut forum, "getMessageThread")
        .pop()
        .expect("the thread is asked for");
    forum.take(
        json!({"@type": "messageThreadInfo", "@extra": ask["@extra"].clone(),
        "chat_id": DISCUSSION, "message_thread_id": 2_097_152,
        "reply_info": {"@type": "messageReplyInfo", "reply_count": 0,
            "recent_replier_ids": [], "last_read_inbox_message_id": 0,
            "last_read_outbox_message_id": 0, "last_message_id": 0},
        "unread_message_count": 0,
        "messages": [{"@type": "message", "id": 2_097_152, "chat_id": DISCUSSION,
            "is_outgoing": false, "date": 1_790_000_000,
            "sender_id": {"@type": "messageSenderChat", "chat_id": CHANNEL},
            "content": text("the post")}],
        "draft_message": null}),
    );
    act(&mut forum, |_, _, _| {});
    act(&mut forum, |_, _, _| {});
    let chat = forum.app.read_with(&forum.vcx, |app, _| app.open_chat_id());
    assert_eq!(chat, Some(ChatId(DISCUSSION)), "the comments are on screen");
    assert!(
        can_write(&mut forum),
        "the comment field is replaced by \"Join group\""
    );
}

/// The group's default rights bind its members, not its owner and
/// admins (tdesktop `Data::CanSendAnyOf`: `channel->hasAdminRights()`).
#[gpui_kit::test]
fn an_owner_writes_in_a_topic_where_members_may_not(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    status(&mut forum, 16, false, creator());
    no_texts(&mut forum);
    forum.open_forum();
    forum.open_topic(TALK);
    assert!(can_write(&mut forum), "the owner has no field in the topic");
}

/// A closed topic stays open to those who can reopen it (tdesktop
/// `CanSendAnyOf(thread)`: `!topic->closed() || topic->canToggleClosed()`).
#[gpui_kit::test]
fn an_owner_writes_in_a_closed_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    status(&mut forum, 16, false, creator());
    forum.open_forum();
    forum.open_topic(TALK);
    forum.take(json!({"@type": "updateForumTopicInfo", "info": {
        "@type": "forumTopicInfo", "chat_id": FORUM.0, "forum_topic_id": TALK,
        "name": "Talk", "icon": {"@type": "forumTopicIcon", "color": 16766590,
            "custom_emoji_id": "0"},
        "is_general": false, "is_closed": true, "is_hidden": false}}));
    act(&mut forum, |_, _, _| {});
    assert!(
        can_write(&mut forum),
        "the owner has no field in the closed topic"
    );
    act(&mut forum, |app, window, cx| {
        app.submit_composer("closing note".into(), Default::default(), window, cx)
    });
    assert_eq!(
        sent(&mut forum, "sendMessage").len(),
        1,
        "the note went out"
    );
}
