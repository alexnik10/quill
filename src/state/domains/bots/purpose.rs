//! Request purposes for bots: inline queries, callback buttons, commands, games and login URLs.
use crate::state::request_purpose::flat_purposes;
use crate::state::*;

/// In-flight requests for bots: inline queries, callback buttons, commands, games and login URLs; wrapped as
/// [`RequestPurpose::Bots`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotsPurpose {
    /// `getUser` for a bot named in a group's `bot_commands` that the
    /// session does not know yet; the answer fills the `/` menu.
    GroupBotUser,
    StopPendingMessage {
        topic_id: i32,
        draft_id: i64,
    },
    /// Bots slice: `getInlineQueryResults` (schema 1.8.67, line 13019).
    /// Response is `inlineQueryResults`; the single active fetch lives in
    /// `Session::inline_query` (the composer has one active query).
    GetInlineQueryResults {
        chat_id: ChatId,
        bot_user_id: i64,
        first_page: bool,
    },
    /// Bots slice: `searchPublicChat` for `@botname` → bot user id
    /// resolution (schema 1.8.67, line 11603). Response is `chat`; the
    /// outcome lands on the `BotsState::inline_bots` entry whose
    /// `InlineBotResolve::Resolving` holds this request.
    ResolveInlineBot,
    /// Bots slice: `sendInlineQueryResultMessage` (schema 1.8.67, line
    /// 12226). Response is the sent `message`; failures surface through
    /// the normal message-send failure path.
    SendInlineQueryResult,
    /// `getCommands` for a bot's global (default) command scope (Phase
    /// 3.3). Response is `botCommands`; the user id is resolved from the
    /// request's chat. The schema annotates the method "for bots only",
    /// so a user session gets an `error` answer — absorbed silently, no
    /// retry loop.
    GetCommands,
    /// `getCallbackQueryAnswer` for an inline keyboard callback-button press
    /// (Phase 3.2). Response is `callbackQueryAnswer`; the answer is shown
    /// via the transient status line (URL answers open in the OS browser).
    GetCallbackQueryAnswer,
    /// B1: `getCallbackQueryAnswer` with
    /// `callbackQueryPayloadDataWithPassword` (password-protected button).
    /// A 400 answer surfaces as "wrong 2-step password" instead of the
    /// generic callback note.
    GetCallbackQueryAnswerWithPassword,
    /// B1: `getCallbackQueryAnswer` with `callbackQueryPayloadGame` (game
    /// button); the answer URL (if any) opens the game in the OS browser.
    GetCallbackQueryAnswerGame,
    /// Slice bots-games: `getGameHighScores` after a Scores press.
    /// Response is `gameHighScores`; the panel shows a loading row until
    /// it lands, and an error closes the panel with a status note.
    GetGameHighScores,
    /// B1: `getLoginUrlInfo` for a login-URL button press. Response is
    /// `loginUrlInfo*`; on error the button degrades to a plain URL button
    /// (schema 1.8.67 doc on `getLoginUrl`).
    GetLoginUrlInfo,
    /// B1: `getLoginUrl` after the user consented to a
    /// `loginUrlInfoRequestConfirmation`. Response is `httpUrl`; on error
    /// the button degrades to a plain URL button (schema 1.8.67 doc on
    /// `getLoginUrl`).
    GetLoginUrl,
    /// B1: `deleteChatReplyMarkup` after a one-time custom keyboard is used
    /// (schema 1.8.67, line 13183).
    DeleteChatReplyMarkup,
    /// Slice B2: `sendBotStartMessage` (schema 1.8.67, line 12216) from
    /// the START button / "Restart bot". Response is the sent `message`.
    SendBotStartMessage,
    /// Slice B2: `getBotSimilarBots` (schema 1.8.67, line 11640) for the
    /// similar-bots section of the bot profile. Response is `users`;
    /// the bot ids land in `Session::similar_bots` (keyed by the pending
    /// request's `user_id`).
    GetBotSimilarBots,
    /// `getMessage` for `chat.reply_markup_message_id` when that message is
    /// not in the loaded history; the `message` answer feeds the chat's
    /// reply keyboard.
    GetChatReplyMarkupMessage,
    /// `shareUsersWithBot` / `shareChatWithBot` / `sharePhoneNumber`
    /// (schema 1.8.67, lines 13001 / 13010 / 14584). Response is `ok`.
    ShareWithBot,
    /// `getRecentInlineBots` (schema 1.8.67, line 14776). Response is
    /// `users`.
    GetRecentInlineBots,
    /// Mini apps (docs/decisions/codex-miniapp-webview.md). The open calls
    /// answer `webAppInfo` / `webAppUrl` / `mainWebApp`; the context of
    /// the launch waits in `Session::web_apps.pending`.
    OpenWebApp {
        bot_user_id: i64,
    },
    GetWebAppUrl {
        bot_user_id: i64,
    },
    GetMainWebApp {
        bot_user_id: i64,
    },
    GetWebAppLinkUrl {
        bot_user_id: i64,
    },
    /// `searchWebApp` for a `t.me/bot/app` link; answers `foundWebApp`.
    SearchWebApp {
        bot_user_id: i64,
    },
    CloseWebApp,
    SendWebAppData,
    /// `canBotSendMessages`: ok, or 404 when consent is needed.
    CanBotSendMessages {
        bot_user_id: i64,
    },
    AllowBotToSendMessages {
        bot_user_id: i64,
    },
    /// `sendMessage` with the person's own contact, answering a mini app's
    /// `web_app_request_phone`; the outcome lands in `web_apps.phone_share`.
    SharePhoneWithMiniApp {
        bot_user_id: i64,
    },
    /// `toggleBotCanManageEmojiStatus`: the profile's "Emoji Status" switch
    /// or a mini app's access request. `allowed` is what was asked for.
    ToggleBotEmojiStatusAccess {
        bot_user_id: i64,
        allowed: bool,
    },
    GetAttachmentMenuBot {
        bot_user_id: i64,
    },
    ToggleBotInAttachmentMenu {
        bot_user_id: i64,
        added: bool,
    },
    /// `getGrossingWebAppBots` for the Apps tab; answers `foundUsers`.
    GetGrossingWebAppBots,
    /// `sendWebAppCustomRequest`; the app's `req_id` waits in
    /// `Session::web_apps.custom_requests`.
    SendWebAppCustomRequest,
    /// `setMessageSenderBotVerification` / `removeMessageSenderBotVerification`
    /// from the owner's "Verify Accounts" list. Response is `ok`.
    SetMessageSenderBotVerification,
    RemoveMessageSenderBotVerification,
    /// `getBotName` (`about` false) or `getBotInfoShortDescription` (`about`
    /// true) for the owner's edit dialog; answers `text`.
    GetBotEditText {
        bot_user_id: i64,
        about: bool,
    },
    /// `setBotName`, `setBotInfoShortDescription` and `setBotProfilePhoto`
    /// from the edit dialog. Response is `ok`.
    SetBotName {
        bot_user_id: i64,
    },
    SetBotAbout {
        bot_user_id: i64,
    },
    SetBotPhoto {
        bot_user_id: i64,
    },
    /// `checkBotUsername` for the create dialog (the dialog's check stage
    /// holds the request). Answers `checkChatUsernameResult*`.
    CheckBotUsername,
    /// `createBot` (the create stage holds the request); answers the new
    /// `user`.
    CreateBot,
    /// `getWidgetQueryAnswer` for a widget's query; the message rides the
    /// pending request (`request_for_message`). The answer or the failure
    /// lands in `bots.widget_answers` under the request.
    GetWidgetQueryAnswer,
    /// `getWidgetPublicData` for an on-screen widget that asked to poll.
    GetWidgetPublicData,
    /// `getBotProfileWidgetQueryAnswer` (TDLib 1.8.72) for a bot profile
    /// widget's query; the bot user id rides the pending request
    /// (`request_for_user`).
    GetBotProfileWidgetQueryAnswer,
    /// `getBotProfileWidgetPublicData` (TDLib 1.8.72) for an on-screen bot
    /// profile widget that asked to poll.
    GetBotProfileWidgetPublicData,
    /// `inviteUsersToBot` (TDLib 1.8.71) from the "Invite to Bot" box,
    /// whose `Sending` stage holds the request. Response is `ok`; a
    /// refusal lands in `bots.invite_refusals` under the request.
    InviteUsersToBot,
}

flat_purposes!(Bots(BotsPurpose) {
    SendInlineQueryResult,
    GetCommands,
    GetCallbackQueryAnswer,
    GetCallbackQueryAnswerWithPassword,
    GetCallbackQueryAnswerGame,
    GetGameHighScores,
    GetLoginUrlInfo,
    GetLoginUrl,
    DeleteChatReplyMarkup,
    SendBotStartMessage,
    GetBotSimilarBots,
    GetChatReplyMarkupMessage,
    ShareWithBot,
    GetRecentInlineBots,
    CloseWebApp,
    SendWebAppData,
    GetGrossingWebAppBots,
    SendWebAppCustomRequest,
    SetMessageSenderBotVerification,
    RemoveMessageSenderBotVerification,
    InviteUsersToBot,
});
