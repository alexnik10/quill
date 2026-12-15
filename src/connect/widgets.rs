//! Connect driver: message and bot profile widgets' requests
//! (docs/decisions/message-widgets.md). The answers land in
//! `Session::bots.widget_answers`.
use super::*;
use crate::ids::RequestId;
use crate::message_widget::WidgetKey;
use crate::state::{BotsPurpose, RequestPurpose};
use crate::telegram::requests::{
    get_bot_profile_widget_public_data, get_bot_profile_widget_query_answer,
    get_widget_public_data, get_widget_query_answer,
};

/// The most a widget's query carries, in bytes (widget-sandbox checks it
/// first; this keeps a bad runtime from sending more).
const MAX_QUERY_BYTES: usize = 64;

impl<S: JsonSender> ConnectDriver<S> {
    /// A widget that can make requests: signed in, and either a sent message
    /// (a pending or scheduled one has no server id yet) or a positive bot
    /// user id.
    fn widget_request_allowed(&self, key: WidgetKey) -> bool {
        if !self.chats_path_active() {
            return false;
        }
        match key {
            WidgetKey::Message {
                chat_id,
                message_id,
            } => message_id.0 > 0 && chat_id.0 != 0,
            WidgetKey::BotProfile { bot_user_id } => bot_user_id > 0,
        }
    }

    /// The widget's query to its bot (`getWidgetQueryAnswer` or
    /// `getBotProfileWidgetQueryAnswer`). The answer comes back under the
    /// returned request.
    pub fn send_widget_query(
        &mut self,
        key: WidgetKey,
        data: &[u8],
    ) -> Result<RequestId, ConnectSendError> {
        if !self.widget_request_allowed(key) || data.is_empty() || data.len() > MAX_QUERY_BYTES {
            return Err(ConnectSendError::InvalidRequest);
        }
        let (extra, json) = match key {
            WidgetKey::Message {
                chat_id,
                message_id,
            } => {
                let purpose = RequestPurpose::Bots(BotsPurpose::GetWidgetQueryAnswer);
                let extra = self
                    .session
                    .request_for_message(purpose, chat_id, message_id);
                let json = get_widget_query_answer(extra, chat_id, message_id, data);
                (extra, json)
            }
            WidgetKey::BotProfile { bot_user_id } => {
                let purpose = RequestPurpose::Bots(BotsPurpose::GetBotProfileWidgetQueryAnswer);
                let extra = self.session.request_for_user(purpose, bot_user_id);
                let json = get_bot_profile_widget_query_answer(extra, bot_user_id, data);
                (extra, json)
            }
        };
        self.send_json_request(extra, &json)
    }

    /// Poll an on-screen widget's public data (`getWidgetPublicData` or
    /// `getBotProfileWidgetPublicData`). The widget's own stage (`Poll::Asking`,
    /// in the UI) holds the poll out, so the UI asks only for a widget that is
    /// due. The answer carries the id.
    pub fn poll_widget_public_data(
        &mut self,
        key: WidgetKey,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.widget_request_allowed(key) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let (extra, json) = match key {
            WidgetKey::Message {
                chat_id,
                message_id,
            } => {
                let purpose = RequestPurpose::Bots(BotsPurpose::GetWidgetPublicData);
                let extra = self
                    .session
                    .request_for_message(purpose, chat_id, message_id);
                let json = get_widget_public_data(extra, chat_id, message_id);
                (extra, json)
            }
            WidgetKey::BotProfile { bot_user_id } => {
                let purpose = RequestPurpose::Bots(BotsPurpose::GetBotProfileWidgetPublicData);
                let extra = self.session.request_for_user(purpose, bot_user_id);
                let json = get_bot_profile_widget_public_data(extra, bot_user_id);
                (extra, json)
            }
        };
        self.send_json_request(extra, &json)
    }

    /// The widget answers TDLib gave since the last call, oldest first.
    pub fn take_widget_answers(&mut self) -> Vec<crate::message_widget::WidgetAnswer> {
        std::mem::take(&mut self.session.bots.widget_answers)
    }
}
