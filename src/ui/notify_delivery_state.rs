//! Notification delivery: OS clicks, in-flight workers, reply targets,
//! photo waits, sounds, the poll's redraw batching and Quill's own
//! notification windows. All of it is the app's: each item names the
//! account it is for, which need not be the one on screen. The mute, sound
//! and auto-delete menus a person opens for the account on screen are
//! `notify_state::NotifyUi`, on `OnScreen`.
#![deny(clippy::indexing_slicing)]

use quill::ids::ChatId;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;

pub(crate) struct NotifyDelivery {
    /// Phase 8.1: incoming clicks on notifications of the account on screen,
    /// drained by `drain_background_clicks` (inline replies and read receipts
    /// run immediately; chat opens move to `pending_open_clicks` and raise the
    /// window). Each names the account it was shown for; one whose account is
    /// no longer on screen goes back to `background.clicks`.
    pub(super) notify_clicks: Arc<Mutex<Vec<quill::notify_accounts::ChatClick>>>,
    /// On-screen notification clicks that need a window (`Open`, or `Reply`
    /// without inline text) and have already asked the platform to activate;
    /// drained on the next render by `flush_notifications`.
    pub(super) pending_open_clicks: Vec<quill::notify_accounts::ChatClick>,
    /// Phase 8.1: in-flight OS notification workers; capped so a message
    /// burst cannot stack threads.
    pub(super) notify_inflight: Arc<AtomicUsize>,
    /// Per account and chat, the message the newest notification's reaction
    /// is on: a click on it goes there.
    pub(super) reaction_targets:
        std::collections::HashMap<(quill::ids::AccountKey, ChatId), quill::ids::MessageId>,
    /// The message each shown notification announces, by the account it
    /// was shown for and the chat: an inline reply typed into it answers
    /// that message (`quill::notify::plan_inline_reply`).
    pub(super) reply_targets:
        std::collections::HashMap<(quill::ids::AccountKey, ChatId), quill::ids::MessageId>,
    /// A reply typed into a notification that could not be sent (no
    /// rights, a closed topic, a channel), by the account it was typed
    /// for and the chat. The chat opens instead and the text goes into its
    /// composer there (`QuillApp::compose_unsent_reply`).
    pub(super) unsent_replies: std::collections::HashMap<(quill::ids::AccountKey, ChatId), String>,
    /// Notifications waiting for their photo (`notifications::photo_preview`),
    /// by the account they are for and the chat. A newer notification for
    /// the chat, or its dismissal, removes the entry and the wait ends
    /// without showing.
    pub(super) preview_waits: std::collections::HashMap<
        (quill::ids::AccountKey, ChatId),
        super::notifications::PreviewWait,
    >,
    /// Avatar decodes in flight, by photo path, each holding its task and
    /// the notifications waiting on it (`notifications::avatar_icon`).
    pub(super) avatar_decodes:
        std::collections::HashMap<std::path::PathBuf, super::notifications::AvatarDecode>,
    pub(super) notification_sounds: super::audio::NotificationSounds,
    /// Redraws the TDLib poll asked for, batched by urgency
    /// (`notifications::PolledRedraw`).
    pub(super) polled_redraw: super::notifications::PolledRedraw,
    /// Quill's own notification windows (`notify_windows`).
    pub(super) windows: super::notify_windows::NotifyWindows,
}

impl NotifyDelivery {
    /// `account` logged out or was removed: what its notifications kept
    /// goes with it.
    pub(super) fn forget_account(&mut self, account: &quill::ids::AccountKey) {
        self.reply_targets.retain(|(owner, _), _| owner != account);
        self.reaction_targets
            .retain(|(owner, _), _| owner != account);
        self.unsent_replies.retain(|(owner, _), _| owner != account);
        self.preview_waits.retain(|(owner, _), _| owner != account);
        for decode in self.avatar_decodes.values_mut() {
            decode.forget_account(account);
        }
    }

    pub(super) fn new(audio_output: &super::audio::SharedOutput) -> Self {
        Self {
            notify_clicks: Arc::new(Mutex::new(Vec::new())),
            pending_open_clicks: Vec::new(),
            notify_inflight: Arc::new(AtomicUsize::new(0)),
            reply_targets: std::collections::HashMap::new(),
            reaction_targets: std::collections::HashMap::new(),
            unsent_replies: std::collections::HashMap::new(),
            preview_waits: std::collections::HashMap::new(),
            avatar_decodes: std::collections::HashMap::new(),
            notification_sounds: super::audio::NotificationSounds::new(audio_output.clone()),
            polled_redraw: super::notifications::PolledRedraw::new(quill::clock::Instant::now()),
            windows: super::notify_windows::NotifyWindows::new(),
        }
    }
}
