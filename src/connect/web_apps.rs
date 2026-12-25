//! Mini apps: the TDLib calls behind opening, closing and talking to a
//! bot Web App (`docs/decisions/codex-miniapp-webview.md`). The UI side
//! (`ui/web_app_ui.rs`) owns the window; this only sends and marks the
//! session so answers find their context.
use super::*;
use crate::composer::SendOptions;
use crate::ids::{ChatId, RequestId};
use crate::state::{BotsPurpose, RequestPurpose, WebAppPending};
use crate::telegram::requests::{
    ContactShare, allow_bot_to_send_messages, can_bot_send_messages, close_web_app,
    get_attachment_menu_bot, get_grossing_web_app_bots, get_main_web_app, get_web_app_link_url,
    get_web_app_url, open_web_app, search_web_app, send_contact_card, send_web_app_custom_request,
    send_web_app_data, toggle_bot_can_manage_emoji_status, toggle_bot_is_added_to_attachment_menu,
};
use crate::telegram::requests::{
    SendReply, message_topic_value, route_into_thread, send_reply_value,
};
use crate::web_app::LaunchSource;
use crate::web_app::theme::ThemeParams;

/// How many bots the Apps tab asks for.
pub const GROSSING_APPS_LIMIT: i32 = 30;

impl<S: JsonSender> ConnectDriver<S> {
    fn web_app_extra(
        &mut self,
        purpose: RequestPurpose,
        chat_id: Option<ChatId>,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        Ok(self.session.request(purpose, chat_id))
    }

    /// The launch `request` makes, once it went out.
    fn web_app_pending(
        request: RequestId,
        bot_user_id: i64,
        chat_id: Option<ChatId>,
        source: LaunchSource,
        window: Option<ChatId>,
    ) -> WebAppPending {
        WebAppPending {
            request,
            bot_user_id,
            chat_id: chat_id.map(|id| id.0),
            source,
            window,
        }
    }

    /// Send an open call, and only when it went out make it the launch:
    /// the latest launch asked is the current one, so an older one still
    /// out is dropped (its answer opens nothing, the app TDLib started for
    /// it is closed, and its error is nobody's). A send that fails leaves
    /// the launch before it as it was.
    fn send_web_app_open(
        &mut self,
        pending: WebAppPending,
        json: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = pending.request;
        let sent = self.send_json_request(extra, json)?;
        // The new launch replaces the one before and any answer not yet shown.
        self.session.bots.web_apps.begin_launch(pending);
        Ok(sent)
    }

    /// `openWebApp` from a menu button, an inline `web_app` button or an
    /// attachment-menu bot (`url` empty) in `chat_id`.
    pub fn open_web_app(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
        url: &str,
        source: LaunchSource,
        theme: &ThemeParams,
        window: Option<ChatId>,
    ) -> Result<RequestId, ConnectSendError> {
        let place = self.send_place(chat_id);
        self.open_web_app_at(
            chat_id,
            bot_user_id,
            url,
            source,
            (&place, None),
            theme,
            window,
        )
    }

