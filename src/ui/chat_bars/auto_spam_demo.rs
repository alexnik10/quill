//! `ready-auto-spam`: a stranger's chat TDLib marked as spam by itself
//! (TDLib 1.8.72), open, with its auto-spam bar over the add/block bar it
//! replaces. Injected, no live Telegram; the bar's UI test drives it too.
#![deny(clippy::indexing_slicing)]

use crate::ui::demo::seed_ready_chats_session;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::ChatId;
use quill::state::Session;
use quill::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

register_demos![DemoSpec::ready(
    "ready-auto-spam",
    seed_auto_spam,
    "screenshot demo — the auto-spam bar (TDLib 1.8.72)"
)];

/// The stranger's private chat.
pub(crate) const SPAM_CHAT: ChatId = ChatId(4_200);

fn seed_auto_spam(sink: Arc<MemorySink>) -> Session {
    let mut session = seed_ready_chats_session(sink.clone());
    let id = SPAM_CHAT.0;
    let jsons = [
        format!(
            r#"{{"@type":"updateUser","user":{{"id":{id},"first_name":"Crypto","last_name":"Gains","type":{{"@type":"userTypeRegular"}},"is_contact":false}}}}"#
        ),
        format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"Crypto Gains","type":{{"@type":"chatTypePrivate","user_id":{id}}},"unread_count":1,"can_be_reported":true,"is_marked_as_spam":true,"action_bar":{{"@type":"chatActionBarReportAddBlock","can_unarchive":true,"distance":-1}}}}}}"#
        ),
        format!(
            r#"{{"@type":"updateChatPosition","chat_id":{id},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"60","is_pinned":false}}}}"#
        ),
        format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":1048576,"chat_id":{id},"is_outgoing":false,"sender_id":{{"@type":"messageSenderUser","user_id":{id}}},"date":1790632000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Double your coins in 24 hours! Reply now to claim your bonus.","entities":[]}}}}}}}}"#
        ),
    ];
    let dyn_sink: Arc<dyn DiagnosticSink> = sink;
    let seq = AtomicU64::new(session.last_seq);
    for json in &jsons {
        if let Some(owned) = copy_and_parse(json, &seq, &dyn_sink) {
            session.apply(owned);
        }
    }
    session.open_chat(SPAM_CHAT);
    session
}
