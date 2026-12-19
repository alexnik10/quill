use super::*;
use crate::chatlist_style::ChatPreviewStyle;
use crate::ids::{ChatId, MessageId, UserId};
use crate::peer_badge::VerificationStatus;
use crate::promotion::RowBadge;
use crate::state::{
    ChatLastMessage, ChatSummary, LastPreview, ListPosition, OwnMember, RowForum, RowTopic,
    RowTopicsView, VideoChatInfo,
};
use crate::telegram::envelope::{
    ChatAction, ChatDraft, ChatKind, ChatNotificationSettings, DraftBody, DraftReply,
    MessageSendState, MessageSender,
};
use std::collections::BTreeMap;

fn base_chat(kind: ChatKind, title: &str) -> ChatSummary {
    ChatSummary {
        id: ChatId(1),
        title: title.to_string(),
        kind,
        unread_count: 0,
        last_read_inbox_message_id: MessageId(0),
        last_read_outbox_message_id: MessageId(0),
        main: Some(ListPosition {
            order: 1,
            is_pinned: false,
        }),
        archive: None,
        folder_positions: BTreeMap::new(),
        notification_settings: ChatNotificationSettings::default(),
        last: None,
        sender_actions: Vec::new(),
        draft: None,
        my_member: OwnMember::Unknown,
        is_forum: None,
        photo_file_id: None,
        permissions: None,
        can_be_deleted_for_all_users: false,
        can_be_deleted_only_for_self: false,
        is_marked_as_unread: false,
        is_marked_as_spam: false,
        unread_mention_count: 0,
        unread_reaction_count: 0,
        unread_poll_vote_count: 0,
        can_be_reported: false,
        blocked: false,
        secret_state: None,
        message_auto_delete_time: 0,
        video_chat: None,
    }
}

fn last_msg(
    text: &str,
    icon: Option<&'static str>,
    is_outgoing: bool,
    send_state: MessageSendState,
) -> LastPreview {
    LastPreview {
        text: text.to_string(),
        style: ChatPreviewStyle {
            service: false,
            icon,
            entities: Vec::new(),
        },
        sender: String::new(),
        thumb: None,
        message: ChatLastMessage {
            id: MessageId(100),
            date: 1_790_631_720,
            is_outgoing,
            sender: None,
            send_state,
        },
    }
}

fn input_for<'a>(chat: &'a ChatSummary) -> ChatRowA11yInput<'a> {
    ChatRowA11yInput {
        chat,
        title: &chat.title,
        self_chat: false,
        archived: false,
        is_bot: false,
        online: false,
        identity: None,
        muted: false,
        preview_sender: None,
        forum: None,
        promotion: None,
        date_audio: Some("today at 14:30"),
    }
}

#[test]
fn identity_badge_follows_unigram_priority_fake_scam_premium_verified() {
    let all = VerificationStatus {
        is_verified: true,
        is_scam: true,
        is_fake: true,
        bot_icon: 0,
    };
    assert_eq!(IdentityBadge::resolve(all, true), Some(IdentityBadge::Fake));

    let scam_premium_verified = VerificationStatus {
        is_fake: false,
        ..all
    };
    assert_eq!(
        IdentityBadge::resolve(scam_premium_verified, true),
        Some(IdentityBadge::Scam)
    );

    let premium_verified = VerificationStatus {
        is_scam: false,
        ..scam_premium_verified
    };
    assert_eq!(
        IdentityBadge::resolve(premium_verified, true),
        Some(IdentityBadge::Premium)
    );
    assert_eq!(
        IdentityBadge::resolve(premium_verified, false),
        Some(IdentityBadge::Verified)
    );
    assert_eq!(
        IdentityBadge::resolve(VerificationStatus::default(), false),
        None
    );
}

