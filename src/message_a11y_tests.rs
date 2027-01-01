use super::{
    ChatA11yKind, ForwardA11y, MediaItemA11y, MessageA11yContext, ReplyA11yView, TextTransform,
    TranscriptA11yView, album_accessibility_name, album_tile_a11y_label, format_duration_text,
    link_preview_a11y_label, media_spoiler_a11y_label, message_accessibility_name,
};
use crate::ids::{ChatId, FileId, MessageId};
use crate::media_spoiler::media_key;
use crate::rich::{RichBlock, RichListItem};
use crate::state::{DownloadStatusView, HistoryMessage, OutboxReceiptView, SendState};
use crate::telegram::envelope::{
    AnimationContent, AudioContent, DocumentContent, LinkPreview, LinkPreviewKind, MessageContent,
    MessageForwardInfo, MessageInteractionInfo, MessageOrigin, MessageReaction, MessageReactions,
    PhotoContent, PhotoSizeView, ReactionType, RichMessageContent, SpeechRecognition, TextContent,
    Thumb, VideoContent, VideoNoteContent, VoiceNoteContent,
};
use crate::text::{
    Revealed, TextEntity, TextEntityKind, fact_check_run_scope, rich_part_first_run,
};

fn text_content(
    text: &str,
    entities: Vec<TextEntity>,
    link_preview: Option<LinkPreview>,
) -> TextContent {
    TextContent {
        text: text.into(),
        entities,
        animated: None,
        link_preview,
        link_preview_options: None,
    }
}

fn message(content: MessageContent, outgoing: bool) -> HistoryMessage {
    crate::lang::isolate_thread();
    HistoryMessage {
        sender: None,
        id: MessageId(10),
        chat_id: ChatId(1),
        is_outgoing: outgoing,
        date: 0,
        content,
        send: SendState::Delivered,
        reply_to: None,
        forward_info: None,
        extras: Default::default(),
        interaction_info: None,
        is_pinned: false,
        media_album_id: 0,
        reply_markup: None,
        self_destruct: None,
        auto_delete: None,
        author_signature: None,
        ephemeral: None,
    }
}

fn entity(start: usize, end: usize, kind: TextEntityKind) -> TextEntity {
    TextEntity {
        utf8_start: start,
        utf8_end: end,
        kind,
    }
}

fn idle_files(_: FileId) -> (DownloadStatusView, Option<i64>) {
    (DownloadStatusView::Idle, None)
}

fn done_files(_: FileId) -> (DownloadStatusView, Option<i64>) {
    (DownloadStatusView::Done, None)
}

fn photo_content(caption: &str, spoiler: bool, secret: bool) -> PhotoContent {
    PhotoContent {
        caption: caption.into(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        sizes: vec![
            PhotoSizeView {
                type_name: "m".into(),
                width: 320,
                height: 240,
                file_id: FileId(1),
            },
            PhotoSizeView {
                type_name: "x".into(),
                width: 1280,
                height: 960,
                file_id: FileId(2),
            },
        ],
        is_secret: secret,
        has_spoiler: spoiler,
        has_stickers: false,
        minithumbnail: None,
    }
}

#[test]
fn an_incoming_text_reads_sender_headers_text_status_and_reactions() {
    let mut msg = message(
        MessageContent::Text(text_content(
            "Hello there",
            Vec::new(),
            Some(LinkPreview {
                url: "https://example.com".into(),
                display_url: "example.com".into(),
                site_name: "Example".into(),
                title: "Ignored Preview".into(),
                description: "Not in ListItem".into(),
                show_large_media: false,
                has_large_media: false,
                show_media_above_description: false,
                show_above_text: false,
                instant_view_version: 0,
                photo: None,
                kind: LinkPreviewKind::Plain,
                view_button: None,
            }),
        )),
        false,
    );
    msg.extras.edit_date = 5;
    msg.is_pinned = true;
    msg.interaction_info = Some(MessageInteractionInfo {
        reactions: Some(MessageReactions {
            reactions: vec![
                MessageReaction {
                    reaction_type: ReactionType::emoji("👍"),
                    total_count: 2,
                    is_chosen: false,
                    recent_senders: Vec::new(),
                },
                MessageReaction {
                    reaction_type: ReactionType::emoji("❤"),
                    total_count: 1,
                    is_chosen: false,
                    recent_senders: Vec::new(),
                },
                MessageReaction {
                    reaction_type: ReactionType::Paid,
                    total_count: 9,
                    is_chosen: false,
                    recent_senders: Vec::new(),
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    });
    let context = MessageA11yContext {
        sender_name: Some("Ada".into()),
        reply: Some(ReplyA11yView::Message(Some("Grace".into()))),
        forward: Some(ForwardA11y {
            name: "News (Bob)".into(),
            imported: false,
            lift_as_sender: false,
        }),
        // via_bot_label already prepends "@": must never produce "via @@gif".
        via_bot: Some("@gif".into()),
        time: Some("14:05".into()),
        reply_count: Some(3),
        ..Default::default()
    };
    let name = message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files);
    assert_eq!(
        name,
        "Ada\nvia @gif\nReply to Grace\nForwarded from News (Bob)\nHello there\nPinned\n\
         Received edited at 14:05 3 replies\nReactions: 👍 2, ❤"
    );
    assert!(!name.contains("Ignored Preview"));
    assert!(!name.contains("@@"));
}

#[test]
fn via_bot_normalizes_missing_at_sign_and_works_without_sender_name() {
    let msg = message(MessageContent::Text(TextContent::plain("Hi")), true);
    let context = MessageA11yContext {
        receipt: OutboxReceiptView::Read,
        via_bot: Some("wiki".into()),
        ..Default::default()
    };
    assert_eq!(
        message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files),
        "via @wiki\nHi\nSent Seen"
    );
}

#[test]
fn outgoing_messages_omit_me_and_place_status_in_stage2_positions() {
    let mut msg = message(MessageContent::Text(TextContent::plain("Hi")), true);
    let mut context = MessageA11yContext {
        receipt: OutboxReceiptView::Read,
        time: Some("14:05".into()),
        ..Default::default()
    };
    // Delivered + read: empty start, Seen at end.
    assert_eq!(
        message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files),
        "Hi\nSent at 14:05 Seen"
    );

    // Delivered + unread: Not seen at start, Sent at end.
    context.receipt = OutboxReceiptView::Sent;
    assert_eq!(
        message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files),
        "Not seen\nHi\nSent at 14:05"
    );

    // Sending: Sending at start, status tail omits Sent/Sending while keeping time.
    msg.send = SendState::Unconfirmed;
    assert_eq!(
        message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files),
        "Sending\nHi\nat 14:05"
    );

    // Failed + no time: Failed at start, empty status tail omitted.
    msg.send = SendState::Failed { can_retry: true };
    context.time = None;
    assert_eq!(
        message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files),
        "Failed\nHi"
    );
}

