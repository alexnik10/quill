//! Connect driver: bots, callback queries, login URLs.
use super::*;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::state::{BotsPurpose, CallbackButtonKey, CallbackPress, LoginUrlStage, UsersPurpose};
use crate::state::{
    InlineBotResolve, InlineMore, InlineQueryFetch, InlineQuerySlot, LoginUrlRequest,
    RequestPurpose,
};
use crate::telegram::SendReply;
use crate::telegram::envelope::ChatKind;
use crate::telegram::requests::{
    delete_chat_reply_markup as delete_chat_reply_markup_request, get_bot_similar_bots,
    get_callback_query_answer, get_callback_query_answer_game,
    get_callback_query_answer_with_password, get_commands, get_game_high_scores,
    get_inline_query_results, get_login_url, get_login_url_info, get_message,
    get_recent_inline_bots, search_public_chat,
    send_bot_start_message as send_bot_start_message_request, send_game as send_game_request,
    send_inline_query_result_message, set_message_sender_block_list, share_chat_with_bot,
    share_users_with_bot,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase 3.1: lazy `getUserFullInfo` for the open bot chat. Fires once
    /// per uncached bot (deduped by cache + in-flight purpose); the
    /// `userFullInfo` response and `updateUserFullInfo` both populate
    /// `Session::bot_info`. No-op for non-bot chats.
    pub(crate) fn maybe_fetch_bot_info(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let Some(chat_id) = self.session.open_chat_id() else {
            return Ok(());
        };
        let Some(user_id) = self.session.bot_user_id_for_chat(chat_id) else {
            return Ok(());
        };
        if self.session.bots.bot_info.contains_key(&user_id) {
            return Ok(());
        }
        // One ask per bot: out, answered, or failed (the Retry of a box
        // that shows it asks again), never once per poll.
        let infos = &self.session.users_state.user_full_infos;
        if infos.is_loading(&user_id) || infos.failed(&user_id) {
            return Ok(());
        }
        self.send_full_info_request(user_id).map(|_| ())
    }

    /// Phase 3.3: `getCommands` for the open bot chat's global commands.
    /// A null scope selects the default scope (`botCommandScopeDefault`,
    /// schema 1.8.67 line 10360) with an empty language code. Fires once
    /// per bot (deduped by cache and in-flight purpose) alongside the
    /// `getUserFullInfo` fetch. The schema annotates `getCommands`
    /// "for bots only" (TDLib 1.8.67 line 14953), so a user session gets
    /// an `error` answer — recorded as an empty command set by
    /// `Session::apply`, with no retry on later chat selections; the `/`
    /// menu then shows the `botInfo` commands only.
    pub(crate) fn maybe_fetch_bot_commands(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let Some(chat_id) = self.session.open_chat_id() else {
            return Ok(());
        };
        let Some(user_id) = self.session.bot_user_id_for_chat(chat_id) else {
            return Ok(());
        };
        if self.session.bots.bot_commands.contains_key(&user_id) {
            return Ok(());
        }
        if self
            .session
            .requests
            .has_purpose_for_chat(RequestPurpose::GetCommands, chat_id)
        {
            return Ok(());
        }
        let extra = self
            .session
            .request(RequestPurpose::GetCommands, Some(chat_id));
        if let Err(err) = self.sender.send_json(&get_commands(extra)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(())
    }

    /// Ask for the bots named in a group's `bot_commands` that the session
    /// does not know (`getUser`), once each; the `/` menu fills in when the
    /// users arrive. Returns whether anything was sent.
    pub fn group_bot_users_tick(&mut self) -> bool {
        if !self.chats_path_active() || self.session.bots.bot_users_wanted.is_empty() {
            return false;
        }
        let wanted = std::mem::take(&mut self.session.bots.bot_users_wanted);
        let mut sent = false;
        for user_id in wanted {
            if self.session.users.contains_key(&user_id)
                || !self
                    .session
                    .bots
                    .bot_users
                    .get(&user_id)
                    .is_none_or(crate::state::fetch::Fetch::can_ask)
            {
                continue;
            }
            let extra = self
                .session
                .request_for_user(RequestPurpose::Bots(BotsPurpose::GroupBotUser), user_id);
            if self
                .sender
                .send_json(&crate::premium_hub::ton::get_user(extra, user_id))
                .is_err()
            {
                self.session.requests.take(extra);
                continue;
            }
            let mut fetch = crate::state::fetch::Fetch::default();
            fetch.begin_with(extra);
            self.session.bots.bot_users.insert(user_id, fetch);
            sent = true;
        }
        sent
    }

    /// The commands of a group's bots come with the group's full info
    /// (`bot_commands`). A supergroup's is already fetched for the header;
    /// a basic group's is fetched here, once, when the chat opens.
    pub(crate) fn maybe_fetch_group_bot_commands(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let Some(chat_id) = self.session.open_chat_id() else {
            return Ok(());
        };
        if !matches!(
            self.session.group_commands_key(chat_id),
            Some(crate::state::GroupCommandsKey::BasicGroup(_))
        ) {
            return Ok(());
        }
        self.fetch_basic_group_members(chat_id).map(|_| ())
    }

    /// Slice B2: `sendBotStartMessage` (schema 1.8.67, line 12216) — what
    /// the START button and "Restart bot" send. `parameter` is the
    /// `internalLinkTypeBotStart.start_parameter` (line 9399); empty for
    /// a plain restart. When the chat is fully blocked, unblocks first
    /// (Telegram X `MessagesController.ACTION_BOT_START` likewise
    /// unblocks before the send). Unlike TGX, the start is queued without
    /// waiting for the unblock result; a refused unblock surfaces via
    /// `chat_action_error` and the start fails closed.
    pub fn send_bot_start_message(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
        parameter: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::SendBotStartMessage;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        // Slice B2: on a fully-blocked bot chat the start message would
        // fail; unblock first so the send lands (no-op on unblocked or
        // non-private chats).
        if self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.blocked)
        {
            self.set_chat_user_blocked(chat_id, false)?;
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self.sender.send_json(&send_bot_start_message_request(
            extra,
            bot_user_id,
            chat_id.0,
            parameter,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Slice B2: `getBotSimilarBots` (schema 1.8.67, line 11640) for the
    /// similar-bots section of the bot profile. Fires once per bot
    /// (deduped by `Session::similar_bots` and in-flight purpose);
    /// response `users` lands via the reducer by `user_id`.
    pub fn fetch_similar_bots(
        &mut self,
        bot_user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Asked once: an answer or a request in flight is not asked again,
        // a refused one is.
        if self
            .session
            .bots
            .similar_bots
            .get(&bot_user_id)
            .is_some_and(|fetch| !fetch.can_ask())
        {
            return Ok(None);
        }
        let purpose = RequestPurpose::GetBotSimilarBots;
        let extra = self.session.request_for_user(purpose, bot_user_id);
        if let Err(err) = self
            .sender
            .send_json(&get_bot_similar_bots(extra, bot_user_id))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        // The section is loading from the moment the request is out; its
        // answer or its refusal ends the stage.
        let fetch = self
            .session
            .bots
            .similar_bots
            .entry(bot_user_id)
            .or_default();
        fetch.begin_with(extra);
        Ok(Some(extra))
    }

    /// Slice B2: "Restart bot" — clear the chat's history (`deleteChatHistory`,
    /// schema line 11845, kept in the chat list, `revoke: false`), then
    /// send `sendBotStartMessage` with an empty parameter. The clear is
    /// confirm-gated in the UI (both calls fail closed: a send failure
    /// leaves the request bookkeeping clean).
    pub fn restart_bot(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if self.clear_chat_history(chat_id, false)?.is_none() {
            return Ok(None);
        }
        self.send_bot_start_message(chat_id, bot_user_id, "")
    }

    /// Slice CL3: `setMessageSenderBlockList` (TDLib 1.8.67, schema line
    /// 14492) for a private/secret chat's peer (schema:3674); `block =
    /// false` passes null `block_list` to unblock (TGX
    /// `Tdlib.unblockSender`). Returns `Ok(None)` when the chat isn't a
    /// private/secret chat or is the user's own chat. The new state
    /// arrives via `updateChatBlockList`.
    pub fn set_chat_user_blocked(
        &mut self,
        chat_id: ChatId,
        block: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let user_id = match self.session.chats.get(&chat_id.0).map(|chat| &chat.kind) {
            Some(ChatKind::Private { user_id }) | Some(ChatKind::Secret { user_id, .. }) => {
                user_id.0
            }
            _ => return Ok(None),
        };
        if self.session.my_user_id.is_some_and(|me| me == user_id) {
            return Ok(None);
        }
        let purpose = RequestPurpose::Users(UsersPurpose::SetMessageSenderBlockList { block });
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&set_message_sender_block_list(extra, user_id, block))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase 3.2: send a callback query for an inline keyboard button press
    /// (`getCallbackQueryAnswer`; TDLib answers with `callbackQueryAnswer`).
    /// Only real (non-pending) messages in a supported chat can be answered.
    pub fn send_callback_query(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        data: &[u8],
    ) -> Result<RequestId, ConnectSendError> {
        let extra =
            self.callback_query_extra(chat_id, message_id, RequestPurpose::GetCallbackQueryAnswer)?;
        let json = get_callback_query_answer(extra, chat_id, message_id, data);
        self.send_callback_press(
            extra,
            &json,
            chat_id,
            message_id,
            CallbackButtonKey::Data(data.to_vec()),
        )
    }

    /// B1: password-protected callback button —
    /// `callbackQueryPayloadDataWithPassword` (schema 1.8.67, line 7740).
    /// The caller drops the password right after the call.
    pub fn send_callback_query_with_password(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        password: &str,
        data: &[u8],
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.callback_query_extra(
            chat_id,
            message_id,
            RequestPurpose::GetCallbackQueryAnswerWithPassword,
        )?;
        let json =
            get_callback_query_answer_with_password(extra, chat_id, message_id, password, data);
        self.send_callback_press(
            extra,
            &json,
            chat_id,
            message_id,
            CallbackButtonKey::Data(data.to_vec()),
        )
    }

    /// B1: game button — `callbackQueryPayloadGame` with the `game.short_name`
    /// from the message's `messageGame` content (schema 1.8.67, line 7743).
    pub fn send_game_callback_query(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        game_short_name: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self.callback_query_extra(
            chat_id,
            message_id,
            RequestPurpose::GetCallbackQueryAnswerGame,
        )?;
        let json = get_callback_query_answer_game(extra, chat_id, message_id, game_short_name);
        self.send_callback_press(extra, &json, chat_id, message_id, CallbackButtonKey::Game)
    }

    /// Slice bots-games: `getGameHighScores` (TDLib 1.8.67,
    /// `schema/td_api.tl:13174`). The message id is stamped on the pending
    /// request (`request_for_message`) so the answer lands in the right
    /// scores panel.
    pub fn send_game_high_scores(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        user_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            self.session
                .bots
                .game_scores
                .entry((chat_id.0, message_id.0))
                .or_default()
                .fail(crate::lang::tr(
                    crate::lang::keys::Q_MISC_COULDNT_LOAD_THE_SCORES,
                ));
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request_for_message(
            RequestPurpose::GetGameHighScores,
            chat_id,
            message_id,
        );
        let json = get_game_high_scores(extra, chat_id, message_id, user_id);
        // The panel waits for this request's answer and no other.
        let scores = self
            .session
            .bots
            .game_scores
            .entry((chat_id.0, message_id.0))
            .or_default();
        scores.begin_with(extra);
        let sent = self.send_json_request(extra, &json);
        if sent.is_err()
            && let Some(scores) = self
                .session
                .bots
                .game_scores
                .get_mut(&(chat_id.0, message_id.0))
        {
            scores.fail(crate::lang::tr(
                crate::lang::keys::Q_MISC_COULDNT_LOAD_THE_SCORES,
            ));
        }
        sent
    }

    /// Slice bots-games: `sendMessage` + `inputMessageGame` (TDLib 1.8.67,
    /// line 6156) — send the bot's game to the chat. Not supported in
    /// channels or secret chats; the driver pre-checks the same way the
    /// other `sendMessage` paths do. Rides `RequestPurpose::SendMessage`
    /// so the optimistic row flows through the normal send path.
    pub fn send_game_message(
        &mut self,
        chat_id: ChatId,
        bot_user_id: i64,
        game_short_name: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported() && chat.can_post());
        if !can_post {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let topic_id = self.send_topic(chat_id);
        let json = send_game_request(extra, chat_id, topic_id, bot_user_id, game_short_name);
        let json = self.thread_routed(chat_id, json);
        self.send_json_request(extra, &json)
    }

    /// The session holds one login-URL press, which the answer reads: a
    /// second button waits until the first one's answer is taken.
    fn refuse_login_url_overlap(&self) -> Result<(), ConnectSendError> {
        match &self.session.bots.login_url {
            LoginUrlStage::Idle => Ok(()),
            // A press whose request is gone from the session (lost with a
            // reconnect) will never be answered: it does not block the next.
            LoginUrlStage::Asking { request, .. }
                if !self.session.requests.pending.contains_key(&request.0) =>
            {
                Ok(())
            }
            LoginUrlStage::Asking { .. } | LoginUrlStage::Answered { .. } => {
                Err(ConnectSendError::InvalidRequest)
            }
        }
    }

    /// B1: resolve a login-URL button (`getLoginUrlInfo`, schema 1.8.67,
    /// line 12985). `fallback_url` is the button's raw URL, kept in the
    /// session so a TDLib error degrades to a plain URL-button press.
    pub fn send_login_url_info(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        button_id: i64,
        fallback_url: &str,
    ) -> Result<RequestId, ConnectSendError> {
        self.refuse_login_url_overlap()?;
        let extra =
            self.callback_query_extra(chat_id, message_id, RequestPurpose::GetLoginUrlInfo)?;
        let context = LoginUrlRequest {
            chat_id,
            message_id,
            button_id,
            raw_url: fallback_url.to_string(),
            from_agent: crate::agent::ui_driver::guard::injecting(),
        };
        let json = get_login_url_info(extra, chat_id, message_id, button_id);
        // The press is recorded once the request went out.
        let sent = self.send_json_request(extra, &json)?;
        self.session.bots.login_url = LoginUrlStage::asking(sent, context);
        Ok(sent)
    }

    /// B1: the authorized URL after the user consented to a
    /// `loginUrlInfoRequestConfirmation` (`getLoginUrl`, schema 1.8.67,
    /// line 12993; TGX `TGInlineKeyboard` does exactly this). `fallback_url`
    /// is the button's raw URL, used when TDLib errors.
    pub fn send_login_url(
        &mut self,
        request: &LoginUrlRequest,
        allow_write_access: bool,
    ) -> Result<RequestId, ConnectSendError> {
        self.refuse_login_url_overlap()?;
        let extra = self.callback_query_extra(
            request.chat_id,
            request.message_id,
            RequestPurpose::GetLoginUrl,
        )?;
        let context = LoginUrlRequest {
            from_agent: request.from_agent || crate::agent::ui_driver::guard::injecting(),
            ..request.clone()
        };
        let json = get_login_url(
            extra,
            request.chat_id,
            request.message_id,
            request.button_id,
            allow_write_access,
        );
        let sent = self.send_json_request(extra, &json)?;
        self.session.bots.login_url = LoginUrlStage::asking(sent, context);
        Ok(sent)
    }

    /// B1: `deleteChatReplyMarkup` after a one-time custom keyboard was used
    /// (schema 1.8.67, line 13183). Best-effort: the local keyboard hides
    /// regardless of the answer.
    pub fn delete_chat_reply_markup(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::DeleteChatReplyMarkup, Some(chat_id));
        let json = delete_chat_reply_markup_request(extra, chat_id, message_id);
        self.send_json_request(extra, &json)
    }

    /// Fetch the open chat's keyboard message when TDLib names one
    /// (`chat.reply_markup_message_id`) that is outside the loaded history,
    /// so the bot keyboard shows without scrolling to it.
    pub(crate) fn maybe_fetch_reply_markup(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let Some(chat_id) = self.session.open_chat_id() else {
            return Ok(());
        };
        let Some(message_id) = self.session.reply_markup_message_to_fetch(chat_id) else {
            return Ok(());
        };
        let purpose = RequestPurpose::GetChatReplyMarkupMessage;
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(());
        }
        let extra = self.session.request(purpose, Some(chat_id));
        self.session.begin_reply_markup_fetch(chat_id, extra);
        let sent = self.send_json_request(extra, &get_message(extra, chat_id, message_id));
        if sent.is_err() {
            self.session.fail_reply_markup_fetch(chat_id, extra);
        }
        sent.map(|_| ())
    }

    /// `getRecentInlineBots`, once per session, when the user types "@".
    pub fn maybe_fetch_recent_inline_bots(&mut self) -> Result<(), ConnectSendError> {
        // Asked once: a request out or an answer waits, a failed ask goes
        // out again with the next "@".
        if !self.chats_path_active()
            || !self
                .session
                .bots
                .reply_keyboards
                .recent_inline_bots
                .can_ask()
        {
            return Ok(());
        }
        let extra = self
            .session
            .request(RequestPurpose::GetRecentInlineBots, None);
        let recent = &mut self.session.bots.reply_keyboards.recent_inline_bots;
        recent.begin_with(extra);
        let sent = self.send_json_request(extra, &get_recent_inline_bots(extra));
        if sent.is_err() {
            self.session.bots.reply_keyboards.recent_inline_bots.failed(
                Some(extra),
                "not sent",
                false,
            );
        }
        sent.map(|_| ())
    }

    /// `shareUsersWithBot` after the user confirmed the picked users.
    pub fn share_users_with_bot(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        button_id: i32,
        user_ids: &[i64],
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || user_ids.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ShareWithBot, Some(chat_id));
        let json = share_users_with_bot(extra, chat_id, message_id, button_id, user_ids);
        self.send_json_request(extra, &json)
    }

    /// `shareChatWithBot` after the user confirmed the picked chat.
    pub fn share_chat_with_bot(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        button_id: i32,
        shared_chat_id: ChatId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::ShareWithBot, Some(chat_id));
        let json = share_chat_with_bot(extra, chat_id, message_id, button_id, shared_chat_id);
        self.send_json_request(extra, &json)
    }

    /// Shared gate for callback-query sends: real (non-pending) messages in
    /// a supported chat. Returns the reserved `@extra`.
    /// Send a callback query and remember the button it came from, so the
    /// button shows it is waiting until the request ends.
    fn send_callback_press(
        &mut self,
        extra: RequestId,
        json: &str,
        chat_id: ChatId,
        message_id: MessageId,
        button: CallbackButtonKey,
    ) -> Result<RequestId, ConnectSendError> {
        let sent = self.send_json_request(extra, json)?;
        self.session.note_callback_press(CallbackPress {
            request: extra,
            chat_id,
            message_id,
            button,
        });
        Ok(sent)
    }

    pub(crate) fn callback_query_extra(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        purpose: RequestPurpose,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(message) = self.session.loaded_message(chat_id, message_id) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if message.pending() || message.id.0 <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        Ok(self.session.request(purpose, Some(chat_id)))
    }

    /// Bots slice: `getInlineQueryResults` (TDLib 1.8.67, line 13019).
    /// `offset` is "" for the first chunk, the loaded page's
    /// `next_offset` for the next. No-op while a request is in flight for
    /// the (chat, bot) pair. A first page marks the single slot `Loading`
    /// (a re-query replaces it); pagination leaves the loaded page.
    pub fn inline_query(
        &mut self,
        bot_user_id: i64,
        chat_id: ChatId,
        query: &str,
        offset: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let first_page = offset.is_empty();
        let slot = self
            .session
            .bots
            .inline_query
            .as_ref()
            .filter(|slot| slot.chat_id == chat_id && slot.bot_user_id == bot_user_id);
        // One request at a time for the (chat, bot) pair, whatever the page;
        // a next page needs the loaded page it continues, not asked twice
        // for an offset that failed. The slot waits only while its request
        // is still out: one that left the registry unanswered is over, and
        // the next query replaces the slot.
        if slot
            .and_then(|slot| slot.fetch.request())
            .is_some_and(|request| self.session.requests.get(request).is_some())
        {
            return Ok(None);
        }
        if !first_page {
            let continues = slot.is_some_and(|slot| {
                matches!(
                    &slot.fetch,
                    InlineQueryFetch::Loaded { next_offset, more, .. }
                        if next_offset == offset
                            && !matches!(more, InlineMore::Failed { offset: failed } if failed == offset)
                )
            });
            if !continues {
                return Ok(None);
            }
        }
        let extra = self.session.request(
            RequestPurpose::Bots(BotsPurpose::GetInlineQueryResults {
                chat_id,
                bot_user_id,
                first_page,
            }),
            Some(chat_id),
        );
        let json = get_inline_query_results(extra, bot_user_id, chat_id, query, offset);
        // The slot changes once the request went out: a refused send leaves
        // the previous query's results where they were.
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            return Err(err);
        }
        if first_page {
            self.session.bots.inline_query = Some(InlineQuerySlot {
                chat_id,
                bot_user_id,
                query: query.to_string(),
                fetch: InlineQueryFetch::Loading { request: extra },
            });
        } else if let Some(InlineQuerySlot {
            fetch: InlineQueryFetch::Loaded { more, .. },
            ..
        }) = self.session.bots.inline_query.as_mut()
        {
            *more = InlineMore::Asking { request: extra };
        }
        Ok(Some(extra))
    }

    /// Bots slice: resolve `@botname` → bot user id via `searchPublicChat`
    /// (schema 1.8.67, line 11603). Sets the username's entry to `Resolving`
    /// under this request; the answer (or error) resolves it in
    /// `Session::apply`, and only that request does. A local
    /// user-cache hit short-circuits: the caller should check
    /// `session.users` first and skip this when the username is known.
    pub fn resolve_inline_bot(
        &mut self,
        username: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::Bots(BotsPurpose::ResolveInlineBot), None);
        self.session
            .bots
            .set_inline_bot(InlineBotResolve::Resolving {
                username: username.to_string(),
                request: extra,
            });
        let json = search_public_chat(extra, username);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.bots.set_inline_bot(InlineBotResolve::Failed {
                    username: username.to_string(),
                    reason: "could not look up the bot".to_string(),
                });
                Err(err)
            }
        }
    }

    /// Bots slice: send the picked inline result via
    /// `sendInlineQueryResultMessage` (schema 1.8.67, line 12226).
    /// `hide_via_bot` is false (TGX default); the schema always clears
    /// the chat draft on send, so the caller clears the composer first.
    /// Response is the sent `message`.
    pub fn send_inline_query_result(
        &mut self,
        chat_id: ChatId,
        query_id: i64,
        result_id: &str,
        reply_to: Option<SendReply>,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::SendInlineQueryResult, Some(chat_id));
        let place = self.send_place(chat_id);
        let json = send_inline_query_result_message(
            extra,
            chat_id,
            place.topic,
            reply_to,
            query_id,
            result_id,
            false,
        );
        let json = self.place_routed(chat_id, &place, json);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }
}

