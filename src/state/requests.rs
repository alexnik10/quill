//! Request plumbing: errors, registry, forwarding and payment flights.
use super::*;
use crate::clock::Instant;
use std::time::Duration;

/// How long a sweepable request may stay unanswered before the periodic
/// sweep drops it (R5). TDLib answers every request (even offline ones
/// wait for the network), so a minute with a ready connection means the
/// answer is lost.
pub const PENDING_REQUEST_TTL: Duration = Duration::from_secs(60);

/// Slice A2: which 2FA management request a `PasswordStateOp` purpose
/// carries. Used for honest per-action error lines and for the driver's
/// single-in-flight gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordOp {
    /// `getPasswordState` — initial / refresh fetch.
    Fetch,
    /// `setPassword` with a new password (empty old = first-time enable).
    SetPassword,
    /// `setPassword` with an empty new password (disable).
    DisablePassword,
    /// `setRecoveryEmailAddress`.
    SetRecoveryEmail,
    /// `resendRecoveryEmailAddressCode`.
    ResendCode,
    /// `cancelRecoveryEmailAddressVerification`.
    AbortEmailSetup,
    /// Batch 6: `checkRecoveryEmailAddressCode` (confirm the pending
    /// recovery email with the emailed code).
    CheckEmailCode,
    /// Batch 6: `requestPasswordRecovery` ("Forgot password?"). Answers
    /// `emailAddressAuthenticationCodeInfo`.
    RequestRecoveryCode,
    /// `checkPasswordRecoveryCode`: verify emailed code before `recoverPassword`.
    CheckRecoveryCode,
    /// Batch 6: `recoverPassword` with the emailed recovery code.
    RecoverPassword,
    /// Batch 6: `resetPassword` (7-day wait). Answers
    /// `resetPasswordResult*`.
    ResetPassword,
    /// Batch 6: `cancelPasswordReset`. Answers `ok`.
    CancelPasswordReset,
    /// Batch 6: `setLoginEmailAddress` / `resendLoginEmailAddressCode`.
    /// Answer `emailAddressAuthenticationCodeInfo`.
    SetLoginEmail,
    /// Batch 6: `checkLoginEmailAddressCode`. Answers `ok`.
    CheckLoginEmailCode,
}

impl PasswordOp {
    /// Past-tense action label for honest error lines, e.g.
    /// "Could not change the two-step password (error 400)".
    pub(crate) fn action_label(self) -> &'static str {
        match self {
            PasswordOp::Fetch => crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_FETCH),
            PasswordOp::SetPassword => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_SET_PASSWORD)
            }
            PasswordOp::DisablePassword => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_DISABLE_PASSWORD)
            }
            PasswordOp::SetRecoveryEmail => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_SET_RECOVERY_EMAIL)
            }
            PasswordOp::ResendCode => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_RESEND_CODE)
            }
            PasswordOp::AbortEmailSetup => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_ABORT_EMAIL_SETUP)
            }
            PasswordOp::CheckEmailCode => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_CHECK_EMAIL_CODE)
            }
            PasswordOp::RequestRecoveryCode => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_REQUEST_RECOVERY_CODE)
            }
            PasswordOp::CheckRecoveryCode => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_CHECK_RECOVERY_CODE)
            }
            PasswordOp::RecoverPassword => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_RECOVER_PASSWORD)
            }
            PasswordOp::ResetPassword => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_RESET_PASSWORD)
            }
            PasswordOp::CancelPasswordReset => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_CANCEL_PASSWORD_RESET)
            }
            PasswordOp::SetLoginEmail => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_SET_LOGIN_EMAIL)
            }
            PasswordOp::CheckLoginEmailCode => {
                crate::lang::tr(crate::lang::keys::Q_OPS_ERR_ACTION_CHECK_LOGIN_EMAIL_CODE)
            }
        }
    }
}

impl RequestPurpose {
    /// Mutations that only guard local UI state and are dropped by the sweep
    /// when TDLib never answers. Unlike [`Self::is_sweepable`] lookups they
    /// are user actions, so their errors still surface. Your own group-call
    /// mute toggle is the one: while it is pending, own-row updates are held
    /// back from `is_muted_self`, which would otherwise stay frozen forever.
    pub fn is_swept_without_error(self) -> bool {
        matches!(
            self,
            RequestPurpose::Calls(CallsPurpose::ToggleGroupCallParticipantMute { .. })
        )
    }

