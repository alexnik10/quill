//! The half of a mini app's requests that needs the window: run from the
//! frame, and whether an app is the open one.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::recording_leave::MoveTo;

impl QuillApp {
    /// Render-time half: what needs the window.
    pub(in crate::ui) fn run_pending_mini_app_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for action in std::mem::take(&mut self.mini_apps.render_actions) {
            match action {
                RenderAction::SwitchInline { query, chat } => {
                    self.switch_inline_into(chat, query, window, cx);
                }
                RenderAction::OpenBotChat { bot_id } => self.open_user_chat(bot_id, window, cx),
                // The checkout opens over the main window, as the mini app
                // does; the main frame runs this, so that window asks.
                RenderAction::OpenInvoice { slug } => self.as_asked_by(None, |this| {
                    this.open_mini_app_invoice(slug, window, cx);
                }),
            }
        }
    }

    /// The switch-inline text goes to the chat the app was opened from: its
    /// chat window when one shows it, else the main window, which opens
    /// that chat first. Nothing lands when the chat cannot be opened.
    pub(in crate::ui) fn switch_inline_into(
        &mut self,
        chat: Option<ChatId>,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = chat else {
            self.insert_switch_inline_query(&query, window, cx);
            return;
        };
        let text = query.clone();
        if self.hand_to_chat_window(chat, cx, move |this, window, cx| {
            this.insert_switch_inline_query(&text, window, cx);
        }) {
            return;
        }
        if self.open_chat_id() != Some(chat) {
            let held = query.clone();
            if self.hold_move(MoveTo::Chat(chat), cx, move |this, window, cx| {
                this.switch_inline_into(Some(chat), held, window, cx)
            }) {
                return;
            }
            self.select_listed_chat(chat, window, cx);
        }
        if self.open_chat_id() == Some(chat) {
            self.insert_switch_inline_query(&query, window, cx);
        }
    }

    /// Whether the open window shows `bot_id`'s app (the Apps tab row).
    pub(in crate::ui) fn mini_app_open_for(&self, bot_id: i64) -> bool {
        self.mini_apps
            .window
            .as_ref()
            .is_some_and(|window| window.launch.bot_user_id == bot_id)
    }
}