#[test]
fn channel_posts_omit_channel_name_and_seen_while_keeping_own_sending_status() {
    let mut msg = message(MessageContent::Text(TextContent::plain("Update")), true);
    msg.send = SendState::Unconfirmed;
    msg.author_signature = Some("Admin".into());
    msg.interaction_info = Some(MessageInteractionInfo {
        view_count: 120,
        ..Default::default()
    });
    let context = MessageA11yContext {
        chat_kind: ChatA11yKind::Channel,
        sender_name: Some("Channel Title".into()),
        receipt: OutboxReceiptView::Sent,
        time: Some("09:00".into()),
        ..Default::default()
    };
    // OwnPost::Incoming may set chrome.outgoing = false, but message.is_outgoing is true.
    assert_eq!(
        message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files),
        "Sending\nUpdate\nat 09:00 120 Views Admin"
    );

    // Delivered post in channel never says Seen or Not seen, and forwarded post hides author_signature.
    msg.send = SendState::Delivered;
    msg.forward_info = Some(MessageForwardInfo {
        origin: MessageOrigin::HiddenUser {
            sender_name: "Orig".into(),
        },
        date: 100,
        source: None,
        psa_type: String::new(),
    });
    let forwarded_ctx = MessageA11yContext {
        forward: Some(ForwardA11y {
            name: "Orig".into(),
            imported: false,
            lift_as_sender: false,
        }),
        ..context
    };
    let spoken =
        message_accessibility_name(&msg, &forwarded_ctx, &Revealed::default(), &idle_files);
    assert_eq!(
        spoken,
        "Forwarded from Orig\nUpdate\nSent at 09:00 120 Views"
    );
    assert!(!spoken.contains("Channel Title"));
    assert!(!spoken.contains("Admin"));
}

#[test]
fn saved_messages_lifts_origin_without_duplicate_and_preserves_sending_and_imported() {
    let mut msg = message(MessageContent::Text(TextContent::plain("Bookmark")), true);
    msg.send = SendState::Unconfirmed;
    let context = MessageA11yContext {
        chat_kind: ChatA11yKind::SavedMessages,
        receipt: OutboxReceiptView::Sent,
        forward: Some(ForwardA11y {
            name: "Tech Channel (Alice)".into(),
            imported: true,
            lift_as_sender: true,
        }),
        time: Some("10:15".into()),
        ..Default::default()
    };
    let spoken = message_accessibility_name(&msg, &context, &Revealed::default(), &idle_files);
    assert_eq!(
        spoken,
        "Sending\nTech Channel (Alice), imported\nBookmark\nat 10:15"
    );
    assert!(!spoken.contains("Forwarded from"));
    assert!(!spoken.contains("Not seen"));

    // Inside a Saved Messages sublist (`lift_as_sender == false`), forward stays in headers.
    msg.send = SendState::Delivered;
    let sublist_ctx = MessageA11yContext {
        forward: Some(ForwardA11y {
            name: "Tech Channel (Alice)".into(),
            imported: true,
            lift_as_sender: false,
        }),
        ..context
    };
    assert_eq!(
        message_accessibility_name(&msg, &sublist_ctx, &Revealed::default(), &idle_files),
        "Forwarded from Tech Channel (Alice), imported\nBookmark\nSent at 10:15"
    );
}

#[test]
fn short_reply_headers_cover_all_variants() {
    let msg = message(MessageContent::Text(TextContent::plain("Ok")), false);
    let check = |reply: ReplyA11yView, expected: &str| {
        let ctx = MessageA11yContext {
            reply: Some(reply),
            ..Default::default()
        };
        assert_eq!(
            message_accessibility_name(&msg, &ctx, &Revealed::default(), &idle_files),
            format!("{expected}\nOk\nReceived")
        );
    };
    check(
        ReplyA11yView::Message(Some("Ada › Design".into())),
        "Reply to Ada › Design",
    );
    check(ReplyA11yView::Message(None), "Reply");
    check(
        ReplyA11yView::Story(Some("Ada".into())),
        "Reply to story from Ada",
    );
    check(ReplyA11yView::Story(None), "Reply to story");
    check(ReplyA11yView::Deleted, "Reply to deleted message");
    check(ReplyA11yView::Loading, "Reply");
}

