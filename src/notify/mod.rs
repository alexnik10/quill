//! Phase 8.1: OS desktop notifications for new incoming messages.
//!
//! The reducer (`Session::apply`, `src/state.rs`) decides *whether* to notify
//! from pure inputs via [`decide_notify`]; it queues [`QueuedNotification`]
//! records and the GPUI layer drains them and dispatches through the platform
//! backend built here.
//!
//! Backends:
//! - Linux: the `org.freedesktop.Notifications` D-Bus service ([`dbus`] has
//!   the wire shapes, `ui::notifications::linux_dbus` the bus traffic), with
//!   `inline-reply` where the daemon advertises it. Without a session bus,
//!   `notify-send` (libnotify) with `--wait --action=default=Open` so a click
//!   can still focus the chat.
//! - macOS / Windows: native GPUI system notifications (dispatched by the
//!   UI): `UNUserNotificationCenter` on macOS, WinRT toasts (AUMID
//!   registered by GPUI under HKCU) on Windows. A click on the body comes
//!   back through `App::on_system_notification_response` carrying the tag
//!   built by [`notification_tag`], which [`parse_notification_tag`] maps
//!   back to the chat. The sender picture and the inline reply field ride
//!   beside the GPUI notification through the Quill patch in
//!   `third_party/gpui-platform-{macos,windows}` (`notification_extras`).
//!
//! Command arguments are passed to the process without a shell, so message
//! text can never inject shell syntax. The reducer never spawns processes;
//! dispatch runs on UI-thread-spawned worker threads.
#![deny(clippy::indexing_slicing)]

pub mod avatar;
pub mod custom;
pub mod dbus;
pub mod reacted;

use crate::ids::{ChatId, FileId, MessageId};
use crate::lang::{keys, tr, tr_with};
use crate::telegram::envelope::{ParsedMessage, ReactionNotificationSource, effective_content};

/// Generic body used when the message text is hidden (the "Show message
/// text" setting is off) or the content has no preview text: tdesktop's
/// `lng_notification_preview`.
pub const GENERIC_BODY: &str = "You have a new message";

/// Title of a toast that hides the chat (passcode lock, or a view that
/// hides the name): tdesktop shows its app name there.
pub const APP_TITLE: &str = "Quill";

/// What a message notification reveals: tdesktop's
/// `Core::Settings::NotifyView` ("Name" and "Text" in Settings >
/// Notifications). Text implies name, so there are three states, and the
/// default shows both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyView {
    /// Chat name, sender and message text.
    #[default]
    ShowPreview,
    /// Chat name and picture; the body is [`GENERIC_BODY`].
    ShowName,
    /// Neither: the toast reads "Quill" / [`GENERIC_BODY`], with no picture.
    ShowNothing,
}

impl NotifyView {
    /// From the two settings switches. Text without name is not a state
    /// tdesktop offers: turning the text on turns the name on.
    pub fn from_switches(show_name: bool, show_text: bool) -> Self {
        if show_text {
            Self::ShowPreview
        } else if show_name {
            Self::ShowName
        } else {
            Self::ShowNothing
        }
    }

    /// The view after flipping one switch: tdesktop turns the text off
    /// with the name, and the name on with the text.
    pub fn toggled(self, name_switch: bool, on: bool) -> Self {
        if name_switch {
            Self::from_switches(on, on && self.shows_text())
        } else {
            Self::from_switches(on || self.shows_name(), on)
        }
    }

    pub fn shows_name(self) -> bool {
        self != Self::ShowNothing
    }

    pub fn shows_text(self) -> bool {
        self == Self::ShowPreview
    }
}

/// TDLib never names a chat 0.
const APP_NOTICE_CHAT: ChatId = ChatId(0);

/// One notification the UI should show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsNotification {
    pub chat_id: ChatId,
    /// The message it announces, when it announces one: an inline reply
    /// typed into the notification answers it in a group
    /// ([`plan_inline_reply`]). `None` for reaction notifications.
    pub message_id: Option<MessageId>,
    /// For a reaction notification, the message reacted to: a click on the
    /// notification goes there.
    pub reacted_message: Option<MessageId>,
    /// The forum topic the message is in, when it is in one: bursts merge
    /// per chat and topic (tdesktop keys its waiters by thread).
    pub topic_id: Option<i32>,
    pub title: String,
    pub body: String,
}

