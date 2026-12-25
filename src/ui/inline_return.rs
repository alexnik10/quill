//! The round trip of the inline results button (tdesktop
//! `Inner::switchPm`, `botInfo->inlineReturnTo`): the button opens the bot's
//! chat and sends its start with the parameter; when the bot answers with a
//! switch-inline button, Quill goes back to the chat the query came from and
//! types `@bot query` there.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use crate::ui::recording_leave::MoveTo;
use gpui_kit::*;
use quill::ids::{AccountKey, ChatId};
use quill::inline_grid::switch_inline_query;
use quill::telegram::envelope::ChatKind;

/// Where a round trip stands. Every stage ends: the bot's switch-inline
/// button takes it back, leaving the bot's chat after the start ends it
/// ([`QuillApp::flush_inline_return`]), and a lookup that fails
/// ([`QuillApp::cancel_inline_opening`]), another link that ends anywhere but
/// the bot's chat ([`QuillApp::cancel_inline_opening_unless_chat`]) or another
/// account on screen drops it.
#[derive(Debug)]
enum InlineStage {
    /// The bot's chat is being looked up; its start waits to be sent. A
    /// lookup nobody answered ends the trip at `until`
    /// ([`QuillApp::flush_inline_return`]).
    Opening {
        parameter: String,
        until: quill::clock::Instant,
    },
    /// The start went out; only messages after `baseline` can bring the
    /// user back.
    Started { baseline: Baseline },
}

/// How long the bot's chat may take to open before the trip is given up.
const OPENING_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Where "after the start" begins in the bot's chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Baseline {
    /// The newest message the loaded history held when the start went out.
    At(i64),
    /// The history was not loaded then, so its newest id says nothing
    /// (everything loaded later would count as the bot's answer): the start
    /// is the user's own newest sent message, and only what follows it
    /// counts.
    OwnStart,
}

/// Where the inline query came from and what is still waiting.
#[derive(Debug)]
pub(in crate::ui) struct InlineReturn {
    account: AccountKey,
    origin: ChatId,
    bot_id: i64,
    username: String,
    stage: InlineStage,
}

impl InlineReturn {
    /// Whether the round trip waits to send `bot_id`'s start.
    pub(in crate::ui) fn waits_for_start(&self, bot_id: i64) -> bool {
        self.bot_id == bot_id && matches!(self.stage, InlineStage::Opening { .. })
    }

    /// Whether the round trip was begun on `account`: a trip a chat window
    /// kept across an account switch belongs to the account it began on.
    pub(in crate::ui) fn is_of(&self, account: &AccountKey) -> bool {
        &self.account == account
    }

    fn started(&self) -> bool {
        matches!(self.stage, InlineStage::Started { .. })
    }

    /// Whether the round trip still waits to open the bot's chat.
    pub(in crate::ui) fn is_opening(&self) -> bool {
        !self.started()
    }

    pub(in crate::ui) fn bot_id(&self) -> i64 {
        self.bot_id
    }
}

impl QuillApp {
    /// The round trip waiting for the start of the bot `chat_id` is the
    /// private chat with, from whichever window began it: the window that
    /// opens the bot's chat sends the start and later comes back.
    pub(super) fn take_waiting_inline_return(&mut self, chat_id: ChatId) -> Option<InlineReturn> {
        self.drop_foreign_inline_return();
        let bot_id = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .and_then(|chat| match &chat.kind {
                ChatKind::Private { user_id } => Some(user_id.0),
                _ => None,
            })?;
        let here = self
            .composer_ui
            .inline_return
            .as_ref()
            .is_some_and(|ret| ret.waits_for_start(bot_id));
        if here {
            return self.composer_ui.inline_return.take();
        }
        let account = self.session().map(|session| session.account.clone())?;
        self.windows.take_slot_inline_return(bot_id, &account)
    }

