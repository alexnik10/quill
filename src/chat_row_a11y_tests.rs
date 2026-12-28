use super::*;
use crate::chatlist_style::ChatPreviewStyle;
use crate::ids::{ChatId, MessageId, UserId};
use crate::peer_badge::TitleBadge;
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
        title_badge: None,
        muted: false,
        preview_sender: None,
        caption: None,
        forum: None,
        promotion: None,
        date_audio: Some("today at 14:30"),
    }
}

#[test]
fn title_badge_labels_match_visual_badges_and_omit_non_user_premium() {
    let user_chat = base_chat(ChatKind::Private { user_id: UserId(2) }, "Nora");
    let channel = base_chat(
        ChatKind::Supergroup {
            supergroup_id: 22,
            is_channel: true,
        },
        "Quill News",
    );
    let unknown = base_chat(ChatKind::Unknown, "FutureChat");

    for (badge, expected) in [
        (TitleBadge::Scam, "Nora, Scam, No messages yet"),
        (TitleBadge::Fake, "Nora, Fake, No messages yet"),
        (TitleBadge::Verified, "Nora, Verified, No messages yet"),
        (
            TitleBadge::EmojiStatus(99),
            "Nora, Premium account, No messages yet",
        ),
        (
            TitleBadge::PremiumStar,
            "Nora, Premium account, No messages yet",
        ),
    ] {
        let mut input = input_for(&user_chat);
        input.title_badge = Some(badge);
        assert_eq!(format_chat_row_label(&input), expected);
    }

    // Channel emoji status must not be announced as "Premium account".
    let mut ch_input = input_for(&channel);
    ch_input.title_badge = Some(TitleBadge::EmojiStatus(99));
    assert_eq!(
        format_chat_row_label(&ch_input),
        "Channel, Quill News, No messages yet"
    );
    ch_input.title_badge = Some(TitleBadge::Verified);
    assert_eq!(
        format_chat_row_label(&ch_input),
        "Channel, Quill News, Verified, No messages yet"
    );

    // Unknown kind announces Verified, but not Premium/EmojiStatus.
    let mut unknown_input = input_for(&unknown);
    unknown_input.title_badge = Some(TitleBadge::Verified);
    assert_eq!(
        format_chat_row_label(&unknown_input),
        "FutureChat, Verified, This conversation type is not supported yet."
    );
    for badge in [TitleBadge::EmojiStatus(99), TitleBadge::PremiumStar] {
        unknown_input.title_badge = Some(badge);
        assert_eq!(
            format_chat_row_label(&unknown_input),
            "FutureChat, This conversation type is not supported yet."
        );
    }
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
fn unread_indicator_matches_visual_mention_and_marked_rules() {
    let mut chat = base_chat(ChatKind::BasicGroup { basic_group_id: 3 }, "Team");
    chat.last = Some(last_msg("Ping", None, false, MessageSendState::Sent));

    // Single unread message + mention: @ badge carries it, so no "1 new message".
    chat.unread_count = 1;
    chat.unread_mention_count = 1;
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Group, Team, 1 mention, Ping, Received today at 14:30"
    );

    // Marked as unread + mention: both dot and @ show.
    chat.unread_count = 0;
    chat.is_marked_as_unread = true;
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Group, Team, Marked as unread, 1 mention, Ping, Received today at 14:30"
    );
}

/// The row shows the caption of an album's first picture, not its last
/// message: that is what is spoken, with the word for the picture it is on.
#[test]
fn a_caption_shown_for_the_album_is_the_one_spoken() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(2) }, "Nora");
    chat.last = Some(last_msg(
        "Video",
        Some("\u{1F3AC}"),
        false,
        MessageSendState::Sent,
    ));
    let style = ChatPreviewStyle {
        icon: Some("\u{1F5BC}"),
        ..ChatPreviewStyle::default()
    };
    let caption = ("From the lake".to_string(), style);
    let input = ChatRowA11yInput {
        caption: Some(&caption),
        ..input_for(&chat)
    };
    assert_eq!(
        format_chat_row_label(&input),
        "Nora, Photo, From the lake, Received today at 14:30"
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
fn secret_chat_uses_period_separator_and_includes_last_message_preview() {
    let mut chat = base_chat(
        ChatKind::Secret {
            secret_chat_id: 5,
            user_id: UserId(9),
        },
        "Oleg",
    );
    chat.last = Some(last_msg(
        "Encrypted note",
        None,
        true,
        MessageSendState::Sent,
    ));

    let mut input = input_for(&chat);
    input.date_audio = Some("today at 14:25");

    assert_eq!(
        format_chat_row_label(&input),
        "Secret chat. Oleg, Encrypted note, Sent today at 14:25"
    );

    // Empty secret chat omits both preview and segment 9 (no "No messages yet").
    chat.last = None;
    let empty_input = input_for(&chat);
    assert_eq!(format_chat_row_label(&empty_input), "Secret chat. Oleg");
}

#[test]
fn draft_suppresses_delivery_status_and_date() {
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
fn saved_messages_uses_localized_title_without_you_prefix() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(1) }, "Alex");
    chat.last = Some(last_msg("Hello world", None, true, MessageSendState::Sent));

    let mut input = input_for(&chat);
    input.self_chat = true;
    input.date_audio = Some("yesterday at 09:10");

    assert_eq!(
        format_chat_row_label(&input),
        "Saved Messages, Hello world, Sent yesterday at 09:10"
    );
}