    /// R5: whether an unanswered request of this purpose may be dropped by
    /// the periodic sweep. Only dedupe-guarded lookups (history pages,
    /// searches, shared media, per-entity info) qualify: dropping them
    /// frees the guard so the next attempt can go out. Downloads, uploads,
    /// calls, auth and every mutation answer on their own schedule (or are
    /// meaningful whenever they land), so they are never swept.
    pub fn is_sweepable(self) -> bool {
        matches!(
            self,
            RequestPurpose::GetHistory
                | RequestPurpose::GetHistoryAround
                | RequestPurpose::GetHistoryNewer
                | RequestPurpose::Messages(MessagesPurpose::LocateJump)
                | RequestPurpose::Threads(ThreadsPurpose::GetViewAround)
                | RequestPurpose::Threads(ThreadsPurpose::GetThreadAround { .. })
                | RequestPurpose::GetSavedMessagesTopicHistory { .. }
                | RequestPurpose::GetTopicHistory
                | RequestPurpose::GetTopicHistoryNewer
                | RequestPurpose::GetMessageThreadHistory { .. }
                | RequestPurpose::SearchMessages
                | RequestPurpose::SearchChatMessages
                | RequestPurpose::SearchChatMessagesMore
                | RequestPurpose::SearchMessagesMore
                | RequestPurpose::SearchPublicPosts
                | RequestPurpose::SearchPublicPostsMore
                | RequestPurpose::SearchPublicMessagesByTag
                | RequestPurpose::GetRecommendedChats
                | RequestPurpose::CanTransferOwnership
                | RequestPurpose::SearchChats
                | RequestPurpose::SearchPublicChats
                | RequestPurpose::GetSharedMedia { .. }
                | RequestPurpose::Media(MediaPurpose::GetSharedMediaMore { .. })
                | RequestPurpose::Media(MediaPurpose::SearchDiskPausedDownloads)
                | RequestPurpose::GetPinnedMessages
                | RequestPurpose::Messages(MessagesPurpose::GetPinnedMessagesMore)
                // The composer's link chip and reply bar wait on these:
                // a lost one settles as a failure they draw and ask again.
                | RequestPurpose::GetLinkPreview
                // A story list's page: a lost one ends as a failure the
                // list waits out and pages again.
                | RequestPurpose::LoadDirectMessagesChatTopics
                | RequestPurpose::LoadActiveStories
                | RequestPurpose::LoadHiddenStories
                | RequestPurpose::Messages(MessagesPurpose::GetComposerReplyTarget { .. })
                // A reaction notification waits for it.
                | RequestPurpose::Messages(MessagesPurpose::GetReactedMessage)
                // Panels that draw "Loading" for these end in their error
                // state (with Retry) when the answer is lost.
                | RequestPurpose::Messages(MessagesPurpose::GetPollVoters { .. })
                | RequestPurpose::Messages(MessagesPurpose::GetPollVoteStatistics { .. })
                | RequestPurpose::GetChatStatistics
                | RequestPurpose::GetChatInviteLinkCounts
                | RequestPurpose::GetChatAdministrators
                | RequestPurpose::Groups(GroupsPurpose::GetAdminRights { .. })
                | RequestPurpose::Groups(GroupsPurpose::GetSupergroupMembers { .. })
                | RequestPurpose::Groups(GroupsPurpose::GetSupergroupMembersMore { .. })
                | RequestPurpose::Groups(GroupsPurpose::GetChatEventLog { .. })
                | RequestPurpose::Groups(GroupsPurpose::PollChatEventLog)
                | RequestPurpose::GetChatOwnerAfterLeaving
                | RequestPurpose::Bots(BotsPurpose::GetInlineQueryResults { .. })
                | RequestPurpose::GetUserFullInfo
                | RequestPurpose::GetSupergroupFullInfo
                | RequestPurpose::GetBasicGroupFullInfo
                | RequestPurpose::GetChatMember
                // A widget's public data poll: the widget stays "asking"
                // until it is settled, which polls again a period later.
                | RequestPurpose::Bots(
                    BotsPurpose::GetWidgetPublicData | BotsPurpose::GetBotProfileWidgetPublicData,
                )
        ) || self.is_style_preview_lookup()
    }
}

/// The code of the error a lost request settles with: HTTP's "Request
/// Timeout". It never came from TDLib; the domain handlers only read the
/// class (`Other`), so every purpose settles as an ordinary failed lookup.
pub(crate) const LOST_REQUEST_ERROR_CODE: i32 = 408;

