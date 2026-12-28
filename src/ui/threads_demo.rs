#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId};
use quill::state::{RequestPurpose, Session};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

register_demos![
    DemoSpec::chats(
        "ready-thread",
        "screenshot demo — a channel post's comment thread"
    )
    .setup(QuillApp::demo_ready_thread),
];

const CHANNEL: ChatId = ChatId(13);
const POST: MessageId = MessageId(101);
pub(super) const DISCUSSION: ChatId = ChatId(14);
const THREAD: i64 = 501;

/// A comment replying to `to` in the discussion group. TDLib sets
/// `reply_to` on every comment: a comment on the post itself replies to the
/// thread root.
fn reply(id: i64, sender: Option<i64>, minute: i64, text: &str, to: i64) -> String {
    let (outgoing, sender) = match sender {
        Some(user) => (
            false,
            format!(r#""sender_id":{{"@type":"messageSenderUser","user_id":{user}}},"#),
        ),
        None => (true, String::new()),
    };
    let date = 1_790_631_720 + minute * 60;
    format!(
        r#"{{"@type":"message","id":{id},"chat_id":14,{sender}"is_outgoing":{outgoing},"date":{date},"topic_id":{{"@type":"messageTopicThread","message_thread_id":{THREAD}}},"reply_to":{{"@type":"messageReplyToMessage","chat_id":14,"message_id":{to},"origin_send_date":0}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}"#
    )
}

/// The post as the discussion group holds it, one message per picture of
/// an album.
fn roots(variant: &str) -> Vec<String> {
    let text = "Release notes are up. Questions welcome below.";
    let picture = |id: i64, name: &str, album: &str, caption: &str| {
        let path = super::demo::demo_media_allowlist().join(name);
        let file =
            super::demo::demo_file_json((990_000 + id) as i32, &path.to_string_lossy(), true);
        format!(
            r#"{{"@type":"message","id":{id},"chat_id":14,"is_outgoing":false,"is_channel_post":true,"sender_id":{{"@type":"messageSenderChat","chat_id":13}},"date":1790631600,"media_album_id":"{album}","topic_id":{{"@type":"messageTopicThread","message_thread_id":{THREAD}}},"content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{file},"width":320,"height":213,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"{caption}","entities":[]}},"has_spoiler":false,"is_secret":false}}}}"#
        )
    };
    match variant {
        "photo" => vec![picture(THREAD, "demo-thumb.png", "0", text)],
        "album" => vec![
            picture(THREAD - 1, "demo-gif-2.png", "77", ""),
            picture(THREAD, "demo-thumb.png", "77", text),
        ],
        _ => vec![format!(
            r#"{{"@type":"message","id":{THREAD},"chat_id":14,"is_outgoing":false,"is_channel_post":true,"sender_id":{{"@type":"messageSenderChat","chat_id":13}},"date":1790631600,"topic_id":{{"@type":"messageTopicThread","message_thread_id":{THREAD}}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}"#
        )],
    }
}

/// Open the comments of the demo channel's post: the root and three
/// replies, the last one ours. Two comment on the post (no reply strip in
/// the thread); ours answers Maya's question (a strip).
pub(super) fn apply_ready_thread(session: &mut Session, seq: &AtomicU64, sink: &Arc<MemorySink>) {
    let sink: Arc<dyn DiagnosticSink> = sink.clone();
    let apply = |session: &mut Session, json: &str| {
        if let Some(owned) = quill::telegram::client::copy_and_parse(json, seq, &sink) {
            session.apply(owned);
        }
    };
    for json in [
        r#"{"@type":"updateUser","user":{"id":21,"first_name":"Maya","last_name":"Chen","accent_color_id":2,"type":{"@type":"userTypeRegular"}}}"#,
        r#"{"@type":"updateUser","user":{"id":22,"first_name":"Leo","last_name":"Park","accent_color_id":5,"type":{"@type":"userTypeRegular"}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":14,"title":"Demo channel chat","type":{"@type":"chatTypeSupergroup","supergroup_id":14,"is_channel":false},"unread_count":0}}"#,
    ] {
        apply(session, json);
    }
    // `QUILL_DEMO_THREAD`: the post under the comments is `photo`, `album`
    // or, with no comments, `empty`; unset is a text post with three.
    let variant = std::env::var("QUILL_DEMO_THREAD").unwrap_or_default();
    let info = session.begin_thread(CHANNEL, POST);
    let roots = roots(&variant);
    let root = roots.join(",");
    let (count, last) = if variant == "empty" { (0, 0) } else { (3, 504) };
    apply(
        session,
        &format!(
            r#"{{"@type":"messageThreadInfo","@extra":"{}","chat_id":14,"message_thread_id":{THREAD},"reply_info":{{"@type":"messageReplyInfo","reply_count":{count},"recent_replier_ids":[],"last_read_inbox_message_id":{last},"last_read_outbox_message_id":{last},"last_message_id":{last}}},"unread_message_count":0,"messages":[{root}]}}"#,
            info.0
        ),
    );
    session.open_chat(DISCUSSION);
    let comments = if variant == "empty" {
        Vec::new()
    } else {
        vec![
            reply(504, None, 7, "No restart needed.", 502),
            reply(503, Some(22), 5, "Works on Linux too.", THREAD),
            reply(
                502,
                Some(21),
                3,
                "Does the new sync need a restart?",
                THREAD,
            ),
            root,
        ]
    };
    for page in [comments, Vec::new()] {
        let extra = session.request(
            RequestPurpose::GetMessageThreadHistory { message_id: POST.0 },
            Some(CHANNEL),
        );
        session.thread_older_asked(extra);
        apply(
            session,
            &format!(
                r#"{{"@type":"messages","@extra":"{}","total_count":4,"messages":[{}]}}"#,
                extra.0,
                page.join(",")
            ),
        );
    }
}

impl QuillApp {
    fn demo_ready_thread(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            apply_ready_thread(session, &self.demo_ui.seq, &self.demo_ui.sink);
        }
        self.thread_demo_appearance(cx);
        cx.notify();
    }

    /// `QUILL_DEMO_LAYOUT=floating`, `QUILL_DEMO_GLASS=on`,
    /// `QUILL_DEMO_DENSITY=compact`, `QUILL_DEMO_FOLDER_RAIL=left` (with
    /// folders to fill it).
    fn thread_demo_appearance(&mut self, cx: &mut Context<Self>) {
        let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
        let rail = is("QUILL_DEMO_FOLDER_RAIL", "left");
        let glass = is("QUILL_DEMO_GLASS", "on");
        let compact = is("QUILL_DEMO_DENSITY", "compact");
        if is("QUILL_DEMO_LAYOUT", "floating") {
            self.set_floating_layout(true, cx);
        }
        self.set_appearance(cx, |a| {
            if rail {
                a.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
            }
            if glass {
                a.material = quill::glass::Material::Glass;
                a.glassiness = quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
            }
            if compact {
                a.density = quill::density::Density::Compact;
            }
        });
        if let Some(session) = self.demo_session.as_mut()
            && let Some(update) = quill::telegram::client::copy_and_parse(
                r#"{"@type":"updateChatFolders","chat_folders":[{"@type":"chatFolderInfo","id":1,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Tech","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Custom"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false}],"main_chat_list_position":0,"are_tags_enabled":false}"#,
                &self.demo_ui.seq,
                &(self.demo_ui.sink.clone() as Arc<dyn DiagnosticSink>),
            )
        {
            session.apply(update);
        }
    }
}