impl OsNotification {
    /// A notice about Quill itself, such as a full disk: no chat stands
    /// behind it, so it offers no Reply or Mark as read.
    pub fn about_app(title: String, body: String) -> Self {
        Self {
            chat_id: APP_NOTICE_CHAT,
            message_id: None,
            reacted_message: None,
            topic_id: None,
            title,
            body,
        }
    }

    /// Whether it can carry Reply and Mark as read: it is about a chat, and
    /// the app is not `locked` (a reply or read receipt must not bypass the
    /// passcode).
    pub fn offers_actions(&self, locked: bool) -> bool {
        !locked && self.chat_id != APP_NOTICE_CHAT
    }

    /// This notification as a locked app shows it: no sender, no text
    /// ([`QueuedNotification::for_locked_display`], for one already built).
    /// The chat id stays so a click still lands on the chat after unlocking.
    pub fn hidden(&self) -> OsNotification {
        OsNotification {
            chat_id: self.chat_id,
            message_id: self.message_id,
            reacted_message: self.reacted_message,
            topic_id: self.topic_id,
            title: APP_TITLE.to_string(),
            body: GENERIC_BODY.to_string(),
        }
    }

    /// The notification as it is drawn: title and body lose what message
    /// text drops before shaping (`display_text`), on every backend.
    pub fn shown(mut self) -> Self {
        for text in [&mut self.title, &mut self.body] {
            if let std::borrow::Cow::Owned(shown) = crate::display_text::filtered(text) {
                *text = shown;
            }
        }
        self
    }
}

/// A queued notification with burst coalescing: consecutive `updateNewMessage`
/// decisions for the same chat merge into one entry whose display body becomes
/// "N new messages" once `count > 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedNotification {
    pub chat_id: ChatId,
    /// The newest message of the burst (see [`OsNotification::message_id`]).
    pub message_id: Option<MessageId>,
    /// Set while the newest of the burst is a reaction
    /// ([`OsNotification::reacted_message`]).
    pub reacted_message: Option<MessageId>,
    /// The forum topic of the burst; a burst never spans two topics.
    pub topic_id: Option<i32>,
    pub title: String,
    pub body: String,
    pub count: u32,
    /// Sound decided at queue time (parity slice: notification sounds). The
    /// decision is made when the message arrives — the same moment the toast
    /// decision is made — so later mute/focus changes don't retroactively
    /// silence or unsilence it.
    pub sound: Option<NotificationSoundKind>,
    /// The photo the notification shows beside its text ("Show photo
    /// previews"), from [`preview_photo`]. A burst keeps the first one.
    pub photo: Option<FileId>,
}

impl QueuedNotification {
    /// What to actually show: the original body for a single message, a
    /// summary for a burst.
    /// What to show while the app is locked by a passcode: no sender, no
    /// text (tdesktop hides the message when the app is locked). The chat id
    /// stays so a click still lands on the chat after unlocking.
    pub fn for_locked_display(&self) -> OsNotification {
        OsNotification {
            chat_id: self.chat_id,
            message_id: self.message_id,
            reacted_message: self.reacted_message,
            topic_id: self.topic_id,
            title: APP_TITLE.to_string(),
            body: if self.count > 1 {
                format!("{} new messages", self.count)
            } else {
                GENERIC_BODY.to_string()
            },
        }
    }

    pub fn for_display(&self) -> OsNotification {
        let body = if self.count > 1 {
            format!("{} new messages", self.count)
        } else {
            self.body.clone()
        };
        OsNotification {
            chat_id: self.chat_id,
            message_id: self.message_id,
            reacted_message: self.reacted_message,
            topic_id: self.topic_id,
            title: self.title.clone(),
            body,
        }
    }
}

/// Merge `notification` into `queue`: an existing pending entry for the same
/// chat and topic bumps its burst count; otherwise a fresh entry is appended. The
/// sound from the first message of a burst wins — a burst plays once.
pub fn coalesce_notification(queue: &mut Vec<QueuedNotification>, notification: OsNotification) {
    coalesce_notification_with_sound(queue, notification, None, None);
}