pub fn is_auth_submit(purpose: RequestPurpose) -> bool {
    matches!(
        purpose,
        RequestPurpose::SetPhoneNumber
            | RequestPurpose::RegisterUser
            | RequestPurpose::SetAuthenticationEmail
            | RequestPurpose::CheckAuthenticationEmailCode
            | RequestPurpose::CheckAuthenticationCode
            | RequestPurpose::CheckAuthenticationPassword
            | RequestPurpose::ResendAuthenticationCode
            | RequestPurpose::RequestAuthenticationPasswordRecovery
            | RequestPurpose::CheckAuthenticationPasswordRecoveryCode
            | RequestPurpose::RecoverAuthenticationPassword
            | RequestPurpose::RequestQrCodeAuthentication
            | RequestPurpose::ResetAuthenticationEmail
    )
}

/// Classified TDLib error for an auth submit. Never includes the native message
/// (codes, passwords, and phone numbers live there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthRequestError {
    pub purpose: RequestPurpose,
    pub class: ErrorClass,
    /// Slice parity:platform-flood-errors — retry-after seconds from
    /// `TdError::flood_wait_secs`, so auth flood errors get the same
    /// countdown as other surfaces.
    pub flood_wait_secs: Option<u64>,
}

impl AuthRequestError {
    /// Slice parity:platform-flood-errors — the user-facing line. Flood
    /// errors with a known wait show the real countdown ("… try again in
    /// N seconds"); everything else is the static classified line.
    pub fn user_message(self) -> String {
        let base = self.base_message();
        match (self.class, self.flood_wait_secs) {
            (ErrorClass::Flood, Some(secs)) => {
                let base = base.trim_suffix(" — wait and try again");
                format!("{base} — try again in {secs} seconds")
            }
            _ => base.to_string(),
        }
    }

    fn base_message(self) -> &'static str {
        match (self.purpose, self.class) {
            // tdesktop `phoneSubmitFail` / `lng_bad_phone`,
            // `lng_error_phone_flood`; the banned number gets its own box.
            (_, ErrorClass::PhoneInvalid) => "Invalid phone number. Please try again.",
            (_, ErrorClass::PhoneBanned) => "This phone number is banned.",
            (_, ErrorClass::PhoneFlood) => {
                "You have deleted and re-created your account too many times recently. Please wait for a few days before signing up again."
            }
            (RequestPurpose::ResetAuthenticationEmail, ErrorClass::TaskAlreadyExists) => {
                "an email reset is already pending"
            }
            (RequestPurpose::ResetAuthenticationEmail, _) => "couldn't start the email reset",
            (RequestPurpose::RegisterUser, ErrorClass::Invalid) => {
                "registration not accepted — check your name"
            }
            (RequestPurpose::RegisterUser, ErrorClass::Flood) => {
                "too many registration attempts — wait and try again"
            }
            (RequestPurpose::SetPhoneNumber, ErrorClass::Invalid) => "phone not accepted",
            (RequestPurpose::SetPhoneNumber, ErrorClass::Flood) => {
                "too many phone attempts — wait and try again"
            }
            (RequestPurpose::SetAuthenticationEmail, ErrorClass::Invalid) => {
                "email address not accepted"
            }
            (RequestPurpose::SetAuthenticationEmail, ErrorClass::Flood) => {
                "too many email attempts — wait and try again"
            }
            (
                RequestPurpose::CheckAuthenticationCode
                | RequestPurpose::CheckAuthenticationEmailCode,
                ErrorClass::Invalid,
            ) => "code not accepted",
            (
                RequestPurpose::CheckAuthenticationCode
                | RequestPurpose::CheckAuthenticationEmailCode,
                ErrorClass::Flood,
            ) => "too many code attempts — wait and try again",
            (RequestPurpose::CheckAuthenticationPassword, ErrorClass::Invalid) => {
                "password not accepted"
            }
            (RequestPurpose::CheckAuthenticationPassword, ErrorClass::Flood) => {
                "too many password attempts — wait and try again"
            }
            (RequestPurpose::ResendAuthenticationCode, ErrorClass::Invalid) => {
                "couldn't resend the code"
            }
            // No invented local cooldown: a too-early resend fails
            // server-side (429), and this is the honest surface for it.
            (RequestPurpose::ResendAuthenticationCode, ErrorClass::Flood) => {
                "too many resends — wait and try again"
            }
            (RequestPurpose::RequestAuthenticationPasswordRecovery, ErrorClass::Invalid) => {
                "couldn't send the recovery code"
            }
            (RequestPurpose::RequestAuthenticationPasswordRecovery, ErrorClass::Flood) => {
                "too many recovery requests — wait and try again"
            }
            (
                RequestPurpose::RecoverAuthenticationPassword
                | RequestPurpose::CheckAuthenticationPasswordRecoveryCode,
                ErrorClass::Invalid,
            ) => "recovery code not accepted",
            (
                RequestPurpose::RecoverAuthenticationPassword
                | RequestPurpose::CheckAuthenticationPasswordRecoveryCode,
                ErrorClass::Flood,
            ) => "too many recovery attempts — wait and try again",
            (_, ErrorClass::Unauthorized) => "session is no longer authorized",
            _ => "Telegram rejected the request",
        }
    }
}