#[test]
fn bot_row_announces_bot_prefix_and_verified_badge() {
    let mut bot_chat = base_chat(
        ChatKind::Private {
            user_id: UserId(77),
        },
        "BotFather",
    );
    bot_chat.last = Some(last_msg("Ready", None, false, MessageSendState::Sent));
    let mut bot_input = input_for(&bot_chat);
    bot_input.is_bot = true;
    bot_input.title_badge = Some(TitleBadge::Verified);
    assert_eq!(
        format_chat_row_label(&bot_input),
        "bot, BotFather, Verified, Ready, Received today at 14:30"
    );
}

#[test]
fn channel_announces_video_chat_archive_pin_and_marked_as_unread() {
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
fn forum_row_announces_unread_topics_and_active_topic() {
    let mut chat = base_chat(
        ChatKind::Supergroup {
            supergroup_id: 50,
            is_channel: false,
        },
        "Rust Forum",
    );
    chat.is_forum = Some(true);
    chat.unread_count = 12; // forum.unread_topics wins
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
    let mut input = input_for(&chat);
    input.preview_sender = Some("Dan");
    let general_forum = RowForum {
        jump: None,
        unread_topics: 1,
        ..forum
    };
    input.forum = Some(&general_forum);
    assert_eq!(
        format_chat_row_label(&input),
        "Forum, Rust Forum, 1 unread topic, Topic General, Dan: Cargo clippy passed, Received today at 14:30"
    );
}

#[test]
fn forum_with_zero_unread_topics_ignores_chat_unread_and_marked_flags() {
    let mut chat = base_chat(
        ChatKind::Supergroup {
            supergroup_id: 51,
            is_channel: false,
        },
        "Quiet Forum",
    );
    chat.is_forum = Some(true);
    chat.unread_count = 5;
    chat.is_marked_as_unread = true;
    chat.last = Some(last_msg("Hi", None, false, MessageSendState::Sent));

    let forum = RowForum {
        topics: RowTopicsView::Listed(vec![RowTopic {
            id: 1,
            name: "General".to_string(),
            unread: false,
            icon: 0,
        }]),
        unread_topics: 0,
        badge_muted: false,
        jump: None,
    };
    let mut input = input_for(&chat);
    input.forum = Some(&forum);
    assert_eq!(
        format_chat_row_label(&input),
        "Forum, Quiet Forum, Topic General, Hi, Received today at 14:30"
    );

    // Private bot chat displayed as a forum follows the same rule.
    let mut bot_forum_chat = base_chat(
        ChatKind::Private {
            user_id: UserId(88),
        },
        "HelperBot",
    );
    bot_forum_chat.unread_count = 5;
    bot_forum_chat.is_marked_as_unread = true;
    bot_forum_chat.last = Some(last_msg("Done", None, false, MessageSendState::Sent));
    let mut bot_input = input_for(&bot_forum_chat);
    bot_input.is_bot = true;
    bot_input.forum = Some(&forum);
    assert_eq!(
        format_chat_row_label(&bot_input),
        "bot, HelperBot, Topic General, Done, Received today at 14:30"
    );
}

#[test]
fn forum_empty_topic_states_keep_last_message_preview_and_omit_redundant_empty_fallback() {
    let mut chat = base_chat(
        ChatKind::Supergroup {
            supergroup_id: 52,
            is_channel: false,
        },
        "Rust Forum",
    );
    chat.is_forum = Some(true);
    chat.last = Some(last_msg(
        "Cargo clippy passed",
        None,
        false,
        MessageSendState::Sent,
    ));

    for (topics, expected_status) in [
        (RowTopicsView::Failed, "Could not load the topics"),
        (RowTopicsView::Loading, "Loading…"),
        (RowTopicsView::Listed(Vec::new()), "No chats"),
    ] {
        let forum = RowForum {
            topics,
            unread_topics: 0,
            badge_muted: false,
            jump: None,
        };
        let mut input = input_for(&chat);
        input.forum = Some(&forum);
        input.preview_sender = Some("Dan");
        assert_eq!(
            format_chat_row_label(&input),
            format!(
                "Forum, Rust Forum, {expected_status}, Dan: Cargo clippy passed, Received today at 14:30"
            )
        );
    }

    // Without a last message, keep just the topic status (no "No messages yet").
    chat.last = None;
    let loading = RowForum {
        topics: RowTopicsView::Loading,
        unread_topics: 0,
        badge_muted: false,
        jump: None,
    };
    let mut input = input_for(&chat);
    input.forum = Some(&loading);
    assert_eq!(format_chat_row_label(&input), "Forum, Rust Forum, Loading…");
}

#[test]
fn outgoing_delivery_statuses_format_sending_failed_and_read() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(4) }, "Sam");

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

    chat.last = Some(last_msg("Done", None, true, MessageSendState::Sent));
    chat.last_read_outbox_message_id = MessageId(100);
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Sam, Done, Read today at 14:30"
    );
    let mut dateless = input_for(&chat);
    dateless.date_audio = None;
    assert_eq!(format_chat_row_label(&dateless), "Sam, Done, Seen");
}