/// Like [`coalesce_notification`], carrying the sound decision for the new
/// message. Burst entries keep the first message's sound (play once).
pub fn coalesce_notification_with_sound(
    queue: &mut Vec<QueuedNotification>,
    notification: OsNotification,
    sound: Option<NotificationSoundKind>,
    photo: Option<FileId>,
) {
    if let Some(existing) = queue
        .iter_mut()
        .find(|q| q.chat_id == notification.chat_id && q.topic_id == notification.topic_id)
    {
        existing.count += 1;
        existing.photo = existing.photo.or(photo);
        // A reply from the notification answers the newest message.
        if notification.message_id.is_some() {
            existing.message_id = notification.message_id;
        }
        existing.reacted_message = notification.reacted_message;
    } else {
        queue.push(QueuedNotification {
            chat_id: notification.chat_id,
            message_id: notification.message_id,
            reacted_message: notification.reacted_message,
            topic_id: notification.topic_id,
            title: notification.title,
            body: notification.body,
            count: 1,
            sound,
            photo,
        });
    }
}

/// Pure inputs for the notify / don't-notify decision. Keeping the decision
/// input flat (rather than borrowing `Session` / `ChatSummary`) makes the
/// rules unit-testable without a reducer.
pub struct NotifyInput<'a> {
    /// The `updateNewMessage` payload.
    pub message: &'a ParsedMessage,
    /// Resolved chat title (`ChatSummary::title`); `None` when the chat is
    /// unknown to the reducer.
    pub chat_title: Option<&'a str>,
    /// Effective mute for this chat (`Session::effective_muted`): the chat's
    /// exception mute, plus the scope default's `mute_for` when the chat
    /// keeps `use_default_mute_for`.
    pub chat_muted: bool,
    /// `ChatSummary::last_read_inbox_message_id` when the chat is known.
    pub last_read_inbox_message_id: Option<MessageId>,
    /// Currently open chat (`Session::open_chat`).
    pub open_chat: Option<ChatId>,
    /// Whether the OS considers our window focused (`Window::is_window_active`).
    pub app_active: bool,
    /// The chat is shown in a chat window of its own that is the active
    /// one (`Session::active_window_chats`): Telegram Desktop reads a
    /// message shown in an active window on arrival, so it never notifies.
    pub shown_in_active_window: bool,
    /// `settings::Preferences::notify_view`: how much the toast reveals.
    /// The server's per-chat and per-scope `show_preview` is not consulted:
    /// it governs mobile pushes, and tdesktop ignores it for desktop
    /// message notifications too.
    pub view: NotifyView,
    /// The sender's name when it is not the chat itself (a group member),
    /// shown before the text as tdesktop's `notificationHeader`.
    pub sender_name: Option<&'a str>,
    /// Effective "notify about pinned messages" (the chat's
    /// `disable_pinned_message_notifications`, or the scope default's when
    /// the chat keeps `use_default_...`).
    pub pinned_allowed: bool,
    /// "Contact joined Telegram" allowance: the inverse of TDLib's
    /// `disable_contact_registered_notifications` option.
    pub contact_joined_allowed: bool,
}

/// The tdesktop "Events" settings (`lng_settings_events_*`) gate two service
/// messages; everything else is an ordinary message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyEvent {
    PinnedMessage,
    ContactJoined,
}

/// Which gated event a message is, if any.
pub fn notify_event(content: &crate::telegram::envelope::MessageContent) -> Option<NotifyEvent> {
    use crate::telegram::envelope::{MessageContent, ServiceAction};
    match content {
        MessageContent::Action(action) => match action.as_ref() {
            ServiceAction::Pin { .. } => Some(NotifyEvent::PinnedMessage),
            ServiceAction::ContactRegistered => Some(NotifyEvent::ContactJoined),
            _ => None,
        },
        _ => None,
    }
}