    /// Remember the chat to return to and have the bot's start sent once
    /// its chat is open (`take_inline_start`).
    pub(in crate::ui) fn begin_inline_return(
        &mut self,
        bot_id: i64,
        username: &str,
        parameter: &str,
    ) {
        let Some(origin) = self.open_chat_id() else {
            return;
        };
        if self.is_private_chat_with(origin, bot_id) {
            return;
        }
        let Some(account) = self.session().map(|session| session.account.clone()) else {
            return;
        };
        self.composer_ui.inline_return = Some(InlineReturn {
            account,
            origin,
            bot_id,
            username: username.to_string(),
            stage: InlineStage::Opening {
                parameter: parameter.to_string(),
                until: quill::clock::Instant::now() + OPENING_WAIT,
            },
        });
    }

    /// The bot's chat could not be opened (the lookup failed, or the link
    /// went elsewhere): the round trip waiting on it ends, so the start is
    /// never sent into a chat opened later by another route.
    pub(super) fn cancel_inline_opening(&mut self) {
        if self
            .composer_ui
            .inline_return
            .as_ref()
            .is_some_and(|ret| !ret.started())
        {
            self.composer_ui.inline_return = None;
        }
        self.windows.cancel_slot_inline_openings(|_| true);
    }

    /// Another link ended in `chat_id`. A round trip still opening the bot's
    /// chat ends unless that is the bot's chat: its start must not be sent
    /// into a chat the user went to by another route, and a stale error
    /// from the overtaken lookup will never come to end it.
    pub(super) fn cancel_inline_opening_unless_chat(&mut self, chat_id: ChatId) {
        let other = self
            .composer_ui
            .inline_return
            .as_ref()
            .filter(|ret| !ret.started())
            .is_some_and(|ret| {
                chat_id.0 != ret.bot_id && !self.is_private_chat_with(chat_id, ret.bot_id)
            });
        if other {
            self.composer_ui.inline_return = None;
        }
        // The chat windows not in place keep their own round trips.
        self.windows.cancel_slot_inline_openings(|ret| {
            chat_id.0 != ret.bot_id() && !self.is_private_chat_with(chat_id, ret.bot_id())
        });
    }

    /// The round trip on screen's account, if it has one: a trip begun on
    /// another account is dropped.
    fn drop_foreign_inline_return(&mut self) {
        let here = self.session().map(|session| session.account.clone());
        if self
            .composer_ui
            .inline_return
            .as_ref()
            .is_some_and(|ret| here.as_ref() != Some(&ret.account))
        {
            self.composer_ui.inline_return = None;
        }
    }

    fn is_private_chat_with(&self, chat_id: ChatId, bot_id: i64) -> bool {
        self.session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .is_some_and(
                |chat| matches!(&chat.kind, ChatKind::Private { user_id } if user_id.0 == bot_id),
            )
    }