/// Source + dest frozen when `forwardMessages` is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardFlight {
    pub extra: RequestId,
    pub dest_chat_id: ChatId,
    pub from_chat_id: ChatId,
    /// The conversation of `from_chat_id` the messages were picked in.
    pub from_topic: crate::ids::TopicId,
    pub requested: usize,
}

/// Result of `forwardMessages` (`messages` or `error`). Dest title is resolved
/// from the loaded chat list (tdesktop ShareBox success names the peer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardResult {
    pub dest_chat_id: ChatId,
    pub dest_title: String,
    pub from_chat_id: ChatId,
    /// The conversation of `from_chat_id` the messages were picked in: a
    /// window's selection is this forward's only when it is from there.
    pub from_topic: crate::ids::TopicId,
    pub requested: usize,
    pub forwarded_ids: Vec<MessageId>,
}

/// B1: an incoming message whose markup demands a reply
/// (`replyMarkupForceReply`, or `force_reply` on an inline / show-keyboard
/// markup). Drained by the UI into a composer reply-to + focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForceReplyTarget {
    pub chat_id: ChatId,
    pub message_id: MessageId,
}

/// Slice P1: context of an in-flight payment request (`getPaymentForm`,
/// `validateOrderInfo`, `sendPaymentForm`, `getPaymentReceipt`), kept so
/// the answers / errors correlate to the right invoice message. Set when a
/// payment request is sent (connect.rs), cleared when the checkout dialog
/// closes — the answer reducers never clear it, because `validateOrderInfo`
/// and `sendPaymentForm` need it after the form answer is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentRequest {
    /// What is being paid: an invoice message, an invoice link or a
    /// payment toward Telegram. The same value goes into every request.
    pub invoice: crate::payment_invoice::InputInvoice,
}

/// B1: pick the custom keyboard to show for a chat — the newest message
/// carrying `replyMarkupShowKeyboard`, invalidated by a newer
/// `replyMarkupRemoveKeyboard` or by a one-time keyboard already tapped.
/// Pure logic: unit-tested.
pub fn active_custom_keyboard(
    messages: &std::collections::BTreeMap<i64, HistoryMessage>,
    dismissed: &std::collections::HashSet<crate::ids::ChatMessage>,
) -> Option<(ChatId, MessageId, ReplyKeyboard)> {
    let mut active: Option<(ChatId, MessageId, ReplyKeyboard)> = None;
    for message in messages.values() {
        match &message.reply_markup {
            Some(ReplyMarkup::ShowKeyboard(keyboard)) => {
                active = Some((message.chat_id, message.id, keyboard.clone()));
            }
            Some(ReplyMarkup::RemoveKeyboard) => active = None,
            _ => {}
        }
    }
    active.filter(|(chat_id, message_id, _)| {
        !dismissed.contains(&crate::ids::ChatMessage::new(*chat_id, *message_id))
    })
}

impl ForwardResult {
    /// The toast text: tdesktop's `lng_share_message(s)_to_chat` without its
    /// bold markers, or a failure line when nothing was forwarded.
    pub fn success_label(&self) -> String {
        use crate::lang::{keys, tr_with};
        let tags = [("chat", self.dest_title.as_ref())];
        let key = match self.forwarded_ids.len() {
            0 => return tr_with(keys::Q_FORWARD_FAILED, &tags),
            1 => keys::SHARE_MESSAGE_TO_CHAT,
            _ => keys::SHARE_MESSAGES_TO_CHAT,
        };
        tr_with(key, &tags).replace("**", "")
    }
}

/// Whose view a request was registered in: the main window's, or a chat
/// window's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AskingView {
    #[default]
    Main,
    /// The window of `chat`, in its `opening`-th opening
    /// (`WindowViews::opening_of`): a window closed and opened again for
    /// the same chat is a new one.
    Window { chat: ChatId, opening: u64 },
}