/// Decide whether an `updateNewMessage` deserves an OS notification.
///
/// Rules (see DECISIONS.md Phase 8.1):
/// 1. Outgoing messages never notify.
/// 2. Effectively muted chats (exception mute, or scope default mute via
///    `use_default_mute_for`) never notify.
/// 3. Messages at or below `last_read_inbox_message_id` never notify
///    (already read — e.g. a server echo of a read message).
/// 4. The currently open chat does not notify *while the app is active*;
///    notify when the app is in the background or the chat isn't open.
/// 5. Unknown chats (no title, no verified mute/read state) do not notify.
/// 6. The body is the `MessageContent::preview()`, prefixed "Sender:" in
///    groups, unless the view hides the text (or the preview is empty), in
///    which case it is the generic "You have a new message". A view that
///    hides the name also titles the toast "Quill".
pub fn decide_notify(input: &NotifyInput) -> Option<OsNotification> {
    let message = input.message;
    if message.is_outgoing {
        return None;
    }
    if input.chat_muted {
        return None;
    }
    let chat_id = message.chat_id;
    let title = input.chat_title?;
    if let Some(last_read) = input.last_read_inbox_message_id
        && message.id.0 <= last_read.0
    {
        return None;
    }
    if input.app_active && input.open_chat == Some(chat_id) {
        return None;
    }
    if input.shown_in_active_window {
        return None;
    }
    match notify_event(&message.content) {
        Some(NotifyEvent::PinnedMessage) if !input.pinned_allowed => return None,
        Some(NotifyEvent::ContactJoined) if !input.contact_joined_allowed => return None,
        _ => {}
    }
    let body = if input.view.shows_text() {
        let content = effective_content(&message.content, message.ephemeral.as_ref());
        let preview = wallet_transfer_body(content, chat_id)
            .unwrap_or_else(|| reacted::masked_preview(content));
        if preview.trim().is_empty() {
            GENERIC_BODY.to_string()
        } else {
            match input.sender_name.filter(|name| !name.trim().is_empty()) {
                // tdesktop `lng_dialogs_text_with_from`: "{from}: {message}".
                Some(sender) => format!("{sender}: {preview}"),
                None => preview,
            }
        }
    } else {
        GENERIC_BODY.to_string()
    };
    let title = if input.view.shows_name() {
        title.to_string()
    } else {
        APP_TITLE.to_string()
    };
    Some(OsNotification {
        chat_id,
        message_id: Some(message.id),
        reacted_message: None,
        topic_id: message.topic_id(),
        title,
        body,
    })
}

/// The photo file a message notification shows beside its text, when the
/// "Show photo previews" switch is on and the view shows the text. Never a
/// secret, spoiler or self-destructing photo, and nothing from a secret
/// chat: the OS keeps notifications on screen and in its history.
pub fn preview_photo(
    message: &ParsedMessage,
    view: NotifyView,
    photo_previews: bool,
    secret_chat: bool,
) -> Option<FileId> {
    if !photo_previews || !view.shows_text() || secret_chat || message.self_destruct.is_some() {
        return None;
    }
    match effective_content(&message.content, message.ephemeral.as_ref()) {
        crate::telegram::envelope::MessageContent::Photo(photo)
            if !photo.is_secret && !photo.has_spoiler =>
        {
            photo.notification_size().map(|size| size.file_id)
        }
        _ => None,
    }
}

