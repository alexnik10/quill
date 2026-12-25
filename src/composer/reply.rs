//! Reply drafts and quote selections.

use super::*;

/// The part of a message a reply points at: the whole message, one
/// checklist task (`checklist_task_id`) or one poll option
/// (`poll_option_id`), as TDLib's `inputMessageReplyToMessage` carries them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ReplyItem {
    #[default]
    Message,
    Task(i32),
    PollOption(String),
}

impl ReplyItem {
    /// `checklist_task_id` of the request; 0 when not a task.
    pub fn task_id(&self) -> i32 {
        match self {
            Self::Task(id) => *id,
            _ => 0,
        }
    }

    /// `poll_option_id` of the request; empty when not an option.
    pub fn option_id(&self) -> &str {
        match self {
            Self::PollOption(id) => id,
            _ => "",
        }
    }

    pub fn is_message(&self) -> bool {
        matches!(self, Self::Message)
    }
}

/// Message the composer is quoting (tdesktop `FieldHeader::replyToMessage`).
/// Ids and the quote only: the bar reads the message from the history each
/// time it draws, so an edit shows and a delete cancels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerReplyTo {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    /// Slice G1: partial-message quote (`inputTextQuote`, schema 1.8.67
    /// line 3056) — `text` is a verbatim substring of the original
    /// message and `position` its UTF-16 code-unit offset.
    pub quote: Option<QuoteSelection>,
    /// "Reply in Another Chat": the chat this reply will be sent into when
    /// it is not `chat_id`. `None` for the usual same-chat reply.
    pub target_chat: Option<ChatId>,
    /// The task or poll option the reply points at.
    pub item: ReplyItem,
}

/// Slice G1: a quoted part of the replied-to message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteSelection {
    pub text: String,
    pub position: i32,
    /// The formatting of the quoted part that a quote keeps
    /// ([`crate::text::quote::quote_keeps`]).
    pub entities: Vec<crate::text::TextEntity>,
    /// A quote cut from a rich message: one `RichText` per quoted text
    /// (`inputTextQuote.rich_texts`), and `position` counts in the message's
    /// quotable texts joined by line feeds. `text` is those texts joined by
    /// line feeds too. Empty for a quote of an ordinary message.
    pub rich_texts: Vec<crate::rich::QuoteRichText>,
}

impl QuoteSelection {
    /// An unformatted quote of an ordinary message.
    pub fn plain(text: impl Into<String>, position: i32) -> Self {
        Self {
            text: text.into(),
            position,
            entities: Vec::new(),
            rich_texts: Vec::new(),
        }
    }

    /// Same quoted text at the same place: the part a picker row stands
    /// for, whatever formatting either copy carries.
    pub fn same_part(&self, other: &Self) -> bool {
        self.text == other.text && self.position == other.position
    }
}

impl ComposerReplyTo {
    pub fn new(chat_id: ChatId, message_id: MessageId) -> Self {
        Self {
            chat_id,
            message_id,
            quote: None,
            target_chat: None,
            item: ReplyItem::Message,
        }
    }

    /// Reply to one checklist task or poll option of the message.
    pub fn to_item(mut self, item: ReplyItem) -> Self {
        self.item = item;
        self
    }

    /// The task or option this reply points at, only while the message still
    /// has it. A reply to a deleted item reads as a plain reply, so the bar,
    /// the send and the draft agree in every window without rewriting state.
    /// A message that is not in memory keeps its item (nothing says it is gone).
    pub fn effective_item(&self, session: &crate::state::Session) -> ReplyItem {
        if self.item.is_message() {
            return ReplyItem::Message;
        }
        let gone = session
            .reply_target(self.chat_id, self.message_id)
            .is_some_and(|message| {
                super::reply_item::item_text(
                    crate::telegram::envelope::effective_content(
                        &message.content,
                        message.ephemeral.as_ref(),
                    ),
                    &self.item,
                )
                .is_none()
            });
        if gone {
            ReplyItem::Message
        } else {
            self.item.clone()
        }
    }

    /// This reply with [`Self::effective_item`] applied.
    pub fn effective(&self, session: &crate::state::Session) -> Self {
        let mut reply = self.clone();
        reply.item = self.effective_item(session);
        reply
    }

    /// The reply bar a stored draft brings back, its partial quote and
    /// checklist task or poll option included.
    pub fn from_draft(
        chat_id: ChatId,
        draft: &crate::telegram::envelope::ChatDraft,
    ) -> Option<Self> {
        let id = draft.reply_to_message_id()?;
        let reply = match draft.quote() {
            Some(quote) => Self::with_quote(chat_id, id, quote.clone()),
            None => Self::new(chat_id, id),
        };
        Some(reply.to_item(draft.item()))
    }

    /// Slice G1: reply carrying a validated partial quote.
    pub fn with_quote(chat_id: ChatId, message_id: MessageId, quote: QuoteSelection) -> Self {
        Self {
            chat_id,
            message_id,
            quote: Some(quote),
            target_chat: None,
            item: ReplyItem::Message,
        }
    }

    /// Aim this reply at another chat: the reply stays attached while that
    /// chat is open and goes out as `inputMessageReplyToExternalMessage`.
    pub fn into_chat(mut self, target: ChatId) -> Self {
        self.target_chat = (target != self.chat_id).then_some(target);
        self
    }