impl AskingView {
    /// The chat window, `None` for the main window's.
    pub fn chat(self) -> Option<ChatId> {
        match self {
            Self::Main => None,
            Self::Window { chat, .. } => Some(chat),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PendingRequest {
    pub id: RequestId,
    pub account_generation: AccountGeneration,
    pub purpose: RequestPurpose,
    pub chat_id: Option<ChatId>,
    pub view_generation: Option<ViewGeneration>,
    /// What the answer needs besides the purpose and chat: the one thing the
    /// request was about.
    pub correlation: Correlation,
    /// Slice G1: rollback for requests the driver applies optimistically
    /// at send time (`setChatPermissions`,
    /// `toggleSupergroupJoinByRequest`, `setSupergroupUsername`). On a
    /// TDLib error the pre-request value is restored so the UI never
    /// keeps showing a change the server rejected.
    pub rollback: Option<RequestRollback>,
    /// The view that was in the session's place when the request was
    /// registered. An answer that lands in a view applies to that window's
    /// (`Session::apply_payload_in_asking_view`).
    pub asked_in: AskingView,
    /// When the request was registered. The periodic sweep
    /// ([`RequestRegistry::sweep_stale`]) drops dedupe-guard entries whose
    /// answer never came, so a lost response cannot block a chat forever.
    pub created_at: Instant,
}

#[derive(Debug, Default)]
pub struct RequestRegistry {
    pub(crate) next: u64,
    pub(crate) pending: HashMap<u64, PendingRequest>,
    /// The view that is in the session's place. `Session::enter_view`
    /// keeps it; every request registered meanwhile carries it
    /// (`PendingRequest::asked_in`).
    pub(crate) view: AskingView,
    /// In-flight `DownloadFile` requests per file id, so the
    /// already-downloading check does not scan `pending`.
    downloads: HashMap<i32, u32>,
    /// The last requests TDLib refused (`Submit` reads them).
    pub(super) failures: super::submit::Failures,
}

impl RequestRegistry {
    /// Phase B1: whether a request with the given purpose is already in
    /// flight for this secret chat id. Used to avoid duplicate offline
    /// `getSecretChat` fetches while the state resolves.
    pub fn has_pending_for_secret_chat(
        &self,
        purpose: RequestPurpose,
        secret_chat_id: i32,
    ) -> bool {
        self.pending
            .values()
            .any(|p| p.purpose == purpose && p.secret_chat_id() == Some(secret_chat_id))
    }

    /// The id of the newest request registered so far (0 before any).
    pub fn newest(&self) -> RequestId {
        RequestId(self.next)
    }

    /// A request with no correlation, under the next id.
    fn blank(
        &mut self,
        account_generation: AccountGeneration,
        purpose: RequestPurpose,
    ) -> PendingRequest {
        self.next += 1;
        PendingRequest {
            id: RequestId(self.next),
            account_generation,
            purpose,
            chat_id: None,
            view_generation: None,
            correlation: Correlation::None,
            rollback: None,
            asked_in: self.view,
            created_at: Instant::now(),
        }
    }

    fn insert(&mut self, pending: PendingRequest) -> RequestId {
        let id = pending.id;
        if let Some(file_id) = download_file_id(&pending) {
            *self.downloads.entry(file_id).or_default() += 1;
        }
        self.pending.insert(id.0, pending);
        id
    }

    /// Puts back a request taken out (`take`) that is still in flight.
    pub(crate) fn readmit(&mut self, pending: PendingRequest) {
        self.insert(pending);
    }

    fn remove(&mut self, key: u64) -> Option<PendingRequest> {
        let pending = self.pending.remove(&key)?;
        self.forget_download(&pending);
        Some(pending)
    }

    fn forget_download(&mut self, pending: &PendingRequest) {
        let Some(file_id) = download_file_id(pending) else {
            return;
        };
        if let Some(count) = self.downloads.get_mut(&file_id) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.downloads.remove(&file_id);
            }
        }
    }

    pub fn register(
        &mut self,
        account_generation: AccountGeneration,
        purpose: RequestPurpose,
        chat_id: Option<ChatId>,
        view_generation: Option<ViewGeneration>,
    ) -> RequestId {
        let blank = self.blank(account_generation, purpose);
        self.insert(PendingRequest {
            chat_id,
            view_generation,
            ..blank
        })
    }

    pub fn register_chat_search(
        &mut self,
        account_generation: AccountGeneration,
        purpose: RequestPurpose,
        chat_id: ChatId,
    ) -> RequestId {
        let blank = self.blank(account_generation, purpose);
        self.insert(PendingRequest {
            chat_id: Some(chat_id),
            ..blank
        })
    }

    pub fn register_around(
        &mut self,
        account_generation: AccountGeneration,
        chat_id: ChatId,
        view_generation: ViewGeneration,
        around_message_id: MessageId,
    ) -> RequestId {
        let blank = self.blank(account_generation, RequestPurpose::GetHistoryAround);
        self.insert(PendingRequest {
            chat_id: Some(chat_id),
            view_generation: Some(view_generation),
            correlation: Correlation::HistoryPage {
                window_epoch: 0,
                from: Some(around_message_id),
            },
            ..blank
        })
    }

    pub fn register_download(
        &mut self,
        account_generation: AccountGeneration,
        file_id: FileId,
    ) -> RequestId {
        let blank = self.blank(account_generation, RequestPurpose::DownloadFile);
        self.insert(PendingRequest {
            correlation: Correlation::File(file_id.0),
            ..blank
        })
    }

    /// A permissions save of `chat_id` was confirmed with `sent`: the saves
    /// still out for the chat roll back to those values, not to the ones
    /// from before it. The table owns its entries' rollbacks, so this is
    /// not an answer matched by purpose.
    pub(crate) fn rebase_permission_rollbacks(
        &mut self,
        chat_id: ChatId,
        sent: crate::telegram::envelope::ChatPermissions,
    ) {
        for later in self.pending.values_mut().filter(|p| {
            p.purpose == RequestPurpose::SetChatPermissions && p.chat_id == Some(chat_id)
        }) {
            if let Some(RequestRollback::ChatPermissions { previous, .. }) = &mut later.rollback {
                *previous = Some(sent);
            }
        }
    }

    pub fn take(&mut self, id: RequestId) -> Option<PendingRequest> {
        self.remove(id.0)
    }

    /// Drop the in-flight request with the given purpose, if any (Phase
    /// S2: storage-stats Refresh must drop the stale in-flight purpose,
    /// or the immediate refetch no-ops and the overlay shows "No storage
    /// data yet." until the old answer lands).
    pub fn take_purpose(&mut self, purpose: RequestPurpose) -> Option<PendingRequest> {
        let key = self
            .pending
            .iter()
            .find(|(_, req)| req.purpose == purpose)
            .map(|(key, _)| *key)?;
        self.remove(key)
    }

    /// A change made every request of `purpose` out of date: they leave the
    /// registry, so their answers find nothing waiting. A bulk cancel of
    /// lists that were asked before the change, not a way to take an
    /// answer: the stages that waited for them were outdated already (the
    /// reducer drops a fetch's request when it marks it out of date), so no
    /// stage names them any more.
    ///
    /// Why a purpose sweep and not a request id: the purposes passed here
    /// are session-wide lists (stickers, GIFs; one per session, never per
    /// chat or window). Every request of such a purpose is older than the
    /// mutation that changed the list, so all of them go, not one chosen
    /// by id.
    pub(crate) fn supersede(&mut self, purpose: RequestPurpose) {
        let keys: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, req)| req.purpose == purpose)
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            self.remove(key);
        }
    }

    /// Drop every in-flight request with `purpose` for `chat_id`, so an
    /// answer that no longer fits the state it would change is ignored (a
    /// page of join requests asked before Approve all emptied the list).
    pub(crate) fn take_purpose_for_chat(&mut self, purpose: RequestPurpose, chat_id: ChatId) {
        let keys: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, req)| req.purpose == purpose && req.chat_id == Some(chat_id))
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            self.remove(key);
        }
    }

    pub(crate) fn invalidate_auth(&mut self) {
        let auth: Vec<u64> = self
            .pending
            .values()
            .filter(|request| is_auth_submit(request.purpose))
            .map(|request| request.id.0)
            .collect();
        for key in auth {
            self.remove(key);
        }
    }

    /// R5: drop sweepable requests (see [`RequestPurpose::is_sweepable`])
    /// registered at least `ttl` before `now` that `keep` does not exempt
    /// (the driver keeps requests waiting for a flood retry). Returns the
    /// dropped entries so the reducer can settle their UI state. Long
    /// running operations (downloads, uploads, calls, mutations) are never
    /// touched.
    pub fn sweep_stale(
        &mut self,
        now: Instant,
        ttl: Duration,
        keep: impl Fn(RequestId) -> bool,
    ) -> Vec<PendingRequest> {
        let stale: Vec<u64> = self
            .pending
            .values()
            .filter(|p| {
                (p.purpose.is_sweepable() || p.purpose.is_swept_without_error())
                    && now.saturating_duration_since(p.created_at) >= ttl
                    && !keep(p.id)
            })
            .map(|p| p.id.0)
            .collect();
        stale
            .into_iter()
            .filter_map(|key| self.remove(key))
            .collect()
    }

    /// Restart the TTL clock of a request that was re-sent (flood retry).
    pub fn touch(&mut self, id: RequestId, now: Instant) {
        if let Some(pending) = self.pending.get_mut(&id.0) {
            pending.created_at = now;
        }
    }

    /// Take every pending request, oldest first, so the reducer can settle
    /// what each one guarded ([`Session::settle_account_requests`]).
    pub(crate) fn drain_all(&mut self) -> Vec<PendingRequest> {
        self.downloads.clear();
        let mut all: Vec<PendingRequest> = self.pending.drain().map(|(_, p)| p).collect();
        all.sort_by_key(|p| p.id.0);
        all
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// The ids of the requests still out, oldest first. A stage that holds
    /// its own request id asks this to see its request was dropped (a
    /// reconnect, a restart); it never asks which purpose is in flight.
    pub fn pending_ids(&self) -> Vec<RequestId> {
        let mut ids: Vec<RequestId> = self.pending.values().map(|p| p.id).collect();
        ids.sort_by_key(|id| id.0);
        ids
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn purpose(&self, id: RequestId) -> Option<RequestPurpose> {
        self.pending.get(&id.0).map(|p| p.purpose)
    }

    /// Slice G2: non-destructive view of a pending request, so the
    /// driver can capture mutation context before `apply` takes it.
    pub fn get(&self, id: RequestId) -> Option<&PendingRequest> {
        self.pending.get(&id.0)
    }

    /// Whether an edit of this message's media is still out. Only those
    /// edits carry the message (`ConnectDriver::edit_snapshot`).
    pub fn media_edit_pending(&self, chat_id: ChatId, message_id: MessageId) -> bool {
        self.pending.values().any(|p| {
            p.purpose == RequestPurpose::EditMessage
                && p.chat_id == Some(chat_id)
                && p.around_message_id() == Some(message_id)
        })
    }

    pub fn has_auth_submit(&self) -> bool {
        self.pending.values().any(|p| is_auth_submit(p.purpose))
    }

    pub fn has_purpose(&self, purpose: RequestPurpose) -> bool {
        self.pending.values().any(|p| p.purpose == purpose)
    }

    /// The in-flight request for `purpose`, when one is out (for a caller
    /// that joins a request an earlier asker sent, rather than sending a
    /// second one).
    pub fn id_for_purpose(&self, purpose: RequestPurpose) -> Option<RequestId> {
        self.pending
            .values()
            .find(|p| p.purpose == purpose)
            .map(|p| p.id)
    }

    /// Ids of in-flight requests for `chat_id` with any of `purposes`.
    pub fn ids_for_chat(&self, purposes: &[RequestPurpose], chat_id: ChatId) -> Vec<RequestId> {
        self.ids_for_chat_where(chat_id, |purpose| purposes.contains(&purpose))
    }

    /// Ids of in-flight requests for `chat_id` whose purpose `wanted` picks.
    pub fn ids_for_chat_where(
        &self,
        chat_id: ChatId,
        wanted: impl Fn(RequestPurpose) -> bool,
    ) -> Vec<RequestId> {
        self.pending
            .values()
            .filter(|p| p.chat_id == Some(chat_id) && wanted(p.purpose))
            .map(|p| p.id)
            .collect()
    }

    pub fn has_purpose_for_chat(&self, purpose: RequestPurpose, chat_id: ChatId) -> bool {
        self.id_for_purpose_for_chat(purpose, chat_id).is_some()
    }

    /// The in-flight request for a purpose and chat, to wait for it
    /// instead of asking again.
    pub fn id_for_purpose_for_chat(
        &self,
        purpose: RequestPurpose,
        chat_id: ChatId,
    ) -> Option<RequestId> {
        self.pending
            .values()
            .find(|p| p.purpose == purpose && p.chat_id == Some(chat_id))
            .map(|p| p.id)
    }

    /// An in-flight request for a purpose and message (`request_for_message`).
    pub fn has_purpose_for_message(
        &self,
        purpose: RequestPurpose,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> bool {
        self.find_for_message(purpose, chat_id, message_id)
            .is_some()
    }

    /// The in-flight request for a purpose and message, if any.
    pub fn find_for_message(
        &self,
        purpose: RequestPurpose,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Option<RequestId> {
        self.pending
            .values()
            .find(|p| {
                p.purpose == purpose
                    && p.chat_id == Some(chat_id)
                    && p.around_message_id() == Some(message_id)
            })
            .map(|p| p.id)
    }

    /// Mutable access to a pending request.
    pub fn pending_mut(&mut self, id: RequestId) -> Option<&mut PendingRequest> {
        self.pending.get_mut(&id.0)
    }

    /// Record what `id`'s answer is about, right after it was registered.
    pub fn correlate(&mut self, id: RequestId, correlation: Correlation) {
        if let Some(pending) = self.pending.get_mut(&id.0) {
            pending.correlation = correlation;
        }
    }

    /// Parity slice: per-scope in-flight check for
    /// `GetScopeNotificationSettings` (the purpose alone is shared by all
    /// three scopes).
    pub fn has_purpose_for_scope(
        &self,
        purpose: RequestPurpose,
        scope: NotificationSettingsScope,
    ) -> bool {
        self.pending
            .values()
            .any(|p| p.purpose == purpose && p.scope() == Some(scope))
    }

    /// Phase 6: an in-flight request for a purpose/user pair (user-scoped
    /// `GetUserFullInfo` / `AddContact`).
    /// The in-flight request of `purpose` for `user_id`, if any.
    pub fn find_for_user(&self, purpose: RequestPurpose, user_id: i64) -> Option<RequestId> {
        self.pending
            .values()
            .find(|p| p.purpose == purpose && p.user_id() == Some(user_id))
            .map(|p| p.id)
    }

    pub fn has_purpose_for_user(&self, purpose: RequestPurpose, user_id: i64) -> bool {
        self.pending
            .values()
            .any(|p| p.purpose == purpose && p.user_id() == Some(user_id))
    }

    /// Phase 6: an in-flight request for a purpose/supergroup pair
    /// (`GetSupergroupFullInfo`).
    pub fn has_purpose_for_supergroup(&self, purpose: RequestPurpose, supergroup_id: i64) -> bool {
        self.pending
            .values()
            .any(|p| p.purpose == purpose && p.supergroup_id() == Some(supergroup_id))
    }

    /// Slice (communities backend core): an in-flight request for a
    /// purpose/community pair (`GetCommunityFullInfo` /
    /// `SetCommunityName`).
    pub fn has_purpose_for_community(&self, purpose: RequestPurpose, community_id: i64) -> bool {
        self.pending
            .values()
            .any(|p| p.purpose == purpose && p.community_id() == Some(community_id))
    }

    /// Phase 9.1: an in-flight request for a purpose/chat/story triple
    /// (`GetStory` prefetch of a chat's stories).
    pub fn has_purpose_for_story(
        &self,
        purpose: RequestPurpose,
        chat_id: ChatId,
        story_id: i32,
    ) -> bool {
        self.pending.values().any(|p| {
            p.purpose == purpose && p.chat_id == Some(chat_id) && p.story_id() == Some(story_id)
        })
    }

    /// The in-flight request for a purpose/chat/story triple.
    pub fn request_for_story_in_flight(
        &self,
        purpose: RequestPurpose,
        chat_id: ChatId,
        story_id: i32,
    ) -> Option<RequestId> {
        self.pending
            .values()
            .find(|p| {
                p.purpose == purpose && p.chat_id == Some(chat_id) && p.story_id() == Some(story_id)
            })
            .map(|p| p.id)
    }

    /// Phase 9.7: an in-flight request for a purpose/chat/album triple
    /// (`GetStoryAlbumStories` per album).
    pub fn has_purpose_for_story_album(
        &self,
        purpose: RequestPurpose,
        chat_id: ChatId,
        story_album_id: i32,
    ) -> bool {
        self.pending.values().any(|p| {
            p.purpose == purpose
                && p.chat_id == Some(chat_id)
                && p.story_album_id() == Some(story_album_id)
        })
    }
    /// Parity slice: an in-flight request for a purpose/folder pair
    /// (`GetChatFolder` / `LoadFolderChats` / folder mutations).
    pub fn has_purpose_for_folder(&self, purpose: RequestPurpose, folder_id: i32) -> bool {
        self.pending
            .values()
            .any(|p| p.purpose == purpose && p.folder_id() == Some(folder_id))
    }

    /// Parity slice: the folder id stamped on an in-flight request, if any.
    pub fn folder_id_for(&self, id: RequestId) -> Option<i32> {
        self.pending.get(&id.0).and_then(|p| p.folder_id())
    }

    /// The in-flight request id for a purpose/chat pair (test hook; the live
    /// path matches responses by `@extra`).
    pub fn pending_extra_for(
        &self,
        purpose: RequestPurpose,
        chat_id: Option<ChatId>,
    ) -> Option<RequestId> {
        self.pending
            .values()
            .find(|p| p.purpose == purpose && p.chat_id == chat_id)
            .map(|p| p.id)
    }

    /// Parity slice: the in-flight request id for a purpose/folder pair
    /// (a second ask waits on it; the live path matches responses by
    /// `@extra`).
    pub fn pending_extra_for_folder(
        &self,
        purpose: RequestPurpose,
        folder_id: i32,
    ) -> Option<RequestId> {
        self.pending
            .values()
            .find(|p| p.purpose == purpose && p.folder_id() == Some(folder_id))
            .map(|p| p.id)
    }

    pub fn has_download(&self, file_id: FileId) -> bool {
        self.downloads.contains_key(&file_id.0)
    }
}

fn download_file_id(pending: &PendingRequest) -> Option<i32> {
    (pending.purpose == RequestPurpose::DownloadFile)
        .then(|| pending.file_id())
        .flatten()
}
