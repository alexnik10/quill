//! Screenshot demo: the poll box with its settings section.
//! `QUILL_DEMO_POLL` is `settings` (a group, Limit Duration on, to the
//! last row), `channel` (a channel: subscribers and country rows),
//! `quiz` (Set Correct Answer on) or `deadline` (the custom deadline box).

use super::*;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use quill::poll::PollClose;

register_demos![DemoSpec::chat_list("ready-poll-settings").setup(QuillApp::demo_poll_settings)];

impl QuillApp {
    /// A person takes no poll: the demo's private chat is with a bot, the
    /// one kind that does.
    pub(in crate::ui) fn demo_take_polls(&mut self) {
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        let peer = session
            .open_chat_id()
            .and_then(|chat| match session.chats.get(&chat.0)?.kind {
                quill::telegram::envelope::ChatKind::Private { user_id } => Some(user_id.0),
                _ => None,
            });
        if let Some(peer) = peer {
            session.assume_bot_user(peer);
        }
    }

    fn demo_poll_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = std::env::var("QUILL_DEMO_POLL").unwrap_or_default();
        let channel = mode == "channel";
        if let Some(session) = self.demo_session.as_mut() {
            let chat = if channel { 13 } else { 11 };
            if channel && let Some(chat) = session.chats.get_mut(&13) {
                chat.assume_member_status(Some(
                    quill::telegram::envelope::ChannelMemberStatus::Creator,
                ));
            }
            session.open_chat(quill::ids::ChatId(chat));
        }
        self.demo_take_polls();
        // The box is the chat's (`ChatUi`): the view takes the chat first.
        self.sync_chat_ui(cx);
        self.open_poll_dialog(window, cx);
        let Some(dialog) = self.chat_ui.poll_dialog.as_mut() else {
            return;
        };
        match mode.as_str() {
            "quiz" => dialog.set_quiz(true),
            "channel" => {
                dialog.set_limit_by_country(true);
                dialog.set_country_codes(vec!["US".into(), "GB".into()]);
            }
            _ => {
                dialog.set_limit_duration(true);
                dialog.set_close(PollClose::Period(8 * 3600));
            }
        }
        if mode == "deadline" {
            self.open_poll_deadline_box(window, cx);
        }
    }
}