#[test]
fn activity_and_promotion_suppress_status_and_date() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(4) }, "Sam");
    chat.last = Some(last_msg("Done", None, true, MessageSendState::Sent));
    chat.set_sender_action(
        MessageSender::User { user_id: 4 },
        ChatAction::Typing,
        "Sam".to_string(),
    );
    assert_eq!(format_chat_row_label(&input_for(&chat)), "Sam, typing");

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
}

#[test]
fn empty_non_secret_chat_matches_sidebar_line() {
    let mut chat = base_chat(ChatKind::Private { user_id: UserId(4) }, "Sam");
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Sam, No messages yet"
    );

    // Unread count already describes the empty chat; do not append "No messages yet".
    chat.unread_count = 3;
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Sam, 3 new messages"
    );
}

#[test]
fn display_text_filters_controls_tags_and_excess_zalgo_from_labels() {
    let mut chat = base_chat(
        ChatKind::Private { user_id: UserId(5) },
        "Al\u{202A}ice\u{202C}\u{E0001}",
    );
    chat.last = Some(last_msg(
        "He\u{0300}\u{0301}\u{0302}\u{0303}\u{0304}llo",
        None,
        false,
        MessageSendState::Sent,
    ));
    assert_eq!(
        format_chat_row_label(&input_for(&chat)),
        "Alice, He\u{0300}\u{0301}llo, Received today at 14:30"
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
            "General, Announcements",
            Some("today at 11:00"),
        ),
        "Community, Rustaceans, 2 unread chats, has mentions, General, Announcements, today at 11:00"
    );
    assert_eq!(
        format_community_row_label("Quiet Club", 0, false, "", None),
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

    chat.sender_actions.clear();
    assert_eq!(format_chat_row_label(&input_for(&chat)), expected);
}