    /// The bot's chat just opened: send its start with the parameter
    /// (tdesktop `sendBotStartCommand` after `ShowAndStartBotMsgId`).
    /// Returns whether it did, so the caller skips its own start handling.
    pub(in crate::ui) fn take_inline_start(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> bool {
        self.drop_foreign_inline_return();
        let Some(bot_id) = self
            .composer_ui
            .inline_return
            .as_ref()
            .filter(|ret| !ret.started())
            .map(|ret| ret.bot_id)
        else {
            return false;
        };
        if !self.is_private_chat_with(chat_id, bot_id) {
            return false;
        }
        let baseline = match self
            .session()
            .and_then(|session| session.histories.get(&chat_id.0))
            .and_then(|history| history.messages.keys().max().copied())
        {
            Some(newest) => Baseline::At(newest),
            None => Baseline::OwnStart,
        };
        let Some(parameter) =
            self.composer_ui
                .inline_return
                .as_ref()
                .and_then(|ret| match &ret.stage {
                    InlineStage::Opening { parameter, .. } => Some(parameter.clone()),
                    InlineStage::Started { .. } => None,
                })
        else {
            return false;
        };
        // The trip starts once the start is on its way; a start that could
        // not be sent ends it, so it does not wait for an own message that
        // never comes.
        let sent = self.press_bot_start(chat_id, bot_id, parameter, cx);
        if sent {
            if let Some(ret) = self.composer_ui.inline_return.as_mut() {
                ret.stage = InlineStage::Started { baseline };
            }
        } else {
            self.composer_ui.inline_return = None;
        }
        true
    }

    /// Once per frame (needs the window for the composer): when the bot's
    /// answer carries a switch-inline button, go back and type the query.
    pub(super) fn flush_inline_return(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_foreign_inline_return();
        let Some(ret) = self.composer_ui.inline_return.as_ref() else {
            return;
        };
        let baseline = match ret.stage {
            InlineStage::Started { baseline } => baseline,
            // A lookup that nobody answered gives the trip up.
            InlineStage::Opening { until, .. } => {
                // The wait does not run while the recording is asked about.
                if quill::clock::Instant::now() >= until && self.recording.question().is_none() {
                    self.composer_ui.inline_return = None;
                }
                return;
            }
        };
        // The trip lives while the user stays in the bot's chat: leaving it
        // (another chat, the origin by hand, no chat) ends it, so a message
        // of the bot much later never jumps back to a chat long left.
        let in_bot_chat = self
            .open_chat_id()
            .filter(|open| self.is_private_chat_with(*open, ret.bot_id));
        let Some(open) = in_bot_chat else {
            self.composer_ui.inline_return = None;
            return;
        };
        let Some(history) = self
            .session()
            .and_then(|session| session.histories.get(&open.0))
        else {
            return;
        };
        let after = match baseline {
            Baseline::At(id) => id,
            // The start is the newest message of the user's own that went
            // out; until it shows (still sending, history not here yet)
            // nothing can be told apart from older answers.
            Baseline::OwnStart => {
                let newest_own = history
                    .messages
                    .iter()
                    .filter(|(_, message)| message.is_outgoing)
                    .max_by_key(|(id, _)| **id);
                match newest_own {
                    Some((id, message)) if !message.pending() => *id,
                    _ => return,
                }
            }
        };
        let query = Some(history).and_then(|history| {
            history
                .messages
                .iter()
                .filter(|(id, message)| **id > after && !message.is_outgoing)
                .find_map(|(_, message)| {
                    message.reply_markup.as_ref().and_then(switch_inline_query)
                })
        });
        let Some(query) = query else {
            return;
        };
        // This runs every frame, so the return waits as a queued move:
        // "Keep" ends the trip instead of being asked again.
        if let Some(origin) = self
            .composer_ui
            .inline_return
            .as_ref()
            .map(|ret| ret.origin)
            && self.hold_queued_move(MoveTo::Chat(origin), cx, |this, _| {
                this.composer_ui.inline_return = None;
            })
        {
            return;
        }
        self.return_to_inline_query(&query, window, cx);
    }

    /// A switch-inline button pressed in the bot's chat while a return is
    /// waiting goes back too (tdesktop's fast switch). Returns whether it
    /// did.
    pub(super) fn press_switch_inline_with_return(
        &mut self,
        chat_id: ChatId,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let waiting = self
            .composer_ui
            .inline_return
            .as_ref()
            .is_some_and(|ret| ret.started() && self.is_private_chat_with(chat_id, ret.bot_id));
        if waiting {
            self.return_to_inline_query(query, window, cx);
        }
        waiting
    }

    pub(in crate::ui) fn return_to_inline_query(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(origin) = self
            .composer_ui
            .inline_return
            .as_ref()
            .map(|ret| ret.origin)
        {
            let held = query.to_string();
            if self.hold_move(MoveTo::Chat(origin), cx, move |this, window, cx| {
                this.return_to_inline_query(&held, window, cx)
            }) {
                return;
            }
        }
        let Some(ret) = self.composer_ui.inline_return.take() else {
            return;
        };
        // The query rides with the open, to the window that shows the
        // chat it came from.
        let text = format!("@{} {}", ret.username, query);
        let open = super::chat_window::ChatOpen::new(ret.origin).compose(text);
        self.select_chat_request(open, window, cx);
        cx.notify();
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "inline_return_tests.rs"]
mod tests;