#[test]
fn formatted_text_handles_links_spoilers_quotes_and_code_blocks() {
    // [click ||secret||](url) must not leak secret; [click **here**](url) must not double-read.
    let body = "See click secret and click here and @durov and `code`";
    let link1_start = body.find("click secret").unwrap();
    let link1_end = link1_start + "click secret".len();
    let secret_start = body.find("secret").unwrap();
    let secret_end = secret_start + "secret".len();
    let link2_start = body.find("click here").unwrap();
    let link2_end = link2_start + "click here".len();
    let here_start = body.find("here").unwrap();
    let here_end = here_start + "here".len();
    let mention_start = body.find("@durov").unwrap();
    let mention_end = mention_start + "@durov".len();
    let code_start = body.find("`code`").unwrap();
    let code_end = code_start + "`code`".len();

    let msg = message(
        MessageContent::Text(text_content(
            body,
            vec![
                entity(
                    link1_start,
                    link1_end,
                    TextEntityKind::TextUrl {
                        url: "https://example.com/1".into(),
                    },
                ),
                entity(secret_start, secret_end, TextEntityKind::Spoiler),
                entity(
                    link2_start,
                    link2_end,
                    TextEntityKind::TextUrl {
                        url: "https://example.com/2".into(),
                    },
                ),
                entity(here_start, here_end, TextEntityKind::Bold),
                entity(mention_start, mention_end, TextEntityKind::Mention),
                entity(code_start, code_end, TextEntityKind::Code),
            ],
            None,
        )),
        false,
    );

    let mut revealed = Revealed::default();
    let hidden =
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files);
    assert_eq!(
        hidden,
        "See Link click Spoiler and Link click here and @durov and `code`\nReceived"
    );
    assert!(!hidden.contains("secret"));
    assert!(!hidden.contains("Hidden media"));

    // Reveal the spoiler run (run 0: "See ", run 1: "click ", run 2: "secret").
    revealed.reveal_spoiler((1, 10, 2, false));
    let shown =
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files);
    assert_eq!(
        shown,
        "See Link click secret and Link click here and @durov and `code`\nReceived"
    );
}

#[test]
fn block_quotes_and_code_blocks_follow_reveal_and_collapse_state() {
    let text = "line1\nline2\nline3\nline4\nfn main() {}\nsecret code";
    let quote_end = "line1\nline2\nline3\nline4".len();
    let code1_start = quote_end + 1;
    let code1_end = code1_start + "fn main() {}".len();
    let code2_start = code1_end + 1;
    let code2_end = text.len();
    let msg = message(
        MessageContent::Text(text_content(
            text,
            vec![
                entity(0, quote_end, TextEntityKind::ExpandableBlockQuote),
                entity(
                    code1_start,
                    code1_end,
                    TextEntityKind::PreCode {
                        language: "rust".into(),
                    },
                ),
                entity(code2_start, code2_end, TextEntityKind::Pre),
                entity(code2_start, code2_end, TextEntityKind::Spoiler),
            ],
            None,
        )),
        false,
    );

    let mut revealed = Revealed::default();
    let collapsed =
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files);
    assert_eq!(
        collapsed,
        "Block quote, collapsed\nline1\nline2\nline3\nOut of block quote\n\
         Code, rust\nfn main() {}\nOut of code\nSpoiler\nReceived"
    );
    assert!(!collapsed.contains("line4"));
    assert!(!collapsed.contains("secret code"));

    // Expand quote (run 0) and reveal hidden pre block (run 4: 0=quote, 1=\n, 2=pre1, 3=\n, 4=pre2).
    revealed.toggle_quote((1, 10, 0, false));
    revealed.reveal_spoiler((1, 10, 4, false));
    let expanded =
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files);
    assert_eq!(
        expanded,
        "Block quote\nline1\nline2\nline3\nline4\nOut of block quote\n\
         Code, rust\nfn main() {}\nOut of code\nCode\nsecret code\nOut of code\nReceived"
    );
}

#[test]
fn rich_message_reads_headings_lists_tables_media_collapsible_and_partial_flag() {
    let rich = RichMessageContent {
        blocks: vec![
            RichBlock::Heading {
                level: 2,
                text: "Release Notes".into(),
                entities: Vec::new(),
            },
            RichBlock::Paragraph {
                text: "Secret".into(),
                entities: vec![entity(0, 6, TextEntityKind::Spoiler)],
                buttons: Vec::new(),
            },
            RichBlock::List {
                ordered: true,
                items: vec![
                    RichListItem {
                        label: String::new(),
                        text: "First".into(),
                        entities: Vec::new(),
                        checked: None,
                    },
                    RichListItem {
                        label: String::new(),
                        text: "Ship".into(),
                        entities: Vec::new(),
                        checked: Some(true),
                    },
                    RichListItem {
                        label: String::new(),
                        text: "Verify".into(),
                        entities: Vec::new(),
                        checked: Some(false),
                    },
                ],
            },
            RichBlock::Table {
                rows: vec![
                    vec!["Key".into(), "Value".into()],
                    vec!["Line A\r\n  Line B".into(), " \n ".into(), "1".into()],
                ],
            },
            RichBlock::Collapsible {
                header: "Details".into(),
                header_entities: Vec::new(),
                body: "Inside".into(),
                body_entities: Vec::new(),
                open: false,
            },
            RichBlock::Document {
                file_name: "spec.pdf".into(),
                caption: "Draft".into(),
                local_path: None,
            },
            RichBlock::Photo {
                caption: "Chart".into(),
                local_path: None,
            },
            RichBlock::Video {
                caption: String::new(),
                local_path: None,
            },
            RichBlock::Divider,
            RichBlock::Empty,
        ],
        is_full: false,
        quote_texts: Vec::new().into(),
    };
    let msg = message(MessageContent::RichMessage(rich), false);
    let mut revealed = Revealed::default();
    let spoken =
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files);
    assert_eq!(
        spoken,
        "Heading level 2, Release Notes\nSpoiler\n\
         List with 3 items\n1. First\nChecked, Ship\nNot checked, Verify\nOut of list\n\
         Table with 2 rows and 3 columns\nKey | Value\nLine A Line B | 1\nOut of table\n\
         Details\nInside\nFile: spec.pdf, Draft\nPhoto: Chart\nVideo\nNot fully loaded\nReceived"
    );

    // Revealing block 1, part 0, run 0 unveils "Secret".
    revealed.reveal_spoiler((1, 10, rich_part_first_run(1, 0) as u64, false));
    let unveiled =
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files);
    assert!(unveiled.contains("\nSecret\n"));
}