#[test]
fn group_row_assembles_all_nine_segments_in_unigram_order() {
    let mut chat = base_chat(
        ChatKind::Supergroup {
            supergroup_id: 10,
            is_channel: false,
        },
        "Design Team",
    );
    chat.main = Some(ListPosition {
        order: 10,
        is_pinned: true,
    });
    chat.unread_count = 3;
    chat.unread_mention_count = 1;
    chat.unread_reaction_count = 4;
    chat.last = Some(last_msg(
        "Look at the mockup",
        Some("\u{1F5BC}"),
        false,
        MessageSendState::Sent,
    ));

    let mut input = input_for(&chat);
    input.muted = true;
    input.preview_sender = Some("Alice");

    assert_eq!(
        format_chat_row_label(&input),
        "Group, Design Team, Pinned, 3 new messages, 1 mention, New reaction, Muted, Alice: Photo, Look at the mockup, Received today at 14:30"
    );
}

#[test]
fn media_without_caption_does_not_duplicate_media_label() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(2) }, "Nora");
    chat.last = Some(last_msg(
        "Photo",
        Some("\u{1F5BC}"),
        false,
        MessageSendState::Sent,
    ));
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Nora, Photo, Received today at 14:30"
    );

    chat.last = Some(last_msg(
        "Document",
        Some("\u{1F4CE}"),
        false,
        MessageSendState::Sent,
    ));
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Nora, File, Received today at 14:30"
    );

    chat.last = Some(last_msg(
        "report.pdf",
        Some("\u{1F4CE}"),
        false,
        MessageSendState::Sent,
    ));
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Nora, File, report.pdf, Received today at 14:30"
    );
}

#[test]
fn secret_chat_uses_period_separator_shows_online_and_omits_last_message_preview() {
    let mut chat = base_chat(
        ChatKind::Secret {
            secret_chat_id: 5,
            user_id: UserId(9),
        },
        "Oleg",
    );
    chat.last = Some(last_msg(
        "Top secret launch code",
        None,
        true,
        MessageSendState::Sent,
    ));

    let mut input = input_for(&chat);
    input.online = true;
    input.date_audio = Some("today at 14:25");

    let label = format_chat_row_label(&input);
    assert_eq!(label, "Secret chat. Oleg, Online, Sent today at 14:25");
    assert!(!label.contains("Top secret"));

    // Empty secret chat omits both preview and segment 9 (no "History cleared").
    chat.last = None;
    let empty_input = input_for(&chat);
    assert_eq!(format_chat_row_label(&empty_input), "Secret chat. Oleg");
}

#[test]
fn draft_suppresses_delivery_status_and_date_for_both_incoming_and_outgoing() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(3) }, "Ivan Petrov");
    chat.last = Some(last_msg(
        "Older message",
        None,
        false,
        MessageSendState::Sent,
    ));
    chat.draft = Some(ChatDraft {
        body: DraftBody::Text("Hi,\nlet's call".to_string()),
        reply: None,
        suggested_post: None,
        date: 0,
    });

    let mut input = input_for(&chat);
    input.online = true;
    assert_eq!(
        format_chat_row_label(&input),
        "Ivan Petrov, Online, Draft: Hi, let's call"
    );

    // Reply-only empty draft has no trailing colon and still omits segment 9 for outgoing.
    chat.last = Some(last_msg("Mine", None, true, MessageSendState::Sent));
    chat.draft = Some(ChatDraft {
        body: DraftBody::Text(String::new()),
        reply: Some(DraftReply {
            message_id: MessageId(42),
            quote: None,
            item: crate::composer::ReplyItem::Message,
        }),
        suggested_post: None,
        date: 0,
    });
    let mut input = input_for(&chat);
    input.online = true;
    assert_eq!(
        format_chat_row_label(&input),
        "Ivan Petrov, Online, Draft reply"
    );

    // Reply draft with text.
    chat.draft = Some(ChatDraft {
        body: DraftBody::Text("Sounds good".to_string()),
        reply: Some(DraftReply {
            message_id: MessageId(42),
            quote: None,
            item: crate::composer::ReplyItem::Message,
        }),
        suggested_post: None,
        date: 0,
    });
    let mut input = input_for(&chat);
    input.online = true;
    assert_eq!(
        format_chat_row_label(&input),
        "Ivan Petrov, Online, Draft reply: Sounds good"
    );
}

