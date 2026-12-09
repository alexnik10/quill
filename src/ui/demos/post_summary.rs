//! Screenshot demos for AI summaries of long posts (`summarizeMessage`),
//! injected, no live Telegram: the demo channel with a long post TDLib
//! offers a summary for (`summary_language_code`).
//!
//! - `ready-post-summary`: the post with its summary button beside it.
//! - `ready-post-summary-shown`: the summary in place of the text, under the
//!   "AI summary" strip.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::groups::apply_ready_channels;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::diagnostics::DiagnosticSink;
use quill::ids::{ChatId, MessageId};
use quill::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::Ordering;

register_demos![
    DemoSpec::chats(
        "ready-post-summary",
        "screenshot demo — a long channel post with its AI summary button"
    )
    .setup(QuillApp::demo_post_summary),
    DemoSpec::chats(
        "ready-post-summary-shown",
        "screenshot demo — a long channel post shown as its AI summary"
    )
    .setup(QuillApp::demo_post_summary_shown),
];

const CHANNEL: i64 = 13;
const POST: i64 = 260;

const TEXT: &str = "The riverside park reopens on Saturday after eight months of work. The old playground is gone, and in its place there is a larger one with shade sails, a splash pad and a fenced corner for toddlers.\n\nCycling gets its own lane along the water for the first time. Walkers keep the inner path, and the two only meet at the two new crossings near the boathouse.\n\nThe café by the north gate stays closed until spring while the kitchen is rebuilt. Until then a coffee cart will park by the fountain on weekends from nine to four.\n\nParking is still tight on opening day, so the city asks everyone who can to come by bus or bike. Extra buses run on line 14 all weekend.";

impl QuillApp {
    pub(in crate::ui) fn demo_post_summary(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
        apply_ready_channels(session, &self.demo_ui.sink, &self.demo_ui.seq);
        let text = serde_json::to_string(TEXT).unwrap_or_default();
        let json = format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{POST},"chat_id":{CHANNEL},"sender_id":{{"@type":"messageSenderChat","chat_id":{CHANNEL}}},"is_outgoing":false,"is_channel_post":true,"date":1790632000,"summary_language_code":"en","interaction_info":{{"@type":"messageInteractionInfo","view_count":4210,"forward_count":12,"reply_info":null,"reactions":null}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":{text},"entities":[]}}}}}}}}"#
        );
        let sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
        if let Some(owned) = copy_and_parse(&json, &self.demo_ui.seq, &sink) {
            session.apply(owned);
        }
        cx.notify();
    }

    fn demo_post_summary_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_post_summary(window, cx);
        self.press_message_summary(ChatId(CHANNEL), MessageId(POST), cx);
    }
}