    /// [`Self::open_web_app`] for the topic or thread `place`, with the reply
    /// the app's message answers (the attach menu takes both when it is
    /// pressed, tdesktop `actionFactory`).
    #[allow(clippy::too_many_arguments)]
    pub fn open_web_app_at(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
        url: &str,
        source: LaunchSource,
        (place, reply): (&SendPlace, Option<&SendReply>),
        theme: &ThemeParams,
        window: Option<ChatId>,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::OpenWebApp { bot_user_id }),
            Some(chat_id),
        )?;
        let pending = Self::web_app_pending(extra, bot_user_id, Some(chat_id), source, window);
        let json = open_web_app(
            extra,
            chat_id,
            bot_user_id,
            url,
            message_topic_value(place.topic),
            send_reply_value(reply),
            theme.td_json(),
        );
        let json = match place.thread {
            Some((thread_id, forum_topic)) => route_into_thread(&json, thread_id, forum_topic),
            None => json,
        };
        self.send_web_app_open(pending, &json)
    }

    /// `getWebAppUrl` for a custom-keyboard `web_app` button; the app may
    /// answer with `web_app_data_send`.
    pub fn get_web_app_url(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
        url: &str,
        button_text: &str,
        theme: &ThemeParams,
        window: Option<ChatId>,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::GetWebAppUrl { bot_user_id }),
            Some(chat_id),
        )?;
        let pending = Self::web_app_pending(
            extra,
            bot_user_id,
            Some(chat_id),
            LaunchSource::KeyboardButton {
                button_text: button_text.to_string(),
            },
            window,
        );
        let json = get_web_app_url(extra, bot_user_id, url, theme.td_json());
        self.send_web_app_open(pending, &json)
    }

    /// `getMainWebApp`: the bot's main app.
    pub fn get_main_web_app(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
        start_parameter: &str,
        theme: &ThemeParams,
        window: Option<ChatId>,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::GetMainWebApp { bot_user_id }),
            Some(chat_id),
        )?;
        let pending = Self::web_app_pending(
            extra,
            bot_user_id,
            Some(chat_id),
            LaunchSource::MainApp,
            window,
        );
        let json = get_main_web_app(
            extra,
            chat_id,
            bot_user_id,
            start_parameter,
            theme.td_json(),
        );
        self.send_web_app_open(pending, &json)
    }

    /// `getWebAppLinkUrl`: a named app link (`link` is its short name and
    /// start parameter), after `searchWebApp` and the open box.
    pub fn get_web_app_link_url(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
        (short_name, start_parameter): (&str, &str),
        allow_write_access: bool,
        theme: &ThemeParams,
        window: Option<ChatId>,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::GetWebAppLinkUrl { bot_user_id }),
            Some(chat_id),
        )?;
        let pending = Self::web_app_pending(
            extra,
            bot_user_id,
            Some(chat_id),
            LaunchSource::Link {
                short_name: short_name.to_string(),
            },
            window,
        );
        let json = get_web_app_link_url(
            extra,
            chat_id,
            bot_user_id,
            short_name,
            start_parameter,
            allow_write_access,
            theme.td_json(),
        );
        self.send_web_app_open(pending, &json)
    }

    /// `searchWebApp`: what a `t.me/bot/app` link points at.
    pub fn search_web_app(
        &mut self,
        bot_user_id: i64,
        short_name: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::SearchWebApp { bot_user_id }),
            None,
        )?;
        let json = search_web_app(extra, bot_user_id, short_name);
        self.send_json_request(extra, &json)
    }

    /// The account leaves the screen: its launches still waiting for an
    /// answer are dropped, and an answer not yet shown is closed, so
    /// nothing opens later behind an unrelated action.
    pub fn forget_web_app_launches(&mut self) {
        let apps = &mut self.session.bots.web_apps;
        apps.forget_answers();
        self.close_dropped_web_apps();
    }

    /// `closeWebApp` for the launches whose open call was dropped.
    pub(crate) fn close_dropped_web_apps(&mut self) {
        if self.session.bots.web_apps.dropped_launches.is_empty() {
            return;
        }
        for launch_id in std::mem::take(&mut self.session.bots.web_apps.dropped_launches) {
            let _ = self.close_web_app(launch_id);
        }
    }

    /// `closeWebApp` once the window is gone (`launch_id` from
    /// `webAppInfo`; simple and link apps have none).
    pub fn close_web_app(&mut self, launch_id: i64) -> Result<Option<RequestId>, ConnectSendError> {
        if launch_id == 0 {
            return Ok(None);
        }
        let extra = self.web_app_extra(RequestPurpose::CloseWebApp, None)?;
        let json = close_web_app(extra, launch_id);
        self.send_json_request(extra, &json).map(Some)
    }

    /// `sendWebAppData`: a keyboard-button app's result.
    pub fn send_web_app_data(
        &mut self,
        bot_user_id: i64,
        button_text: &str,
        data: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(RequestPurpose::SendWebAppData, None)?;
        let json = send_web_app_data(extra, bot_user_id, button_text, data);
        let sent = self.send_json_request(extra, &json)?;
        self.session.bots.web_apps.answers_due.begin(sent, ());
        Ok(sent)
    }

    /// `canBotSendMessages`: ok, or 404 when the person must be asked.
    pub fn can_bot_send_messages(
        &mut self,
        bot_user_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::CanBotSendMessages { bot_user_id }),
            None,
        )?;
        let json = can_bot_send_messages(extra, bot_user_id);
        self.send_json_request(extra, &json)
    }

    /// `allowBotToSendMessages`, after the person said yes.
    pub fn allow_bot_to_send_messages(
        &mut self,
        bot_user_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::AllowBotToSendMessages { bot_user_id }),
            None,
        )?;
        let json = allow_bot_to_send_messages(extra, bot_user_id);
        self.send_json_request(extra, &json)
    }

    /// `sendMessage` with the person's own contact card into the bot's chat,
    /// what tdesktop's `shareContact` does for `web_app_request_phone`. The
    /// answer lands in `web_apps.phone_share`.
    pub fn share_phone_with_bot(
        &mut self,
        bot_user_id: i64,
        contact: &ContactShare,
    ) -> Result<RequestId, ConnectSendError> {
        if contact.phone_number.trim().is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let chat_id = ChatId(bot_user_id);
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::SharePhoneWithMiniApp { bot_user_id }),
            Some(chat_id),
        )?;
        let json = send_contact_card(extra, chat_id, None, contact, None, &SendOptions::default());
        self.send_json_request(extra, &json)
    }

    /// `toggleBotCanManageEmojiStatus`. The bot's stored `can_manage_emoji_status`
    /// follows at once, like tdesktop's `canManageEmojiStatus`; a failure puts
    /// it back (`apply_web_app_error`).
    pub fn set_bot_emoji_status_access(
        &mut self,
        bot_user_id: i64,
        allowed: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::ToggleBotEmojiStatusAccess {
                bot_user_id,
                allowed,
            }),
            None,
        )?;
        let before = match self.session.bots.bot_info.get_mut(&bot_user_id) {
            Some(Some(info)) => Some(std::mem::replace(
                &mut info.can_manage_emoji_status,
                allowed,
            )),
            _ => None,
        };
        let json = toggle_bot_can_manage_emoji_status(extra, bot_user_id, allowed);
        let sent = self.send_json_request(extra, &json);
        // A send that never left has no answer to put the switch back: do
        // it here.
        if sent.is_err()
            && let (Some(before), Some(Some(info))) =
                (before, self.session.bots.bot_info.get_mut(&bot_user_id))
        {
            info.can_manage_emoji_status = before;
        }
        sent
    }

    /// `getAttachmentMenuBot`: the terms of adding a bot to the menu.
    pub fn fetch_attachment_menu_bot(
        &mut self,
        bot_user_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::GetAttachmentMenuBot { bot_user_id }),
            None,
        )?;
        let json = get_attachment_menu_bot(extra, bot_user_id);
        self.send_json_request(extra, &json)
    }

    /// `toggleBotIsAddedToAttachmentMenu`, after the add (or remove) box.
    pub fn toggle_bot_in_attachment_menu(
        &mut self,
        bot_user_id: i64,
        added: bool,
        allow_write_access: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(
            RequestPurpose::Bots(BotsPurpose::ToggleBotInAttachmentMenu { bot_user_id, added }),
            None,
        )?;
        let json =
            toggle_bot_is_added_to_attachment_menu(extra, bot_user_id, added, allow_write_access);
        let sent = self.send_json_request(extra, &json)?;
        self.session.bots.web_apps.answers_due.begin(sent, ());
        Ok(sent)
    }

    /// `getGrossingWebAppBots` for the Apps tab; once per session unless
    /// it failed.
    pub fn fetch_grossing_web_app_bots(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let grossing = &self.session.bots.web_apps.grossing;
        if grossing.is_loading() || grossing.data().is_some_and(|bots| !bots.is_empty()) {
            return Ok(None);
        }
        let extra = match self.web_app_extra(RequestPurpose::GetGrossingWebAppBots, None) {
            Ok(extra) => extra,
            Err(err) => {
                self.fail_grossing_send();
                return Err(err);
            }
        };
        let json = get_grossing_web_app_bots(extra, GROSSING_APPS_LIMIT);
        // The list waits for this request's answer and no other; a refused
        // send is a failed list with its Retry, not "Loading apps".
        self.session.bots.web_apps.grossing.begin_with(extra);
        match self.send_json_request(extra, &json) {
            Ok(id) => Ok(Some(id)),
            Err(err) => {
                self.fail_grossing_send();
                Err(err)
            }
        }
    }

    fn fail_grossing_send(&mut self) {
        self.session.bots.web_apps.grossing.fail(crate::lang::tr(
            crate::lang::keys::Q_MEDIA_COULD_NOT_LOAD_APPS,
        ));
    }

    /// `sendWebAppCustomRequest` for `web_app_invoke_custom_method`; the
    /// answer comes back under the returned request, which the window that
    /// sent it maps to the app's `req_id`.
    pub fn send_web_app_custom_request(
        &mut self,
        bot_user_id: i64,
        launch_id: i64,
        req_id: &str,
        method: &str,
        parameters: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.web_app_extra(RequestPurpose::SendWebAppCustomRequest, None)?;
        let json = send_web_app_custom_request(extra, bot_user_id, method, parameters);
        let sent = self.send_json_request(extra, &json)?;
        // Recorded once the send went out, so a refused one leaves no entry
        // (its answer cannot arrive before this returns).
        self.session
            .bots
            .web_apps
            .custom_requests
            .insert(extra, (launch_id, req_id.to_string()));
        Ok(sent)
    }
}