    /// The reply belongs in `chat`: it replies there, or was aimed there.
    pub fn belongs_to(&self, chat: ChatId) -> bool {
        self.chat_id == chat || self.target_chat == Some(chat)
    }

    /// Send-pipeline view for a send into `chat`: a same-chat reply, or an
    /// external one when this reply was aimed at `chat`. `None` when the
    /// reply is not for that chat. Drafts keep using [`Self::send_reply`],
    /// which only knows same-chat replies.
    pub fn send_target(&self, chat: ChatId) -> Option<crate::telegram::SendReply> {
        let quote = self.quote.clone();
        if self.chat_id == chat {
            Some(crate::telegram::SendReply {
                message_id: self.message_id,
                quote,
                source_chat: None,
                item: self.item.clone(),
            })
        } else if self.target_chat == Some(chat) {
            Some(
                crate::telegram::SendReply::external(self.chat_id, self.message_id, quote)
                    .with_item(self.item.clone()),
            )
        } else {
            None
        }
    }

    /// Replace the quote (`None` replies to the whole message).
    pub fn with_new_quote(mut self, quote: Option<QuoteSelection>) -> Self {
        self.quote = quote;
        self
    }

    /// Slice G1: draft/send-pipeline view of this reply — the replied-to
    /// message id plus the optional validated partial quote, mirroring
    /// `telegram::SendReply`. `None` when this reply targets another chat.
    pub fn send_reply(&self, chat_id: ChatId) -> Option<crate::telegram::SendReply> {
        (self.chat_id == chat_id && self.target_chat.is_none()).then(|| {
            crate::telegram::SendReply {
                message_id: self.message_id,
                quote: self.quote.clone(),
                source_chat: None,
                item: self.item.clone(),
            }
        })
    }
}

/// Slice G1: find `quote` in `full_text` and return its UTF-16 code-unit
/// offset, as `inputTextQuote.position` requires (schema 1.8.67, line
/// 3056). `None` when the quote is empty or not a verbatim substring —
/// the quote dialog only submits validated quotes, so this is a guard,
/// not the validation itself.
pub fn quote_position(full_text: &str, quote: &str) -> Option<i32> {
    if quote.is_empty() {
        return None;
    }
    let byte_offset = full_text.find(quote)?;
    Some(
        full_text
            .get(..byte_offset)
            .unwrap_or_default()
            .encode_utf16()
            .count() as i32,
    )
}

/// tdesktop `FieldHeader` Escape / `replyCancelled`: drop the reply header
/// and keep the typed field. `ComposeControls::clear` wipes text on send,
/// not on cancel.
pub fn cancel_reply_draft(
    reply: Option<ComposerReplyTo>,
    text: String,
) -> (Option<ComposerReplyTo>, String) {
    let _ = reply;
    (None, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_reply_keeps_typed_text() {
        let reply = ComposerReplyTo::new(ChatId(11), MessageId(101));
        let (cleared, text) = cancel_reply_draft(Some(reply), "keep this draft".into());
        assert_eq!(cleared, None);
        assert_eq!(text, "keep this draft");
    }

    #[test]
    fn aimed_reply_belongs_to_both_chats_but_drafts_stay_same_chat() {
        let reply = ComposerReplyTo::new(ChatId(12), MessageId(40)).into_chat(ChatId(11));
        assert!(reply.belongs_to(ChatId(12)));
        assert!(reply.belongs_to(ChatId(11)));
        assert!(!reply.belongs_to(ChatId(13)));
        assert!(reply.send_target(ChatId(13)).is_none());
        // Drafts only know replies that stay in their own chat.
        assert!(reply.send_reply(ChatId(11)).is_none());
        assert!(reply.send_reply(ChatId(12)).is_none());
        let plain = ComposerReplyTo::new(ChatId(12), MessageId(40));
        assert!(plain.send_reply(ChatId(12)).is_some());
        // Aiming a reply at its own chat is no detour.
        let home = ComposerReplyTo::new(ChatId(12), MessageId(40)).into_chat(ChatId(12));
        assert_eq!(home.target_chat, None);
    }

    #[test]
    fn updating_the_quote_keeps_the_target() {
        let reply = ComposerReplyTo::new(ChatId(12), MessageId(40))
            .into_chat(ChatId(11))
            .with_new_quote(Some(QuoteSelection::plain("q", 0)));
        assert_eq!(reply.target_chat, Some(ChatId(11)));
        assert!(reply.quote.is_some());
        assert!(reply.with_new_quote(None).quote.is_none());
    }

    /// Slice G1: `quote_position` — UTF-16 code-unit offsets for
    /// `inputTextQuote.position`.
    #[test]
    fn quote_position_finds_substring_utf16_offset() {
        assert_eq!(quote_position("hello world", "world"), Some(6));
        assert_eq!(quote_position("hello world", "hello"), Some(0));
        // Non-BMP characters count as 2 UTF-16 code units.
        assert_eq!(quote_position("a😀b", "b"), Some(3));
        assert_eq!(quote_position("hello", ""), None);
        assert_eq!(quote_position("hello", "xyz"), None);
        // First occurrence wins.
        assert_eq!(quote_position("aa aa", "aa"), Some(0));
    }
}