#[test]
fn files_and_photos_omit_done_and_dimensions_and_show_non_done_statuses() {
    let doc = DocumentContent {
        thumbnail: None,
        minithumbnail: None,
        size: 0,
        file_name: "report.pdf".into(),
        mime_type: "application/pdf".into(),
        caption: "Q3".into(),
        caption_entities: Vec::new(),
        file_id: FileId(7),
    };
    let msg = message(MessageContent::Document(doc), false);
    let downloaded = |id: FileId| {
        if id == FileId(7) {
            (DownloadStatusView::Done, Some(3 * 1024 * 1024 / 2))
        } else {
            (DownloadStatusView::Idle, None)
        }
    };
    assert_eq!(
        message_accessibility_name(
            &msg,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &downloaded
        ),
        "File, report.pdf, 1.5 MB\nQ3\nReceived"
    );
    assert_eq!(
        message_accessibility_name(
            &msg,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &|_| (DownloadStatusView::Paused, None)
        ),
        "File, Download paused, report.pdf\nQ3\nReceived"
    );
    assert_eq!(
        message_accessibility_name(
            &msg,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &|_| (DownloadStatusView::Failed, None)
        ),
        "File, Download failed, report.pdf\nQ3\nReceived"
    );

    // Photo: Done if ANY size is downloaded; no width×height; spoiler uses media_key.
    let photo_msg = message(
        MessageContent::Photo(photo_content("Sunset", true, true)),
        false,
    );
    let thumb_only_done = |id: FileId| {
        if id == FileId(1) {
            (DownloadStatusView::Done, None)
        } else {
            (DownloadStatusView::Idle, None)
        }
    };
    let mut revealed = Revealed::default();
    let covered = message_accessibility_name(
        &photo_msg,
        &MessageA11yContext::default(),
        &revealed,
        &thumb_only_done,
    );
    assert_eq!(covered, "Photo, View once, Hidden media\nSunset\nReceived");
    assert!(!covered.contains("1280"));
    assert!(!covered.contains("Not downloaded"));

    // No size downloaded -> reports open_file_id() status.
    let remote = message_accessibility_name(
        &photo_msg,
        &MessageA11yContext::default(),
        &revealed,
        &idle_files,
    );
    assert_eq!(
        remote,
        "Photo, View once, Hidden media, Not downloaded\nSunset\nReceived"
    );

    // Revealing media spoiler removes "Hidden media".
    revealed.reveal_spoiler(media_key(photo_msg.chat_id, photo_msg.id));
    let uncovered = message_accessibility_name(
        &photo_msg,
        &MessageA11yContext::default(),
        &revealed,
        &thumb_only_done,
    );
    assert_eq!(uncovered, "Photo, View once\nSunset\nReceived");

    // Secret photo with empty sizes omits download status.
    let mut secret_empty = photo_content("", false, true);
    secret_empty.sizes.clear();
    let secret_msg = message(MessageContent::Photo(secret_empty), false);
    assert_eq!(
        message_accessibility_name(
            &secret_msg,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &idle_files
        ),
        "Photo, View once\nReceived"
    );
}

#[test]
fn voice_and_video_notes_report_not_played_both_directions_and_transcripts() {
    let voice = VoiceNoteContent {
        duration: 12,
        waveform: Vec::new(),
        mime_type: "audio/ogg".into(),
        caption: String::new(),
        caption_entities: Vec::new(),
        is_listened: false,
        file_id: FileId(5),
        transcription: Some(SpeechRecognition::Text {
            text: "raw transcript".into(),
        }),
    };
    // Outgoing unplayed voice note STILL reads "Not played".
    let mut out_voice = message(MessageContent::VoiceNote(voice), true);
    let ctx = MessageA11yContext {
        receipt: OutboxReceiptView::Read,
        ..Default::default()
    };
    assert_eq!(
        message_accessibility_name(&out_voice, &ctx, &Revealed::default(), &done_files),
        "Voice message, Not played, 00:12\nTranscript: raw transcript\nSent Seen"
    );

    // Cleaned transcript with a link entity runs through formatted parser.
    let cleaned_ctx = MessageA11yContext {
        transcript: TranscriptA11yView::Cleaned {
            text: "Visit docs".into(),
            entities: vec![entity(
                6,
                10,
                TextEntityKind::TextUrl {
                    url: "https://example.com".into(),
                },
            )],
        },
        ..ctx.clone()
    };
    assert_eq!(
        message_accessibility_name(&out_voice, &cleaned_ctx, &Revealed::default(), &done_files),
        "Voice message, Not played, 00:12\nTranscript: Visit Link docs\nSent Seen"
    );

    // Closed transcript hides Text transcription.
    let closed_ctx = MessageA11yContext {
        transcript: TranscriptA11yView::Closed,
        ..ctx.clone()
    };
    assert_eq!(
        message_accessibility_name(&out_voice, &closed_ctx, &Revealed::default(), &done_files),
        "Voice message, Not played, 00:12\nSent Seen"
    );

    // Played voice note omits "Played"; Pending and Error transcripts work.
    if let MessageContent::VoiceNote(ref mut note) = out_voice.content {
        note.is_listened = true;
        note.transcription = Some(SpeechRecognition::Pending {
            partial_text: String::new(),
        });
    }
    assert_eq!(
        message_accessibility_name(&out_voice, &ctx, &Revealed::default(), &done_files),
        "Voice message, 00:12\nTranscribing…\nSent Seen"
    );
    if let MessageContent::VoiceNote(ref mut note) = out_voice.content {
        note.transcription = Some(SpeechRecognition::Error {
            message: "limit".into(),
        });
    }
    assert_eq!(
        message_accessibility_name(&out_voice, &ctx, &Revealed::default(), &done_files),
        "Voice message, 00:12\nTranscription failed: limit\nSent Seen"
    );

    // VideoNote: View once + Not played.
    let vn = VideoNoteContent {
        duration: 8,
        transcription: None,
        waveform: Vec::new(),
        length: 240,
        is_viewed: false,
        is_secret: true,
        file_id: FileId(9),
        thumb_file_id: None,
        thumb_width: 0,
        thumb_height: 0,
    };
    let vn_msg = message(MessageContent::VideoNote(vn), false);
    let sized_done = |_: FileId| (DownloadStatusView::Done, Some(2 * 1024 * 1024));
    assert_eq!(
        message_accessibility_name(
            &vn_msg,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &sized_done
        ),
        "Video message, View once, Not played, 00:08\nReceived"
    );
}