#[test]
fn saved_messages_uses_localized_title_you_sender_and_omits_identity_online_muted() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(1) }, "Alex");
    chat.last = Some(last_msg("Hello world", None, true, MessageSendState::Sent));

    let mut input = input_for(&chat);
    input.self_chat = true;
    input.online = true;
    input.muted = true;
    input.identity = Some(IdentityBadge::Premium);
    input.date_audio = Some("yesterday at 09:10");

    assert_eq!(
        format_chat_row_label(&input),
        "Saved Messages, You: Hello world, Sent yesterday at 09:10"
    );
}

#[test]
fn bot_channel_and_active_video_chat_and_archive_pinned_flag() {
    let mut bot_chat = base_chat(
        ChatKind::Private {
            user_id: UserId(77),
        },
        "BotFather",
    );
    bot_chat.last = Some(last_msg("Ready", None, false, MessageSendState::Sent));
    let mut bot_input = input_for(&bot_chat);
    bot_input.is_bot = true;
    bot_input.online = true; // bots never announce Online
    bot_input.identity = Some(IdentityBadge::Verified);
    assert_eq!(
        format_chat_row_label(&bot_input),
        "bot, BotFather, Verified, Ready, Received today at 14:30"
    );

    let mut channel = base_chat(
        ChatKind::Supergroup {
            supergroup_id: 22,
            is_channel: true,
        },
        "Quill News",
    );
    channel.archive = Some(ListPosition {
        order: 5,
        is_pinned: true,
    });
    channel.video_chat = Some(VideoChatInfo {
        group_call_id: 99,
        has_participants: true,
        default_participant_id: None,
    });
    channel.is_marked_as_unread = true;
    channel.last = Some(last_msg(
        "Release notes",
        None,
        false,
        MessageSendState::Sent,
    ));

    let mut ch_input = input_for(&channel);
    ch_input.archived = true;
    assert_eq!(
        format_chat_row_label(&ch_input),
        "Channel, Quill News, Video chat active, Pinned, Marked as unread, Release notes, Received today at 14:30"
    );
}

#[test]
fn forum_row_announces_unread_topics_active_topic_without_double_colons_and_empty_states() {
    let mut chat = base_chat(
        ChatKind::Supergroup {
            supergroup_id: 50,
            is_channel: false,
        },
        "Rust Forum",
    );
    chat.is_forum = Some(true);
    chat.unread_count = 12; // forum.unread_topics wins when > 0
    chat.last = Some(last_msg(
        "Cargo clippy passed",
        None,
        false,
        MessageSendState::Sent,
    ));

    let forum = RowForum {
        topics: RowTopicsView::Listed(vec![
            RowTopic {
                id: 1,
                name: "# General".to_string(),
                unread: false,
                icon: 0,
            },
            RowTopic {
                id: 2,
                name: "Releases".to_string(),
                unread: true,
                icon: 0,
            },
        ]),
        unread_topics: 2,
        badge_muted: false,
        jump: Some(2),
    };
    let mut input = input_for(&chat);
    input.forum = Some(&forum);
    input.preview_sender = Some("Dan");

    assert_eq!(
        format_chat_row_label(&input),
        "Forum, Rust Forum, 2 unread topics, Topic Releases, Dan: Cargo clippy passed, Received today at 14:30"
    );

    // General topic strips leading "# " when selected as first topic.
    let general_forum = RowForum {
        jump: None,
        unread_topics: 1,
        ..forum.clone()
    };
    input.forum = Some(&general_forum);
    assert_eq!(
        format_chat_row_label(&input),
        "Forum, Rust Forum, 1 unread topic, Topic General, Dan: Cargo clippy passed, Received today at 14:30"
    );

    // Loading / Failed (no trailing "., ") / Listed([]) states.
    let failed_forum = RowForum {
        topics: RowTopicsView::Failed,
        unread_topics: 0,
        badge_muted: false,
        jump: None,
    };
    chat.unread_count = 0;
    let mut input = input_for(&chat);
    input.forum = Some(&failed_forum);
    assert_eq!(
        format_chat_row_label(&input),
        "Forum, Rust Forum, Could not load the topics, Received today at 14:30"
    );

    let loading_forum = RowForum {
        topics: RowTopicsView::Loading,
        ..failed_forum.clone()
    };
    input.forum = Some(&loading_forum);
    assert_eq!(
        format_chat_row_label(&input),
        "Forum, Rust Forum, Loading topics…, Received today at 14:30"
    );

    let empty_forum = RowForum {
        topics: RowTopicsView::Listed(Vec::new()),
        ..failed_forum
    };
    input.forum = Some(&empty_forum);
    assert_eq!(
        format_chat_row_label(&input),
        "Forum, Rust Forum, No topics, Received today at 14:30"
    );
}