/// A received TON transfer notifies as the official iOS app does, under
/// the sender's chat title: "sent you \u{1F48E}5 Grams" (or "Someone sent
/// you …" from the service chat).
fn wallet_transfer_body(
    content: &crate::telegram::envelope::MessageContent,
    chat_id: ChatId,
) -> Option<String> {
    match content {
        crate::telegram::envelope::MessageContent::Action(action) => match action.as_ref() {
            crate::telegram::envelope::ServiceAction::TonWalletTransfer(transfer) => {
                transfer.received_preview(chat_id.0, true)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Which sound to play for a notification (parity slice: notification sounds).
///
/// Resolved from `chatNotificationSettings` (`use_default_sound` / `sound_id`)
/// with the chat-scope default as fallback; `0` means disabled (schema
/// comment on `sound_id`, td_api.tl line 3350) and `-1` means the
/// app-dependent default sound (scope comment, line 3368).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationSoundKind {
    /// App default tone (schema `-1`, or `use_default_sound` with no scope
    /// override, or a custom id missing from the saved-sound list — TDLib
    /// says "if a sound isn't in the list, then default sound needs to be
    /// used", `getSavedNotificationSounds` comment, line 13647).
    Default,
    /// A saved notification sound (`notificationSound.id`); its MP3 comes
    /// from `notificationSound.sound` (`file`, line 8857) via `downloadFile`.
    Custom(i64),
}

/// Pure inputs for the play / don't-play decision.
pub struct SoundInput {
    /// Whether the OS considers our window focused (`Window::is_window_active`).
    pub app_active: bool,
    /// Effective mute for this chat (`Session::effective_muted`) — the chat's
    /// exception mute, or the scope default's `mute_for` when the chat keeps
    /// `use_default_mute_for`. Same gate as the toast.
    pub chat_muted: bool,
    /// `chatNotificationSettings.use_default_sound`.
    pub use_default_sound: bool,
    /// `chatNotificationSettings.sound_id`.
    pub chat_sound_id: i64,
    /// The chat scope's `scopeNotificationSettings.sound_id`, when loaded.
    /// `None` (scope settings not yet fetched) falls back to the app default.
    pub scope_sound_id: Option<i64>,
}

/// Decide whether an incoming-message notification should play a sound.
///
/// Rules (parity slice, matching official behavior):
/// 1. No sound while the app window is focused — the user is looking at the
///    app already ("no sound when the chat is open/focused").
/// 2. Muted chats never make sound (same gate as the toast).
/// 3. A resolved sound id of `0` means disabled — no sound.
/// 4. `-1` (or an unknown scope) resolves to the app default tone.
/// 5. Any other id resolves to the saved notification sound; the playback
///    layer falls back to the default tone when the id is not in the saved
///    list (per the `getSavedNotificationSounds` comment).
pub fn decide_notification_sound(input: &SoundInput) -> Option<NotificationSoundKind> {
    if input.app_active || input.chat_muted {
        return None;
    }
    let resolved = if input.use_default_sound {
        input.scope_sound_id.unwrap_or(-1)
    } else {
        input.chat_sound_id
    };
    match resolved {
        0 => None,
        -1 => Some(NotificationSoundKind::Default),
        id => Some(NotificationSoundKind::Custom(id)),
    }
}

/// A button on an OS notification. tdesktop shows "Reply" and "Mark as
/// read" on the platforms that support notification actions
/// (`Window::Notifications::Manager`, `platform/*/notifications_manager_*`).
///
/// "Reply" is a text field inside the notification where the platform has
/// one (macOS `UNTextInputNotificationAction`, the Windows toast `<input>`,
/// the Linux `inline-reply` action); the typed text is sent with
/// [`plan_inline_reply`]. Where there is none, or when nothing was typed,
/// "Reply" brings the app forward with the chat open and the composer
/// focused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationAction {
    /// The notification body itself: open the chat.
    Open,
    /// Send the typed text, or open the chat and focus the composer.
    Reply,
    /// Mark the chat as read without opening it.
    MarkRead,
}

impl NotificationAction {
    /// Buttons offered, in order (tdesktop `lng_notification_reply` then
    /// `lng_context_mark_read`).
    pub const BUTTONS: [NotificationAction; 2] =
        [NotificationAction::Reply, NotificationAction::MarkRead];

    /// Stable id carried through the platform response; also the
    /// `notify-send --action` name on Linux (`default` is the body click).
    pub fn id(self) -> &'static str {
        match self {
            NotificationAction::Open => "default",
            NotificationAction::Reply => "reply",
            NotificationAction::MarkRead => "read",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NotificationAction::Open => tr(keys::Q_PREFS_NOTIFICATION_OPEN),
            NotificationAction::Reply => tr(keys::Q_PREFS_NOTIFICATION_REPLY),
            NotificationAction::MarkRead => tr(keys::CONTEXT_MARK_READ),
        }
    }

    /// Inverse of [`NotificationAction::id`]; `None` (a body activation) and
    /// unknown ids open the chat.
    pub fn from_id(id: Option<&str>) -> NotificationAction {
        match id {
            Some("reply") => NotificationAction::Reply,
            Some("read") => NotificationAction::MarkRead,
            _ => NotificationAction::Open,
        }
    }
}

/// The `(id, label)` buttons to attach to a notification. A locked app
/// offers none: a reply or read receipt must not bypass the passcode.
pub fn action_buttons(
    notification: &OsNotification,
    locked: bool,
) -> Vec<(&'static str, &'static str)> {
    if !notification.offers_actions(locked) {
        return Vec::new();
    }
    NotificationAction::BUTTONS
        .iter()
        .map(|action| (action.id(), action.label()))
        .collect()
}

/// Grey text in the empty inline reply field.
pub const INLINE_REPLY_PLACEHOLDER: &str = "Type a reply";

/// Label of the button that sends the inline reply field.
pub const INLINE_REPLY_SEND: &str = "Send";

/// A reply typed into a notification, ready for the send path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineReply {
    /// The text, trimmed.
    pub text: String,
    /// The message to reply to: the notified message in a group or channel.
    /// In a private chat the text is sent on its own, as Telegram Desktop
    /// does (`Manager::notificationReplied`: `!history->peer->isUser()`).
    pub reply_to: Option<MessageId>,
}

