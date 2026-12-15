//! Request purposes for chat-level look and actions: backgrounds, themes, deep links, action bar.
use crate::state::request_purpose::flat_purposes;

/// In-flight requests for chat-level look and actions: backgrounds, themes, deep links, action bar; wrapped as
/// [`RequestPurpose::Chats`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatsPurpose {
    /// `parity:platform-deep-links`: `getDeepLinkInfo` for a launch-time
    /// `t.me` / `tg:` link (schema 1.8.67, line 16189). The answer lands
    /// in `Session::deep_link`; only the request the flow's stage waits for
    /// ([`DeepLinkState::request`]) settles it.
    DeepLinkInfo,
    /// `getInternalLinkType` for a link the local parsers do not cover
    /// (`parity:deeplink-internal-link-type`). Same slot as
    /// [`Self::DeepLinkInfo`] (`ResolvingInfo`).
    DeepLinkInternalType,
    /// `parity:platform-deep-links`: deep-link follow-up resolving to a
    /// chat (`searchPublicChat` / `createPrivateChat` / `getChat`). The
    /// `chat` answer is picked up in `apply_update_new_chat` and opens
    /// via `ChatReady`.
    DeepLinkResolve,
    /// Check an invite without joining; answer becomes a guarded preview.
    DeepLinkCheckInvite,
    /// `parity:platform-deep-links`: explicitly confirmed `joinChatByInviteLink`
    /// (schema 1.8.67, line 14166); answer is a `chatJoinResult`.
    DeepLinkJoin,
    /// Slice CL3: `reportChat` (schema 1.8.67, line 15693). Response is
    /// `ReportChatResult`; `Ok` reports the chat, any other variant
    /// surfaces as "more info required" (never success).
    ReportChat,
    /// Batch 8: `removeChatActionBar` (the bar's close button). Response
    /// is `ok`; the bar is dropped optimistically.
    RemoveChatActionBar,
    /// `markChatAsNotSpam` (TDLib 1.8.72), the auto-spam bar's "Not spam".
    /// Response is `ok`; `updateChatIsMarkedAsSpam` drops the mark. Held
    /// per chat in `ChatsState::not_spam_asks` until it is answered.
    MarkChatAsNotSpam,
    /// `toggleBusinessConnectedBotChatIsPaused` from the business bot bar.
    /// Response is `ok`; `updateChatBusinessBotManageBar` follows.
    ToggleBusinessBotPaused,
    /// `removeBusinessConnectedBotFromChat` from the bar's menu.
    RemoveBusinessBotFromChat,
    /// Slice CL2: `createPrivateChat` for Saved Messages (schema
    /// 1.8.67, line 9590 — "Call createPrivateChat with
    /// getOption("my_id") and open the chat"). The `chat` answer opens
    /// the chat.
    CreatePrivateChat,
    /// `createPrivateChat` for a bot whose profile is open, so its commands
    /// and Report work on the first tap. The chat joins the session but is
    /// not opened.
    EnsurePrivateChat,
    /// `getInstalledBackgrounds` for a theme. Response is `backgrounds`
    /// (`ChatsState::installed_backgrounds`, under `for_dark_theme`).
    GetInstalledBackgrounds { for_dark_theme: bool },
    /// `setDefaultBackground`. Response is `background`
    /// (`Session::default_backgrounds`) under `for_dark_theme`, the theme this
    /// request was sent for.
    SetDefaultBackground { for_dark_theme: bool },
    /// `deleteDefaultBackground`. Response is `ok`; the wallpaper leaves
    /// `default_backgrounds` when it arrives.
    DeleteDefaultBackground { for_dark_theme: bool },
    /// `removeInstalledBackground`. Response is `ok`; the entry leaves the
    /// list when it arrives.
    RemoveInstalledBackground { background_id: i64 },
    /// `setDefaultBackground` with a local image (`inputBackgroundLocal`).
    /// Response is `background`, stored like `SetDefaultBackground`.
    SetDefaultBackgroundLocal { for_dark_theme: bool },
    /// `searchBackground` for a `bg/` link. Response is `background`
    /// (`ChatsState::background_search`).
    SearchBackground,
    /// `setChatBackground`. Response is `ok`; `updateChatBackground`
    /// carries the new wallpaper.
    SetChatBackground,
    /// `deleteChatBackground`. Response is `ok`; the wallpaper leaves the
    /// chat when it arrives.
    DeleteChatBackground,
    /// `setChatTheme`. Response is `ok`; `updateChatTheme` carries it.
    SetChatTheme,
    /// `getBackgroundUrl` for the wallpaper preview's Share. Response is
    /// `httpUrl`, taken by the preview that asked
    /// (`Session::chats_state.background_answers`, keyed by request).
    GetBackgroundUrl,
    /// `setChatAccentColor`: a channel's name color and reply icon.
    /// Response is `ok`; `updateChatAccentColors` carries the result.
    SetChatAccentColor,
    /// `setChatProfileAccentColor`: profile color and icon of a channel or
    /// supergroup. Response is `ok`; `updateChatAccentColors` follows.
    SetChatProfileAccentColor,
    /// `setChatEmojiStatus`. Response is `ok`; `updateChatEmojiStatus`
    /// follows.
    SetChatEmojiStatus,
}

flat_purposes!(Chats(ChatsPurpose) {
    ReportChat,
    RemoveChatActionBar,
    MarkChatAsNotSpam,
    ToggleBusinessBotPaused,
    RemoveBusinessBotFromChat,
    CreatePrivateChat,
    EnsurePrivateChat,
    SearchBackground,
    SetChatBackground,
    DeleteChatBackground,
    SetChatTheme,
    GetBackgroundUrl,
    SetChatAccentColor,
    SetChatProfileAccentColor,
    SetChatEmojiStatus,
});