#[test]
fn outgoing_delivery_statuses_and_activity_promotion_empty_chat() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(4) }, "Sam");

    // Sending omits date.
    chat.last = Some(last_msg(
        "On the way",
        None,
        true,
        MessageSendState::Pending,
    ));
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Sam, On the way, Sending"
    );

    // Failed includes comma + date.
    chat.last = Some(last_msg(
        "Retry me",
        None,
        true,
        MessageSendState::Failed { can_retry: true },
    ));
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Sam, Retry me, Failed to send, today at 14:30"
    );

    // Read uses "Read {date}" and falls back to "Seen" when dateless.
    chat.last = Some(last_msg("Done", None, true, MessageSendState::Sent));
    chat.last_read_outbox_message_id = MessageId(100);
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Sam, Done, Read today at 14:30"
    );
    let mut dateless = input_for(&chat);
    dateless.date_audio = None;
    assert_eq!(format_chat_row_label(&dateless), "Sam, Done, Seen");

    // Live activity suppresses segment 9.
    chat.set_sender_action(
        MessageSender::User { user_id: 4 },
        ChatAction::Typing,
        "Sam".to_string(),
    );
    assert_eq!(format_chat_row_label(&input_for(&chat)), "Sam, typing");

    // Promotion announcement wins over activity and suppresses segment 9.
    let promo = RowBadge {
        label: "Proxy sponsor".to_string(),
        preview: Some("Fast MTProto proxy".to_string()),
    };
    let mut promo_input = input_for(&chat);
    promo_input.promotion = Some(&promo);
    assert_eq!(
        format_chat_row_label(&promo_input),
        "Proxy sponsor, Sam, Fast MTProto proxy"
    );

    // Empty non-secret chat announces "History cleared" with no segment 9.
    chat.sender_actions.clear();
    chat.last = None;
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Sam, History cleared"
    );
}

#[test]
fn archive_and_community_row_labels_handle_plurals_and_optional_segments() {
    assert_eq!(format_archive_row_label(0, None), "Archived chats");
    assert_eq!(
        format_archive_row_label(1, None),
        "Archived chats, 1 unread chat"
    );
    assert_eq!(
        format_archive_row_label(3, Some("Work, Friends and 2 more chats")),
        "Archived chats, 3 unread chats, Work, Friends and 2 more chats"
    );

    assert_eq!(
        format_community_row_label(
            "Rustaceans",
            2,
            true,
            Some("General, Announcements"),
            Some("today at 11:00"),
        ),
        "Community, Rustaceans, 2 unread chats, has mentions, General, Announcements, today at 11:00"
    );
    assert_eq!(
        format_community_row_label("Quiet Club", 0, false, Some(""), None),
        "Community, Quiet Club"
    );
}

#[test]
fn outgoing_blank_preview_sender_does_not_fabricate_you() {
    let mut group = base_chat(ChatKind::BasicGroup { basic_group_id: 7 }, "Grp");
    group.last = Some(last_msg("Hi", None, true, MessageSendState::Sent));

    for blank in ["", "   \n\t "] {
        let mut input = input_for(&group);
        input.preview_sender = Some(blank);
        assert_eq!(
            format_chat_row_label(&input),
            "Group, Grp, Hi, Sent today at 14:30"
        );
    }

    let mut named = input_for(&group);
    named.preview_sender = Some("You");
    assert_eq!(
        format_chat_row_label(&named),
        "Group, Grp, You: Hi, Sent today at 14:30"
    );

    // Saved Messages still emits "You: " for non-service outgoing messages
    // even when preview_sender is blank.
    let mut saved = base_chat(ChatKind::Private { user_id: UserId(1) }, "Alex");
    saved.last = Some(last_msg("Note", None, true, MessageSendState::Sent));
    let mut saved_input = input_for(&saved);
    saved_input.self_chat = true;
    saved_input.preview_sender = Some("   ");
    assert_eq!(
        format_chat_row_label(&saved_input),
        "Saved Messages, You: Note, Sent today at 14:30"
    );
}