/// What to send for the text typed into a notification's reply field.
/// `None` means nothing: blank text, or the app is locked by the passcode
/// (the field is not offered while locked, but a notification posted before
/// the lock may still be answered; its text must not bypass the lock). The
/// caller then opens the chat instead.
pub fn plan_inline_reply(
    text: &str,
    locked: bool,
    private_chat: bool,
    message_id: Option<MessageId>,
) -> Option<InlineReply> {
    if locked {
        return None;
    }
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(InlineReply {
        text: text.to_string(),
        reply_to: if private_chat { None } else { message_id },
    })
}

/// Pure inputs for a reaction notification ("X reacted to your message").
pub struct ReactionNotifyInput<'a> {
    pub chat_id: ChatId,
    /// The message reacted to.
    pub message_id: MessageId,
    pub chat_title: &'a str,
    /// `reactionNotificationSettings.message_reaction_source`.
    pub source: ReactionNotificationSource,
    /// Who reacted, when the title does not already say it.
    pub sender_name: Option<&'a str>,
    pub sender_is_contact: bool,
    /// What the reaction was and what it was on ([`reacted::reaction_phrase`]);
    /// empty when the reaction's character is not known.
    pub phrase: &'a str,
    /// `reactionNotificationSettings.show_preview`, "Show sender and emoji".
    pub show_preview: bool,
    pub chat_muted: bool,
    pub app_active: bool,
    pub open_chat: Option<ChatId>,
    /// The chat is shown in a chat window of its own that is the active
    /// one ([`NotifyInput::shown_in_active_window`]).
    pub shown_in_active_window: bool,
}

/// tdesktop only notifies about reactions the user's settings allow
/// (`None` / `Contacts` / `All`), never in a muted chat, and not while the
/// chat is open in the focused window (the main one or a chat window).
pub fn decide_reaction_notify(input: &ReactionNotifyInput) -> Option<OsNotification> {
    match input.source {
        ReactionNotificationSource::None => return None,
        ReactionNotificationSource::Contacts if !input.sender_is_contact => return None,
        ReactionNotificationSource::Contacts | ReactionNotificationSource::All => {}
    }
    if input.chat_muted
        || input.shown_in_active_window
        || (input.app_active && input.open_chat == Some(input.chat_id))
    {
        return None;
    }
    let body = if !input.show_preview || input.phrase.is_empty() {
        "New reaction to your message".to_string()
    } else {
        match input.sender_name {
            Some(name) => tr_with(
                keys::DIALOGS_TEXT_WITH_FROM,
                &[("from", name), ("message", input.phrase)],
            ),
            None => input.phrase.to_string(),
        }
    };
    Some(OsNotification {
        chat_id: input.chat_id,
        message_id: None,
        reacted_message: Some(input.message_id),
        topic_id: None,
        title: input.chat_title.to_string(),
        body,
    })
}

/// Platform notification backend available on this build target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyBackend {
    /// Linux: `notify-send` (libnotify).
    NotifySend,
    /// macOS and Windows: GPUI `show_system_notification`, no process spawn.
    Native,
    /// No supported backend on this platform.
    Unsupported,
}

pub fn current_backend() -> NotifyBackend {
    if cfg!(target_os = "linux") {
        NotifyBackend::NotifySend
    } else if cfg!(any(target_os = "macos", target_os = "windows")) {
        NotifyBackend::Native
    } else {
        NotifyBackend::Unsupported
    }
}

/// Registry key (under HKCU) GPUI fills with the toast app's `DisplayName`
/// for the AppUserModelID `app_id`; the toast icon lives next to it.
#[cfg(any(windows, test))]
fn aumid_registry_key(app_id: &str) -> String {
    format!(r"Software\Classes\AppUserModelId\{app_id}")
}

/// Windows: give the toast identity `app_id` the Quill icon (`IconUri`).
/// GPUI registers only the display name, so unpackaged toasts would show a
/// blank icon. The PNG is written under `%LOCALAPPDATA%\Quill` (HKCU only,
/// no elevation); every failure is ignored, the toast still shows.
#[cfg(windows)]
pub fn register_toast_icon(app_id: &str) {
    const ICON: &[u8] = include_bytes!("../../assets/icons/hicolor/128x128/apps/quill.png");
    let Some(dir) = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from) else {
        return;
    };
    let dir = dir.join("Quill");
    let path = dir.join("toast-icon.png");
    let current = std::fs::metadata(&path).map(|m| m.len()).ok();
    if current != Some(ICON.len() as u64)
        && (std::fs::create_dir_all(&dir).is_err() || std::fs::write(&path, ICON).is_err())
    {
        return;
    }
    let _ = crate::winreg::set_string(
        &aumid_registry_key(app_id),
        "IconUri",
        &path.to_string_lossy(),
    );
}

