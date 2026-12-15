//! Connect driver: suggested posts in channel direct messages
//! (`crate::suggested_posts`): accept, decline, counter-offers, offers on
//! plain messages and changed content. The composer's suggest bar lives in
//! the session (`payments.suggested_posts.bars`) and rides the draft.
use super::*;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::state::{PaymentsPurpose, RequestPurpose};
use crate::suggested_posts::{BarSend, SuggestTerms, SuggestedPostPurpose, SuggestedPrice};
use crate::telegram::requests::{
    add_offer, approve_suggested_post, decline_suggested_post, send_suggested_change,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// `approveSuggestedPost` ("Publish" in the Accept Terms box).
    /// `send_date` is the time picked for a post that had none; a post
    /// whose offer already names a time sends 0, as the schema asks and
    /// tdesktop's `ConfirmApproval` does.
    pub fn approve_suggested_post(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        send_date: i32,
    ) -> Result<RequestId, ConnectSendError> {
        let dated = self
            .session
            .histories
            .get(&chat_id.0)
            .and_then(|history| history.messages.get(&message_id.0))
            .and_then(|message| message.extras.suggested_post)
            .is_some_and(|info| info.send_date > 0);
        let send_date = if dated { 0 } else { send_date };
        let purpose = SuggestedPostPurpose::Approve {
            chat_id: chat_id.0,
            message_id: message_id.0,
        };
        self.send_suggested(purpose, chat_id, message_id, |extra| {
            approve_suggested_post(extra, chat_id, message_id, send_date)
        })
    }

    /// `declineSuggestedPost` with the optional reason.
    pub fn decline_suggested_post(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        comment: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let purpose = SuggestedPostPurpose::Decline {
            chat_id: chat_id.0,
            message_id: message_id.0,
        };
        self.send_suggested(purpose, chat_id, message_id, |extra| {
            decline_suggested_post(extra, chat_id, message_id, comment)
        })
    }

    /// `addOffer`: "Edit Price" / "Edit Time" of a suggestion, or "Add
    /// Offer" on a plain message. `terms` are the complete new terms.
    pub fn add_offer(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        terms: SuggestTerms,
    ) -> Result<RequestId, ConnectSendError> {
        if terms.price.is_some_and(SuggestedPrice::is_ton) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = SuggestedPostPurpose::AddOffer {
            chat_id: chat_id.0,
            message_id: message_id.0,
            price: terms.price,
        };
        self.send_suggested(purpose, chat_id, message_id, |extra| {
            add_offer(extra, chat_id, message_id, terms)
        })
    }

    /// "Edit Message" of a suggestion saved: a new message replying to it
    /// with the changed text (or caption) and the bar's terms.
    pub fn send_suggested_change(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &str,
        is_media: bool,
        terms: SuggestTerms,
    ) -> Result<RequestId, ConnectSendError> {
        if terms.price.is_some_and(SuggestedPrice::is_ton) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .payments
            .suggested_posts
            .bars
            .get(&chat_id.0)
            .is_some_and(|bar| bar.send().is_sending())
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = SuggestedPostPurpose::SendChange {
            chat_id: chat_id.0,
            message_id: message_id.0,
            price: terms.price,
        };
        let topic_id = self
            .session
            .histories
            .get(&chat_id.0)
            .and_then(|history| history.messages.get(&message_id.0))
            .map_or(0, |message| message.extras.direct_messages_topic_id());
        let result = self.send_suggested(purpose, chat_id, message_id, |extra| {
            send_suggested_change(extra, chat_id, message_id, topic_id, text, is_media, terms)
        });
        // The bar stays up until the send answers (`apply_suggested_post_ok`
        // takes it down, the error returns it to `Idle`).
        if let Ok(request) = result
            && let Some(bar) = self
                .session
                .payments
                .suggested_posts
                .bars
                .get_mut(&chat_id.0)
        {
            bar.set_send(BarSend::Sending(request));
        }
        result
    }

    fn send_suggested(
        &mut self,
        purpose: SuggestedPostPurpose,
        chat_id: ChatId,
        message_id: MessageId,
        json: impl FnOnce(RequestId) -> String,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || message_id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let busy = matches!(
            purpose,
            SuggestedPostPurpose::Approve { .. } | SuggestedPostPurpose::Decline { .. }
        );
        let (post_chat, post_message) = purpose.key();
        if busy && self.session.suggested_post_busy(post_chat, post_message) {
            return Err(ConnectSendError::InvalidRequest);
        }
        // One offer per message at a time: a double submit of the box would
        // send two offer messages.
        if matches!(purpose, SuggestedPostPurpose::AddOffer { .. })
            && self.session.suggested_offer_busy(post_chat, post_message)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Payments(PaymentsPurpose::SuggestedPost(purpose)),
            Some(chat_id),
        );
        if busy {
            self.session.decision_sent(post_chat, post_message, extra);
        } else if matches!(purpose, SuggestedPostPurpose::AddOffer { .. }) {
            self.session.offer_sent(post_chat, post_message, extra);
        }
        match self.sender.send_json(&json(extra)) {
            Ok(()) => Ok(extra),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.decision_settled(extra);
                Err(err)
            }
        }
    }
}