impl<S: JsonSender> ConnectDriver<S> {
    pub fn stop_pending_bot_message(
        &mut self,
        chat_id: ChatId,
        topic_id: i32,
        draft_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || topic_id < 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session
            .expire_pending_bot_messages(crate::state::unix_ms_now());
        let Some(draft) = self
            .session
            .messages
            .pending_bot_messages
            .get(&(chat_id.0, topic_id))
        else {
            return Ok(None);
        };
        if draft.draft_id != draft_id || !draft.can_stop() {
            return Ok(None);
        }
        let purpose = RequestPurpose::Bots(BotsPurpose::StopPendingMessage { topic_id, draft_id });
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        if let Err(err) = self
            .sender
            .send_json(&crate::telegram::requests::stop_pending_message(
                extra,
                chat_id,
                (topic_id > 0).then(|| crate::ids::TopicId::forum(topic_id)),
                draft_id,
            ))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        // Stopping again: the last refusal no longer stands.
        if let Some(draft) = self
            .session
            .messages
            .pending_bot_messages
            .get_mut(&(chat_id.0, topic_id))
            .filter(|draft| {
                matches!(
                    draft.stop,
                    crate::state::BotStopStage::Streaming { .. }
                        | crate::state::BotStopStage::Failed
                )
            })
        {
            draft.stop = crate::state::BotStopStage::Stopping(extra);
        }
        Ok(Some(extra))
    }
}