/// Stable GPUI notification tag for a chat: re-posting for the same chat
/// replaces the earlier toast, and the click response carries it back.
pub fn notification_tag(account: &str, chat_id: ChatId) -> String {
    format!("account:{account}:chat:{}", chat_id.0)
}

/// Inverse of [`notification_tag`]: `(account key, chat)`. The account key
/// keeps its `account:` prefix so callers compare it against
/// `format!("account:{}", ..)`.
pub fn parse_notification_tag(tag: &str) -> Option<(&str, ChatId)> {
    let (account, chat) = tag.rsplit_once(":chat:")?;
    Some((account, ChatId(chat.parse().ok()?)))
}

/// A shell-free OS command that shows one notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Whether a run of this command can report a user click.
    pub report_click: bool,
}

fn linux_notify_send_command(
    notification: &OsNotification,
    icon: Option<&std::path::Path>,
    locked: bool,
) -> NotificationCommand {
    // `--wait` blocks until the notification is dismissed or an action
    // fires; each `--action=name=Label` prints its name on stdout when the
    // user picks it ("default" for a click on the body), which the caller
    // maps to a [`NotificationAction`].
    let mut args = vec![
        "--app-name=Quill".to_string(),
        "--wait".to_string(),
        "--action=default=Open".to_string(),
    ];
    if notification.offers_actions(locked) {
        args.push("--action=reply=Reply".to_string());
        args.push("--action=read=Mark as read".to_string());
    }
    // The sender's circular userpic replaces the app icon; without one the
    // daemon keeps the app icon that goes with `--app-name=Quill`.
    if let Some(icon) = icon {
        args.push(format!("--icon={}", icon.display()));
    }
    // `--` ends option parsing so a title like `--action=x=Label` is
    // treated as the title, not another action button.
    args.push("--".to_string());
    args.push(notification.title.clone());
    args.push(notification.body.clone());
    NotificationCommand {
        program: "notify-send".to_string(),
        args,
        report_click: true,
    }
}

pub fn build_notification_command(notification: &OsNotification) -> Option<NotificationCommand> {
    build_notification_command_with_icon(notification, None, false)
}

/// Like [`build_notification_command`], with the sender's avatar PNG as the
/// notification icon (Linux `notify-send --icon`).
pub fn build_notification_command_with_icon(
    notification: &OsNotification,
    icon: Option<&std::path::Path>,
    locked: bool,
) -> Option<NotificationCommand> {
    match current_backend() {
        NotifyBackend::NotifySend => Some(linux_notify_send_command(notification, icon, locked)),
        NotifyBackend::Native | NotifyBackend::Unsupported => None,
    }
}

/// Result of running a [`NotificationCommand`] to completion.
pub enum NotificationOutcome {
    /// Nothing was clicked: the notification was dismissed or expired, the
    /// command could not run, or it does not report clicks.
    Dismissed,
    /// The user clicked the notification or one of its buttons (Linux
    /// `--wait` action).
    Picked(NotificationAction),
}

/// Map `notify-send --wait` stdout (the picked action name) to an action.
fn parse_notify_send_output(stdout: &str) -> Option<NotificationAction> {
    stdout.lines().map(str::trim).find_map(|line| match line {
        "default" | "reply" | "read" => Some(NotificationAction::from_id(Some(line))),
        _ => None,
    })
}

/// Run the command to completion. Spawning the process itself failing (e.g.
/// no notification daemon) yields [`NotificationOutcome::Dismissed`]; never
/// panics.
pub fn run_notification_command(command: &NotificationCommand) -> NotificationOutcome {
    let mut process = std::process::Command::new(&command.program);
    process.args(&command.args);
    let output = crate::child_timeout::output_within(
        &mut process,
        crate::child_timeout::NOTIFICATION_WAIT_LIMIT,
    );
    let action = match output {
        Ok(output) if command.report_click => {
            parse_notify_send_output(&String::from_utf8_lossy(&output.stdout))
        }
        _ => None,
    };
    action.map_or(NotificationOutcome::Dismissed, NotificationOutcome::Picked)
}

#[cfg(test)]
mod tests;