#[test]
fn unsupported_chat_gate_reason_beats_activity_and_draft() {
    let mut chat = base_chat(ChatKind::Unknown, "FutureChat");
    chat.last = Some(last_msg("Old", None, false, MessageSendState::Sent));
    chat.draft = Some(ChatDraft {
        body: DraftBody::Text("hello".to_string()),
        reply: None,
        suggested_post: None,
        date: 0,
    });
    chat.set_sender_action(
        MessageSender::User { user_id: 9 },
        ChatAction::Typing,
        "X".to_string(),
    );

    let expected = "FutureChat, This conversation type is not supported yet.";
    assert_eq!(format_chat_row_label(&input_for(&chat)), expected);

    // Still beats draft when no live activity is present, and suppresses segment 9.
    chat.sender_actions.clear();
    assert_eq!(format_chat_row_label(&input_for(&chat)), expected);
}

#[test]
fn folder_tab_label_formats_plain_unread_and_muted_counts() {
    use super::format_folder_tab_label;
    use crate::state::FolderBadge;

    assert_eq!(format_folder_tab_label("All", None), "All");
    assert_eq!(
        format_folder_tab_label(
            "All",
            Some(FolderBadge {
                count: 0,
                muted: false
            })
        ),
        "All"
    );
    assert_eq!(
        format_folder_tab_label(
            "Work",
            Some(FolderBadge {
                count: 1,
                muted: false
            })
        ),
        "Work, 1 unread chat"
    );
    assert_eq!(
        format_folder_tab_label(
            "Work",
            Some(FolderBadge {
                count: 3,
                muted: false
            })
        ),
        "Work, 3 unread chats"
    );
    assert_eq!(
        format_folder_tab_label(
            "News",
            Some(FolderBadge {
                count: 2,
                muted: true
            })
        ),
        "News, 2 unread chats, Muted"
    );
    assert_eq!(format_folder_tab_label("  News\nfeed  ", None), "News feed");
    assert_eq!(
        format_folder_tab_label(
            "   ",
            Some(FolderBadge {
                count: 3,
                muted: false
            })
        ),
        "3 unread chats"
    );
}

#[test]
fn story_compact_and_tile_labels_cover_all_states() {
    use super::{
        StoryTileA11yInput, StoryTileUploadView, format_story_compact_label,
        format_story_tile_label,
    };

    assert_eq!(format_story_compact_label(0, 0), "Show stories");
    assert_eq!(format_story_compact_label(3, 0), "Stories, 3");
    assert_eq!(format_story_compact_label(3, 1), "Stories, 3, 1 unseen");
    assert_eq!(format_story_compact_label(4, 2), "Stories, 4, 2 unseen");

    // Own empty placeholder vs own active story.
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "My Story",
            own: true,
            has_active_story: false,
            unread_count: 0,
            has_close_friends: false,
            has_live: false,
            upload: StoryTileUploadView::None,
        }),
        "My Story, add story"
    );
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "My Story",
            own: true,
            has_active_story: true,
            unread_count: 1,
            has_close_friends: true,
            has_live: false,
            upload: StoryTileUploadView::None,
        }),
        "My Story, unseen, Close friends"
    );

    // Peer tile with multiple unseen stories and live flag.
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "Alice",
            own: false,
            has_active_story: true,
            unread_count: 3,
            has_close_friends: false,
            has_live: true,
            upload: StoryTileUploadView::None,
        }),
        "Story from Alice, 3 unseen, Live story"
    );

    // Upload status supersedes unseen count.
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "My Story",
            own: true,
            has_active_story: true,
            unread_count: 2,
            has_close_friends: false,
            has_live: false,
            upload: StoryTileUploadView::Uploading,
        }),
        "My Story, uploading"
    );
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "My Story",
            own: true,
            has_active_story: false,
            unread_count: 0,
            has_close_friends: false,
            has_live: false,
            upload: StoryTileUploadView::Failed,
        }),
        "My Story, add story, Failed"
    );
}
