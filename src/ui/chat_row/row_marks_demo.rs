//! Screenshot demo of every mark a chat's row can have: online, voice chat,
//! verified, Premium, scam, checks, a failed send, a draft, typing, counters
//! with a mention and a reaction, folder tags, a secret chat and a
//! right-to-left name, and stories, one read and two not.
//! `QUILL_DEMO_ROW_OPEN=24` opens that chat, `QUILL_DEMO_ROW_SELECT=24,22`
//! has those selected.
//! `QUILL_DEMO_ROW_LINES=3` has a third line of text,
//! `QUILL_DEMO_GLASSINESS=full` glass.

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::diagnostics::DiagnosticSink;
use quill::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

register_demos![
    DemoSpec::chats(
        "ready-chat-row-marks",
        "screenshot demo — chat list: every mark of a row"
    )
    .setup(QuillApp::demo_chat_row_marks),
];

const VERIFIED: &str = r#""verification_status":{"@type":"verificationStatus","is_verified":true,"is_scam":false,"is_fake":false,"bot_verification_icon_custom_emoji_id":"0"}"#;
const SCAM: &str = r#""verification_status":{"@type":"verificationStatus","is_verified":false,"is_scam":true,"is_fake":false,"bot_verification_icon_custom_emoji_id":"0"}"#;
const FAILED: &str = r#""sending_state":{"@type":"messageSendingStateFailed","error":{"@type":"error","code":400,"message":"FILE_PART_MISSING"},"can_retry":true,"need_another_sender":false,"need_another_reply_quote":false,"need_drop_reply":false,"required_paid_message_star_count":0,"retry_after":0},"#;

fn user(id: i64, name: &str, more: &str) -> String {
    format!(
        r#"{{"@type":"updateUser","user":{{"id":{id},"first_name":"{name}","type":{{"@type":"userTypeRegular"}}{more}}}}}"#
    )
}

fn channel(id: i64, more: &str) -> String {
    format!(
        r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{id},"is_channel":true,"status":{{"@type":"chatMemberStatusMember"}},"member_count":120{more}}}}}"#
    )
}

/// A chat, its place in the list and its last message.
fn chat(id: i64, title: &str, kind: &str, unread: i32, message: (&str, &str)) -> [String; 2] {
    let (state, text) = message;
    let out = !state.is_empty();
    let state = state.trim_start_matches("out,");
    let date = 1_790_632_400 + id * 60;
    [
        format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"{title}","type":{kind},"unread_count":{unread},"last_read_inbox_message_id":0,"last_read_outbox_message_id":{}}}}}"#,
            if id == 24 { 9 } else { 0 }
        ),
        format!(
            r#"{{"@type":"updateChatLastMessage","chat_id":{id},"last_message":{{"id":5,"chat_id":{id},"is_outgoing":{out},"date":{date},{state}"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}},"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"{}","is_pinned":false}}]}}"#,
            9_000_000_000 - id
        ),
    ]
}