#[test]
fn video_and_animation_omit_dimensions_and_honor_media_spoilers() {
    let video = VideoContent {
        duration: 9,
        width: 1920,
        height: 1080,
        file_name: "clip.mp4".into(),
        mime_type: "video/mp4".into(),
        caption: String::new(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        has_spoiler: true,
        is_secret: false,
        start_timestamp: 0,
        supports_streaming: true,
        has_stickers: false,
        file_id: FileId(4),
        thumb: Thumb::of(None, 0, 0, true),
        minithumbnail: None,
        alternatives: Vec::new(),
    };
    let vmsg = message(MessageContent::Video(video), false);
    let sized_done = |_: FileId| (DownloadStatusView::Done, Some(5 * 1024 * 1024));
    let spoken = message_accessibility_name(
        &vmsg,
        &MessageA11yContext::default(),
        &Revealed::default(),
        &sized_done,
    );
    assert_eq!(spoken, "Video, Hidden media, 00:09\nReceived");
    assert!(!spoken.contains("1920"));
    assert!(!spoken.contains("clip.mp4"));
    assert!(!spoken.contains("MB"));

    let anim = AnimationContent {
        duration: 2,
        width: 320,
        height: 240,
        file_name: "cat.mp4".into(),
        mime_type: "video/mp4".into(),
        caption: String::new(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        has_spoiler: true,
        is_secret: true,
        file_id: FileId(8),
        thumb: Thumb::of(None, 0, 0, true),
        minithumbnail: None,
    };
    let amsg = message(MessageContent::Animation(anim), false);
    assert_eq!(
        message_accessibility_name(
            &amsg,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &sized_done
        ),
        "GIF, View once, Hidden media, 00:02\nReceived"
    );

    let sticker = crate::telegram::envelope::StickerContent {
        emoji: "😀".into(),
        width: 512,
        height: 512,
        format: crate::telegram::envelope::StickerFormat::Webp,
        file_id: FileId(11),
        thumb_file_id: None,
        thumb_width: 0,
        thumb_height: 0,
        is_premium: false,
        premium: None,
        set_id: 0,
    };
    let smsg = message(MessageContent::Sticker(sticker), false);
    assert_eq!(
        message_accessibility_name(
            &smsg,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &sized_done
        ),
        "Sticker, 😀\nReceived"
    );
}

#[test]
fn albums_aggregate_counts_single_caption_translation_reactions_and_fallback() {
    let mut p1 = message(
        MessageContent::Photo(photo_content("", false, false)),
        false,
    );
    p1.id = MessageId(20);
    let mut p2 = message(
        MessageContent::Photo(photo_content("Trip", false, false)),
        false,
    );
    p2.id = MessageId(21);
    p2.is_pinned = true;
    p2.extras.edit_date = 99;
    p2.interaction_info = Some(MessageInteractionInfo {
        reactions: Some(MessageReactions {
            reactions: vec![MessageReaction {
                reaction_type: ReactionType::emoji("🔥"),
                total_count: 3,
                is_chosen: false,
                recent_senders: Vec::new(),
            }],
            ..Default::default()
        }),
        ..Default::default()
    });
    let mut v3 = message(
        MessageContent::Video(VideoContent {
            duration: 5,
            width: 640,
            height: 360,
            file_name: "v.mp4".into(),
            mime_type: "video/mp4".into(),
            caption: String::new(),
            caption_entities: Vec::new(),
            show_caption_above_media: false,
            has_spoiler: false,
            is_secret: false,
            start_timestamp: 0,
            supports_streaming: true,
            has_stickers: false,
            file_id: FileId(3),
            thumb: Thumb::of(None, 0, 0, true),
            minithumbnail: None,
            alternatives: Vec::new(),
        }),
        false,
    );
    v3.id = MessageId(22);

    let ctx = MessageA11yContext {
        sender_name: Some("Ada".into()),
        text_transform: TextTransform::Translated,
        time: Some("18:00".into()),
        reply_count: Some(2),
        ..Default::default()
    };
    assert_eq!(
        album_accessibility_name(
            &[p1.clone(), p2.clone(), v3.clone()],
            &ctx,
            &Revealed::default(),
            &done_files,
        ),
        "Ada\nTranslated\n2 photos, 1 video, Trip\nPinned\nReceived edited at 18:00 2 replies\nReactions: 🔥 3"
    );

    // 2+ captions: summary only, and Translated is suppressed when there is no single caption.
    if let MessageContent::Photo(ref mut photo) = p1.content {
        photo.caption = "First".into();
    }
    let two_captions = album_accessibility_name(
        &[p1, p2.clone(), v3],
        &ctx,
        &Revealed::default(),
        &done_files,
    );
    assert_eq!(
        two_captions,
        "Ada\n2 photos, 1 video\nPinned\nReceived edited at 18:00 2 replies\nReactions: 🔥 3"
    );
    assert!(!two_captions.contains("Translated"));
    assert!(!two_captions.contains("Trip"));

    // 1-element album falls back to single message.
    assert_eq!(
        album_accessibility_name(&[p2], &ctx, &Revealed::default(), &done_files),
        "Ada\nTranslated\nPhoto\nTrip\nPinned\nReceived edited at 18:00 2 replies\nReactions: 🔥 3"
    );

    // Audio album summary.
    let audio = |id| {
        let mut m = message(
            MessageContent::Audio(AudioContent {
                duration: 60,
                title: "Track".into(),
                performer: "Band".into(),
                file_name: "track.mp3".into(),
                mime_type: "audio/mpeg".into(),
                caption: String::new(),
                caption_entities: Vec::new(),
                album_cover_minithumbnail: None,
                album_cover_thumbnail: None,
                external_album_covers: Vec::new(),
                file_id: FileId(id),
                size: 0,
            }),
            false,
        );
        m.id = MessageId(i64::from(id));
        m
    };
    assert_eq!(
        album_accessibility_name(
            &[audio(1), audio(2)],
            &MessageA11yContext::default(),
            &Revealed::default(),
            &done_files,
        ),
        "2 audio files\nReceived"
    );
}

#[test]
fn durations_follow_format_duration_text() {
    assert_eq!(format_duration_text(7), "00:07");
    assert_eq!(format_duration_text(754), "12:34");
    assert_eq!(format_duration_text(3723), "1:02:03");
}

#[test]
fn link_edge_cases_cover_fully_spoilered_whitespace_fallback_and_bare_url() {
    // Fully spoilered link `[||secret||](url)` -> "Spoiler" with no "Link" and no URL leak.
    let spoilered = message(
        MessageContent::Text(text_content(
            "secret",
            vec![
                entity(
                    0,
                    6,
                    TextEntityKind::TextUrl {
                        url: "https://hidden.example/path".into(),
                    },
                ),
                entity(0, 6, TextEntityKind::Spoiler),
            ],
            None,
        )),
        false,
    );
    let spoken = message_accessibility_name(
        &spoilered,
        &MessageA11yContext::default(),
        &Revealed::default(),
        &idle_files,
    );
    assert_eq!(spoken, "Spoiler\nReceived");
    assert!(!spoken.contains("Link"));
    assert!(!spoken.contains("hidden.example"));

    // Link with whitespace-only visible text falls back to url, and bare Url reads `Link <url>`.
    let mixed = message(
        MessageContent::Text(text_content(
            "   and https://bare.example",
            vec![
                entity(
                    0,
                    3,
                    TextEntityKind::TextUrl {
                        url: "https://fallback.example".into(),
                    },
                ),
                entity(7, 27, TextEntityKind::Url),
            ],
            None,
        )),
        false,
    );
    assert_eq!(
        message_accessibility_name(
            &mixed,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &idle_files
        ),
        "Link https://fallback.example and Link https://bare.example\nReceived"
    );
}

#[test]
fn ephemeral_content_fact_check_empty_forward_and_service_message_are_handled() {
    use crate::telegram::envelope::{EphemeralMessageContent, FactCheck};

    let mut msg = message(MessageContent::Text(TextContent::plain("Original")), false);
    msg.ephemeral = Some(EphemeralMessageContent {
        content: Box::new(MessageContent::Text(TextContent::plain("Ephemeral body"))),
        reply_markup: None,
    });
    msg.extras.fact_check = Some(FactCheck::plain("Independent note", "US"));
    let ctx = MessageA11yContext {
        forward: Some(ForwardA11y {
            name: String::new(),
            imported: false,
            lift_as_sender: false,
        }),
        ..Default::default()
    };
    assert_eq!(
        message_accessibility_name(&msg, &ctx, &Revealed::default(), &idle_files),
        "Forwarded message\nEphemeral body\nFact Check\nIndependent note\nReceived"
    );

    let imported_ctx = MessageA11yContext {
        forward: Some(ForwardA11y {
            name: String::new(),
            imported: true,
            lift_as_sender: false,
        }),
        ..Default::default()
    };
    assert!(
        message_accessibility_name(&msg, &imported_ctx, &Revealed::default(), &idle_files)
            .starts_with("Forwarded message, imported\n")
    );

    // Service message returns its notification text without Blocks 1-5.
    let service = message(MessageContent::ScreenshotTaken, false);
    let service_ctx = MessageA11yContext {
        sender_name: Some("Ada".into()),
        time: Some("12:00".into()),
        ..Default::default()
    };
    let service_spoken =
        message_accessibility_name(&service, &service_ctx, &Revealed::default(), &idle_files);
    assert_eq!(service_spoken, MessageContent::ScreenshotTaken.preview());
    assert!(!service_spoken.contains("Ada"));
    assert!(!service_spoken.contains("Received"));
}

#[test]
fn album_multiline_and_whitespace_only_single_captions_format_cleanly() {
    let p1 = message(
        MessageContent::Photo(photo_content("", false, false)),
        false,
    );
    let mut quoted = photo_content("Quoted line", false, false);
    quoted.caption_entities = vec![entity(0, "Quoted line".len(), TextEntityKind::BlockQuote)];
    let mut p2 = message(MessageContent::Photo(quoted), false);
    p2.id = MessageId(21);

    let ctx = MessageA11yContext {
        text_transform: TextTransform::Translated,
        ..Default::default()
    };
    assert_eq!(
        album_accessibility_name(&[p1.clone(), p2], &ctx, &Revealed::default(), &done_files),
        "Translated\n2 photos\nBlock quote\nQuoted line\nOut of block quote\nReceived"
    );

    // Whitespace-only sole caption must not emit an orphan Translated line.
    let mut ws = message(
        MessageContent::Photo(photo_content("   \n  ", false, false)),
        false,
    );
    ws.id = MessageId(22);
    assert_eq!(
        album_accessibility_name(&[p1, ws], &ctx, &Revealed::default(), &done_files),
        "2 photos\nReceived"
    );
}

#[test]
fn link_preview_a11y_label_formats_full_partial_button_and_fallbacks() {
    use crate::telegram::envelope::{LinkPreview, LinkPreviewKind};

    crate::lang::isolate_thread();

    let empty = || LinkPreview {
        url: String::new(),
        display_url: String::new(),
        site_name: String::new(),
        title: String::new(),
        description: String::new(),
        show_large_media: false,
        has_large_media: false,
        show_media_above_description: false,
        show_above_text: false,
        instant_view_version: 0,
        photo: None,
        kind: LinkPreviewKind::Plain,
        view_button: None,
    };

    let full = LinkPreview {
        url: "https://t.me/quill".into(),
        display_url: "t.me/quill".into(),
        site_name: "Telegram\nChannel".into(),
        title: "Quill\nNews".into(),
        description: "Fast\r\nnative\nclient".into(),
        view_button: Some("View channel"),
        ..empty()
    };
    assert_eq!(
        link_preview_a11y_label(&full, 0),
        "Link preview: Telegram Channel, Quill News, Fast native client, View channel"
    );

    let partial = LinkPreview {
        site_name: "GitHub".into(),
        title: "alexnik10/quill".into(),
        ..empty()
    };
    assert_eq!(
        link_preview_a11y_label(&partial, 0),
        "Link preview: GitHub, alexnik10/quill"
    );

    let auction = LinkPreview {
        site_name: "Telegram".into(),
        title: "Rare Gift".into(),
        kind: LinkPreviewKind::GiftAuction {
            start_date: 100,
            end_date: 200,
        },
        ..empty()
    };
    assert_eq!(
        link_preview_a11y_label(&auction, 150),
        "Link preview: Telegram, Rare Gift, Join"
    );

    let display_only = LinkPreview {
        url: "https://example.com/full".into(),
        display_url: "example.com/short".into(),
        ..empty()
    };
    assert_eq!(
        link_preview_a11y_label(&display_only, 0),
        "Link preview: example.com/short"
    );

    let url_only = LinkPreview {
        url: "https://example.com/only".into(),
        ..empty()
    };
    assert_eq!(
        link_preview_a11y_label(&url_only, 0),
        "Link preview: https://example.com/only"
    );

    assert_eq!(link_preview_a11y_label(&empty(), 0), "Link preview");
}

#[test]
fn album_tile_and_media_spoiler_labels_format_position_duration_and_caption() {
    crate::lang::isolate_thread();

    let photo = MessageContent::Photo(photo_content("", false, false));
    let video = MessageContent::Video(VideoContent {
        duration: 7,
        width: 320,
        height: 180,
        file_name: "clip.mp4".into(),
        mime_type: "video/mp4".into(),
        caption: String::new(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        has_spoiler: false,
        is_secret: false,
        start_timestamp: 0,
        supports_streaming: true,
        has_stickers: false,
        file_id: FileId(2),
        thumb: Thumb::None,
        minithumbnail: None,
        alternatives: Vec::new(),
    });
    let gif = MessageContent::Animation(AnimationContent {
        caption: String::new(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        file_id: FileId(1),
        file_name: "loop.mp4".into(),
        mime_type: "video/mp4".into(),
        duration: 3,
        width: 200,
        height: 200,
        minithumbnail: None,
        thumb: Thumb::None,
        has_spoiler: true,
        is_secret: false,
    });

    let item_1 = MediaItemA11y {
        position: Some((1, 3)),
        caption: None,
    };
    let item_2 = MediaItemA11y {
        position: Some((2, 3)),
        caption: Some("Summer clip".into()),
    };
    assert_eq!(album_tile_a11y_label(&photo, Some(&item_1)), "Photo 1 of 3");
    assert_eq!(
        album_tile_a11y_label(&photo, Some(&item_2)),
        "Photo 2 of 3, Summer clip"
    );
    assert_eq!(
        album_tile_a11y_label(&video, Some(&item_2)),
        "Video, 00:07, 2 of 3, Summer clip"
    );
    assert_eq!(
        media_spoiler_a11y_label(&photo, None),
        "Reveal spoiler, Photo"
    );
    assert_eq!(
        media_spoiler_a11y_label(&video, None),
        "Reveal spoiler, Video, 00:07"
    );
    assert_eq!(media_spoiler_a11y_label(&gif, None), "Reveal spoiler, GIF");
    assert_eq!(
        media_spoiler_a11y_label(&video, Some(&item_2)),
        "Reveal spoiler, Video, 00:07, 2 of 3, Summer clip"
    );
}

#[test]
fn fact_check_entities_and_widget_caption_entities_format_and_share_reveal_keys() {
    use crate::telegram::envelope::{FactCheck, WidgetContent};

    let mut msg = message(MessageContent::Text(TextContent::plain("Claim")), false);
    msg.extras.fact_check = Some(FactCheck {
        text: "See source secret".into(),
        entities: vec![
            entity(
                4,
                10,
                TextEntityKind::TextUrl {
                    url: "https://fact.example".into(),
                },
            ),
            entity(11, 17, TextEntityKind::Spoiler),
        ],
        country_code: "US".into(),
    });
    let mut revealed = Revealed::default();
    let hidden =
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files);
    assert_eq!(
        hidden,
        "Claim\nFact Check\nSee Link source Spoiler\nReceived"
    );
    assert!(!hidden.contains("secret"));

    // Reveal using the exact shared scope used by rich_text_reserving::fact_check_text.
    let (first_run, is_caption) = fact_check_run_scope();
    let runs = crate::text::styled_runs(
        msg.extras
            .fact_check
            .as_ref()
            .map(|c| c.text.as_str())
            .unwrap_or(""),
        msg.extras
            .fact_check
            .as_ref()
            .map(|c| c.entities.as_slice())
            .unwrap_or(&[]),
    );
    let spoiler_run_index = runs
        .iter()
        .position(|r| r.style.spoiler)
        .map(|i| first_run + i)
        .unwrap_or(0);
    revealed.reveal_spoiler((
        msg.chat_id.0,
        msg.id.0 as u64,
        spoiler_run_index as u64,
        is_caption,
    ));
    assert_eq!(
        message_accessibility_name(&msg, &MessageA11yContext::default(), &revealed, &idle_files),
        "Claim\nFact Check\nSee Link source secret\nReceived"
    );

    // Album attaches fact_check from the carrying item with the same formatting.
    let mut p1 = message(
        MessageContent::Photo(photo_content("", false, false)),
        false,
    );
    let mut p2 = message(
        MessageContent::Photo(photo_content("", false, false)),
        false,
    );
    p2.id = MessageId(21);
    p2.extras.fact_check = Some(FactCheck::plain("Album check", "US"));
    p1.id = MessageId(20);
    assert_eq!(
        album_accessibility_name(
            &[p1, p2],
            &MessageA11yContext::default(),
            &Revealed::default(),
            &done_files,
        ),
        "2 photos\nFact Check\nAlbum check\nReceived"
    );

    // Widget captions run through formatted text formatting (links + spoilers).
    let widget = message(
        MessageContent::Widget(WidgetContent {
            width: 300,
            height: 200,
            html: String::new(),
            public_data: String::new(),
            chat_data: String::new(),
            widget_id: 0,
            caption: "Tap here secret".into(),
            caption_entities: vec![
                entity(
                    4,
                    8,
                    TextEntityKind::TextUrl {
                        url: "https://widget.example".into(),
                    },
                ),
                entity(9, 15, TextEntityKind::Spoiler),
            ],
            show_caption_above_media: false,
            can_send_background_queries: false,
            can_send_queries: false,
            is_copy: false,
        }),
        false,
    );
    let spoken_widget = message_accessibility_name(
        &widget,
        &MessageA11yContext::default(),
        &Revealed::default(),
        &idle_files,
    );
    assert_eq!(spoken_widget, "Widget\nTap Link here Spoiler\nReceived");
    assert!(!spoken_widget.contains("secret"));
}

#[test]
fn link_whitespace_slivers_next_to_spoilers_do_not_leak_url_or_double_space() {
    let text_with = |text: &str, entities: Vec<TextEntity>| {
        message(
            MessageContent::Text(TextContent {
                text: text.into(),
                entities,
                animated: None,
                link_preview: None,
                link_preview_options: None,
            }),
            false,
        )
    };

    // Leading whitespace inside TextUrl before hidden spoiler must not emit Link/URL.
    let leading = text_with(
        " secret",
        vec![
            entity(
                0,
                7,
                TextEntityKind::TextUrl {
                    url: "https://secret.example".into(),
                },
            ),
            entity(1, 7, TextEntityKind::Spoiler),
        ],
    );
    let spoken_leading = message_accessibility_name(
        &leading,
        &MessageA11yContext::default(),
        &Revealed::default(),
        &idle_files,
    );
    assert_eq!(spoken_leading, "Spoiler\nReceived");
    assert!(!spoken_leading.contains("https://secret.example"));
    assert!(!spoken_leading.contains("Link"));

    // Trailing whitespace inside TextUrl after hidden spoiler must not emit Link/URL.
    let trailing = text_with(
        "secret ",
        vec![
            entity(
                0,
                7,
                TextEntityKind::TextUrl {
                    url: "https://secret.example".into(),
                },
            ),
            entity(0, 6, TextEntityKind::Spoiler),
        ],
    );
    let spoken_trailing = message_accessibility_name(
        &trailing,
        &MessageA11yContext::default(),
        &Revealed::default(),
        &idle_files,
    );
    assert_eq!(spoken_trailing, "Spoiler\nReceived");
    assert!(!spoken_trailing.contains("https://secret.example"));
    assert!(!spoken_trailing.contains("Link"));

    // Genuinely whitespace-only TextUrl still falls back to its URL.
    let ws_only = text_with(
        "   ",
        vec![entity(
            0,
            3,
            TextEntityKind::TextUrl {
                url: "https://example.com".into(),
            },
        )],
    );
    assert_eq!(
        message_accessibility_name(
            &ws_only,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &idle_files,
        ),
        "Link https://example.com\nReceived"
    );

    // Leading space inside a link following a trailing space must not emit a double space.
    let spaced = text_with(
        "See  click",
        vec![entity(
            4,
            10,
            TextEntityKind::TextUrl {
                url: "https://example.com".into(),
            },
        )],
    );
    let spoken_spaced = message_accessibility_name(
        &spaced,
        &MessageA11yContext::default(),
        &Revealed::default(),
        &idle_files,
    );
    assert_eq!(spoken_spaced, "See Link click\nReceived");
    assert!(!spoken_spaced.contains("  "));
}

#[test]
fn untagged_audio_falls_back_to_file_name_and_empty_body_skips_transform() {
    let audio = message(
        MessageContent::Audio(AudioContent {
            duration: 90,
            title: String::new(),
            performer: String::new(),
            file_name: "track.mp3".into(),
            mime_type: "audio/mpeg".into(),
            caption: String::new(),
            caption_entities: Vec::new(),
            album_cover_minithumbnail: None,
            album_cover_thumbnail: None,
            external_album_covers: Vec::new(),
            file_id: FileId(7),
            size: 0,
        }),
        false,
    );
    assert_eq!(
        message_accessibility_name(
            &audio,
            &MessageA11yContext::default(),
            &Revealed::default(),
            &done_files,
        ),
        "Audio file, track.mp3, 01:30\nReceived"
    );

    let empty = message(MessageContent::Text(TextContent::plain("   ")), false);
    let ctx = MessageA11yContext {
        text_transform: TextTransform::Translated,
        ..Default::default()
    };
    assert_eq!(
        message_accessibility_name(&empty, &ctx, &Revealed::default(), &idle_files),
        "Received"
    );
}

#[test]
fn album_aggregates_failed_state_across_all_items() {
    let p1 = message(MessageContent::Photo(photo_content("", false, false)), true);
    let mut p2 = message(MessageContent::Photo(photo_content("", false, false)), true);
    p2.id = MessageId(21);
    p2.send = SendState::Failed { can_retry: true };

    let ctx = MessageA11yContext {
        receipt: OutboxReceiptView::Sent,
        time: Some("14:05".into()),
        ..Default::default()
    };
    assert_eq!(
        album_accessibility_name(&[p1, p2], &ctx, &Revealed::default(), &done_files),
        "Failed\n2 photos\nat 14:05"
    );
}