#[test]
fn clean_forum_topic_name_strips_general_prefix_and_sanitizes() {
    assert_eq!(
        clean_forum_topic_name("# General").as_deref(),
        Some("General")
    );
    assert_eq!(
        clean_forum_topic_name("# \u{202A}Основная\n  тема\u{202C}").as_deref(),
        Some("Основная тема")
    );
    assert_eq!(clean_forum_topic_name("#   \t "), None);
    assert_eq!(clean_forum_topic_name("   "), None);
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
    assert_eq!(
        format_folder_tab_label(
            "News",
            Some(FolderBadge {
                count: 0,
                muted: true
            })
        ),
        "News"
    );
    assert_eq!(
        format_folder_tab_label(
            "News",
            Some(FolderBadge {
                count: -1,
                muted: true
            })
        ),
        "News"
    );
    assert_eq!(
        format_folder_tab_label("  \u{202A}News\nfeed\u{202C}  ", None),
        "News feed"
    );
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

    // Own empty placeholder vs own active story (unseen and viewed).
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
        "Add Story"
    );
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "My Story",
            own: true,
            has_active_story: true,
            unread_count: 0,
            has_close_friends: false,
            has_live: false,
            upload: StoryTileUploadView::None,
        }),
        "My Story"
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

    // Peer tile with viewed story vs multiple unseen stories and live flag.
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "Alice",
            own: false,
            has_active_story: true,
            unread_count: 0,
            has_close_friends: false,
            has_live: false,
            upload: StoryTileUploadView::None,
        }),
        "Alice"
    );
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
        "Alice, 3 unseen, Live story"
    );

    // Blank / control-only peer title falls back cleanly without a trailing space.
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: " \u{202A}\u{202C} ",
            own: false,
            has_active_story: true,
            unread_count: 1,
            has_close_friends: false,
            has_live: false,
            upload: StoryTileUploadView::None,
        }),
        "Stories, unseen"
    );

    // Upload status supersedes unseen count and uses "My Story" even before a
    // first story finishes posting.
    assert_eq!(
        format_story_tile_label(&StoryTileA11yInput {
            title: "My Story",
            own: true,
            has_active_story: false,
            unread_count: 0,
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
        "My Story, Failed"
    );
}

#[test]
fn search_top_label_formats_saved_online_unread_marked_and_muted() {
    assert_eq!(
        format_search_top_label(&SearchTopA11yInput {
            title: "Ada Lovelace",
            self_chat: false,
            online: true,
            unread_count: 3,
            marked_unread: false,
            muted: true,
        }),
        "Ada Lovelace, Online, 3 new messages, Muted"
    );
    assert_eq!(
        format_search_top_label(&SearchTopA11yInput {
            title: "Bob Smith",
            self_chat: false,
            online: false,
            unread_count: 1,
            marked_unread: true,
            muted: false,
        }),
        "Bob Smith, 1 new message"
    );
    assert_eq!(
        format_search_top_label(&SearchTopA11yInput {
            title: "Carol",
            self_chat: false,
            online: false,
            unread_count: 0,
            marked_unread: true,
            muted: true,
        }),
        "Carol, Marked as unread, Muted"
    );
    assert_eq!(
        format_search_top_label(&SearchTopA11yInput {
            title: "Dana Lee",
            self_chat: false,
            online: false,
            unread_count: 0,
            marked_unread: false,
            muted: true,
        }),
        "Dana Lee, Muted"
    );
    // Saved Messages omits online presence and muted state and uses localized name.
    assert_eq!(
        format_search_top_label(&SearchTopA11yInput {
            title: "Alice Park",
            self_chat: true,
            online: true,
            unread_count: 0,
            marked_unread: false,
            muted: true,
        }),
        "Saved Messages"
    );
}

#[test]
fn search_chat_label_handles_kinds_badges_drafts_secret_previews_and_uncreated_saved() {
    let channel_kind = ChatKind::Supergroup {
        supergroup_id: 1,
        is_channel: true,
    };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&channel_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Quill News",
            self_chat: false,
            is_bot: false,
            title_badge: Some(TitleBadge::Verified),
            draft: None,
            preview: "Release 1.0",
        }),
        "Channel, Quill News, Verified, Release 1.0"
    );

    // On the Channels search tab, the redundant `"Channel"` prefix is omitted.
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&channel_kind),
            kind_prefix: SearchChatKindPrefix::OmitChannel,
            is_forum: false,
            title: "Quill News",
            self_chat: false,
            is_bot: false,
            title_badge: Some(TitleBadge::Verified),
            draft: None,
            preview: "Release 1.0",
        }),
        "Quill News, Verified, Release 1.0"
    );

    let forum_kind = ChatKind::Supergroup {
        supergroup_id: 2,
        is_channel: false,
    };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&forum_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: true,
            title: "Rust Guild",
            self_chat: false,
            is_bot: false,
            title_badge: None,
            draft: None,
            preview: "Welcome",
        }),
        "Forum, Rust Guild, Welcome"
    );

    let bot_kind = ChatKind::Private { user_id: UserId(7) };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&bot_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "HelperBot",
            self_chat: false,
            is_bot: true,
            title_badge: Some(TitleBadge::Fake),
            draft: None,
            preview: "/start",
        }),
        "bot, HelperBot, Fake, /start"
    );

    // Secret chats include their preview line (matching visual rows and the
    // regular chat list) and use a period separator after "Secret chat.".
    let secret_kind = ChatKind::Secret {
        secret_chat_id: 42,
        user_id: UserId(8),
    };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&secret_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Eve",
            self_chat: false,
            is_bot: false,
            title_badge: Some(TitleBadge::PremiumStar),
            draft: None,
            preview: "Top secret text",
        }),
        "Secret chat. Eve, Premium account, Top secret text"
    );

    // Empty secret chats omit the redundant `"Secret chat"` fallback preview.
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&secret_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Eve",
            self_chat: false,
            is_bot: false,
            title_badge: None,
            draft: None,
            preview: "Secret chat",
        }),
        "Secret chat. Eve"
    );

    // Drafts follow the same format_chat_row_label rules as the regular chat list.
    let plain_draft = DraftPreview {
        text: "meet at 6".into(),
        reply: false,
    };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&secret_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Eve",
            self_chat: false,
            is_bot: false,
            title_badge: None,
            draft: Some(&plain_draft),
            preview: "Draft: meet at 6",
        }),
        "Secret chat. Eve, Draft: meet at 6"
    );

    let reply_draft = DraftPreview {
        text: "ok".into(),
        reply: true,
    };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&bot_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Alice",
            self_chat: false,
            is_bot: false,
            title_badge: None,
            draft: Some(&reply_draft),
            preview: "Draft: ok",
        }),
        "Alice, Draft reply: ok"
    );

    let empty_plain_draft = DraftPreview {
        text: String::new(),
        reply: false,
    };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&bot_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Alice",
            self_chat: false,
            is_bot: false,
            title_badge: None,
            draft: Some(&empty_plain_draft),
            preview: "Draft:",
        }),
        "Alice, Draft"
    );

    let empty_reply_draft = DraftPreview {
        text: String::new(),
        reply: true,
    };
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: Some(&bot_kind),
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Alice",
            self_chat: false,
            is_bot: false,
            title_badge: None,
            draft: Some(&empty_reply_draft),
            preview: "Draft:",
        }),
        "Alice, Draft reply"
    );

    // Uncreated Saved Messages (`kind: None`, `saved: true`) omits title badge.
    assert_eq!(
        format_search_chat_label(&SearchChatA11yInput {
            kind: None,
            kind_prefix: SearchChatKindPrefix::Include,
            is_forum: false,
            title: "Alice Park",
            self_chat: true,
            is_bot: false,
            title_badge: Some(TitleBadge::PremiumStar),
            draft: None,
            preview: "",
        }),
        "Saved Messages"
    );
}