impl QuillApp {
    fn demo_chat_row_marks(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let glass =
            std::env::var("QUILL_DEMO_GLASSINESS").is_ok_and(|v| !v.is_empty() && v != "off");
        let three_lines = std::env::var("QUILL_DEMO_ROW_LINES").as_deref() == Ok("3");
        self.set_appearance(cx, |appearance| {
            if glass {
                appearance.material = quill::glass::Material::Glass;
                appearance.glassiness =
                    quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
            }
            if three_lines {
                appearance.preview_lines = 3;
            }
        });
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        let private = |id: i64| format!(r#"{{"@type":"chatTypePrivate","user_id":{id}}}"#);
        let group = |id: i64| {
            format!(r#"{{"@type":"chatTypeSupergroup","supergroup_id":{id},"is_channel":true}}"#)
        };
        let online = r#","status":{"@type":"userStatusOnline","expires":4000000000}"#;
        let chats = [
            chat(
                21,
                "Online",
                &private(21),
                0,
                ("out,", "Sent, not read yet"),
            ),
            chat(
                22,
                "Voice chat",
                &group(22),
                7,
                ("", "Mention, reaction and counter"),
            ),
            chat(23, "Scam", &group(23), 0, (FAILED, "This one was not sent")),
            chat(24, "Premium", &private(24), 0, ("out,", "Sent and read")),
            chat(
                25,
                "Marked as unread",
                &private(25),
                0,
                ("", "A dot instead of a number"),
            ),
            chat(
                26,
                "A draft",
                &private(26),
                0,
                ("", "Replaced by the draft"),
            ),
            chat(
                27,
                "Typing",
                &private(27),
                1_234,
                ("", "Replaced by typing"),
            ),
            chat(
                28,
                "Secret",
                r#"{"@type":"chatTypeSecret","secret_chat_id":28,"user_id":28}"#,
                2,
                ("", "A secret chat"),
            ),
            chat(
                29,
                "נועה פרץ",
                &private(29),
                3,
                ("", "שלום, מה שלומך היום?"),
            ),
        ];
        let updates = [
            user(21, "Online", online),
            user(24, "Premium", r#","is_premium":true"#),
            user(25, "Marked as unread", ""),
            user(26, "A draft", ""),
            user(27, "Typing", online),
            user(28, "Secret", ""),
            user(29, "Noa", ""),
            channel(22, &format!(",{VERIFIED}")),
            channel(23, &format!(",{SCAM}")),
        ]
        .into_iter()
        .chain(chats.into_iter().flatten())
        .chain([
            r#"{"@type":"updateChatFolders","chat_folders":[{"@type":"chatFolderInfo","id":5,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Channels","entities":[]}},"icon":{"@type":"chatFolderIcon","name":"Channels"},"color_id":2,"is_shareable":false,"has_my_invite_links":false}],"main_chat_list_position":0,"are_tags_enabled":true}"#.to_string(),
            r#"{"@type":"updateChatPosition","chat_id":23,"position":{"@type":"chatPosition","list":{"@type":"chatListFolder","chat_folder_id":5},"order":"9","is_pinned":false}}"#.to_string(),
            r#"{"@type":"updateChatActiveStories","active_stories":{"@type":"chatActiveStories","chat_id":24,"list":{"@type":"storyListMain"},"order":"24","can_be_archived":false,"max_read_story_id":1,"stories":[{"@type":"storyInfo","story_id":1,"date":1790000000,"is_for_close_friends":false,"is_live":false},{"@type":"storyInfo","story_id":2,"date":1790000100,"is_for_close_friends":false,"is_live":false},{"@type":"storyInfo","story_id":3,"date":1790000200,"is_for_close_friends":false,"is_live":false}]}}"#.to_string(),
            r#"{"@type":"updateChatVideoChat","chat_id":22,"video_chat":{"@type":"videoChat","group_call_id":61,"has_participants":true,"default_participant_id":null}}"#.to_string(),
            r#"{"@type":"updateChatUnreadMentionCount","chat_id":22,"unread_mention_count":1}"#.to_string(),
            r#"{"@type":"updateChatUnreadReactionCount","chat_id":22,"unread_reaction_count":1}"#.to_string(),
            r#"{"@type":"updateChatIsMarkedAsUnread","chat_id":25,"is_marked_as_unread":true}"#.to_string(),
            format!(
                r#"{{"@type":"updateChatDraftMessage","chat_id":26,"draft_message":{{"@type":"draftMessage","reply_to":null,"date":1790634000,"content":{{"@type":"draftMessageContentText","text":{{"@type":"formattedText","text":"Half written","entities":[]}},"link_preview_options":null}},"effect_id":"0","suggested_post_info":null}},"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"{}","is_pinned":false}}]}}"#,
                9_000_000_000_i64 - 26
            ),
            r#"{"@type":"updateChatAction","chat_id":27,"topic_id":null,"sender_id":{"@type":"messageSenderUser","user_id":27},"action":{"@type":"chatActionTyping"}}"#.to_string(),
        ]);
        let seq = AtomicU64::new(session.last_seq);
        let sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
        for json in updates {
            if let Some(owned) = copy_and_parse(&json, &seq, &sink) {
                session.apply(owned);
            }
        }
        let listed = |name: &str| -> Vec<i64> {
            let ids = std::env::var(name).unwrap_or_default();
            ids.split(',').filter_map(|id| id.parse().ok()).collect()
        };
        if let Some(open) = listed("QUILL_DEMO_ROW_OPEN").first() {
            session.open_chat(quill::ids::ChatId(*open));
        }
        self.chat_list
            .selected
            .extend(listed("QUILL_DEMO_ROW_SELECT"));
        self.demo_ui
            .seq
            .store(seq.load(Ordering::SeqCst), Ordering::SeqCst);
        self.set_note(StatusNote::silent("screenshot demo — every mark of a row"));
    }
}