#[test]
fn search_message_and_media_labels_include_readable_dates_and_saved_name() {
    assert_eq!(
        format_search_message_label("Design Team", false, "Ship\nMonday", Some("today at 14:30")),
        "Design Team, Ship Monday, today at 14:30"
    );
    assert_eq!(
        format_search_message_label("Alice Park", true, "Bookmark note", None),
        "Saved Messages, Bookmark note"
    );
    assert_eq!(
        format_search_media_label(
            SearchMediaRowKind::File,
            "Quarterly.pdf",
            "Work",
            false,
            Some("yesterday at 09:15")
        ),
        "File, Quarterly.pdf, Work, yesterday at 09:15"
    );
    assert_eq!(
        format_search_media_label(
            SearchMediaRowKind::Photo,
            "At the beach",
            "Alice",
            false,
            None
        ),
        "Photo, At the beach, Alice"
    );
    assert_eq!(
        format_search_media_label(SearchMediaRowKind::Photo, "Photo", "Alice Park", true, None),
        "Photo, Saved Messages"
    );
    assert_eq!(
        format_search_media_label(SearchMediaRowKind::Video, "clip.mp4", "Bob", false, None),
        "Video, clip.mp4, Bob"
    );
    assert_eq!(
        format_search_media_label(
            SearchMediaRowKind::Audio,
            "Artist — Track",
            "Music",
            false,
            None
        ),
        "Audio file, Artist — Track, Music"
    );
    assert_eq!(
        format_search_media_label(
            SearchMediaRowKind::Voice,
            "Voice message",
            "Bob",
            false,
            None
        ),
        "Voice message, Bob"
    );
    assert_eq!(
        format_search_media_label(SearchMediaRowKind::Voice, "Quick note", "Bob", false, None),
        "Voice message, Quick note, Bob"
    );
    assert_eq!(
        format_search_media_label(SearchMediaRowKind::Gif, "funny", "Group", false, None),
        "GIF, funny, Group"
    );
    assert_eq!(
        format_search_media_label(
            SearchMediaRowKind::Link,
            "https://example.com",
            "Work",
            false,
            Some("today at 10:00")
        ),
        "https://example.com, Work, today at 10:00"
    );
}

#[test]
fn search_app_and_story_labels_use_flat_comma_parts() {
    assert_eq!(
        format_search_app_label("Wallet", "Open now"),
        "Wallet, Open now"
    );
    assert_eq!(
        format_search_app_label("Weather\nBot", "  @weatherbot  "),
        "Weather Bot, @weatherbot"
    );
    assert_eq!(format_search_app_label("Tool", "   "), "Tool");
    assert_eq!(
        format_search_story_label("Ada Lovelace", Some("today at 14:30")),
        "Ada Lovelace, today at 14:30"
    );
    assert_eq!(
        format_search_story_label("Ada Lovelace", None),
        "Ada Lovelace"
    );
}
