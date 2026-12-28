//! Notifications, storage, privacy, sessions, websites, the account and preferences: the `settings` domain's share of `Session`.
//! Added to by features in this domain only; `Session::new` builds it
//! with `new`.
use crate::state::fetch::Fetch;
use crate::state::*;

/// The read-date privacy setting (`show_read_date`) and its round trip.
/// A get and a set are told apart, so a get answered after a set went out
/// never overwrites the set value: only the answer to the request named
/// here lands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReadDate {
    /// Never fetched.
    #[default]
    Unknown,
    /// `getReadDatePrivacySettings` is in flight; `known` is the value
    /// held meanwhile.
    Getting {
        request: RequestId,
        known: Option<bool>,
    },
    /// The server's value.
    Known(bool),
    /// `setReadDatePrivacySettings` is in flight; `show` is the value it
    /// sent, shown at once.
    Setting { request: RequestId, show: bool },
    /// The last get or set failed. A failed get keeps `known`; a failed
    /// set drops the optimistic value (the next fetch restores the truth).
    Failed { known: Option<bool> },
}

impl ReadDate {
    /// The value to show, if one is held.
    pub fn show(self) -> Option<bool> {
        match self {
            Self::Known(show) | Self::Setting { show, .. } => Some(show),
            Self::Getting { known, .. } | Self::Failed { known } => known,
            Self::Unknown => None,
        }
    }

    /// A get or set is in flight.
    pub fn in_flight(self) -> bool {
        matches!(self, Self::Getting { .. } | Self::Setting { .. })
    }

    /// A set is in flight (a get must not be sent over it).
    pub fn setting(self) -> bool {
        matches!(self, Self::Setting { .. })
    }

    /// A get went out as `request`.
    pub fn start_get(&mut self, request: RequestId) {
        *self = Self::Getting {
            request,
            known: self.show(),
        };
    }

    /// A set went out as `request`.
    pub fn start_set(&mut self, request: RequestId, show: bool) {
        *self = Self::Setting { request, show };
    }

    /// A send was refused: nothing is in flight for it. A request already
    /// out stays.
    pub fn send_refused(&mut self) {
        if !self.in_flight() {
            *self = Self::Failed { known: self.show() };
        }
    }

    /// The get `request` answered.
    pub fn got(&mut self, request: RequestId, show: bool) {
        if matches!(*self, Self::Getting { request: r, .. } if r == request) {
            *self = Self::Known(show);
        }
    }

    /// The set `request` was confirmed.
    pub fn set_confirmed(&mut self, request: RequestId) {
        if let Self::Setting { request: r, show } = *self
            && r == request
        {
            *self = Self::Known(show);
        }
    }

    /// `request` failed (a get keeps the value, a set drops it).
    pub fn request_failed(&mut self, request: RequestId) {
        match *self {
            Self::Getting { request: r, known } if r == request => {
                *self = Self::Failed { known };
            }
            Self::Setting { request: r, .. } if r == request => {
                *self = Self::Failed { known: None };
            }
            _ => {}
        }
    }
}

/// Who asked for a block. Only the Privacy page's own block (and unblock)
/// starts the wait of its block-list note; a block from a chat bar leaves
/// the note alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockOrigin {
    PrivacyPage,
    ChatBar,
}

/// The device-link round trip (`confirmQrCodeAuthentication`). The page
/// lock is `sessions_op`'s; this holds the request the screen that sent it
/// waits for and then how it ended. `Waiting` leaves on that request's
/// answer or error (`Done`) or when the screen's account goes away
/// (`discard`); an answer for any other request lands nowhere.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeviceLogin {
    #[default]
    Idle,
    /// The confirmation went out as `request`; the screen waits for it.
    Waiting { request: RequestId },
    /// That request ended; the screen that sent it takes the result once.
    Done {
        request: RequestId,
        result: crate::auth::DeviceLoginResult,
    },
}

impl DeviceLogin {
    /// The screen that asked went away: nobody takes the answer.
    pub fn discard(&mut self) {
        *self = Self::Idle;
    }

    /// `request` ended with `result`: kept for the screen only while it is
    /// the one waited for (`false` when nobody waits for it).
    pub fn settle(&mut self, request: RequestId, result: crate::auth::DeviceLoginResult) -> bool {
        let waits = matches!(*self, Self::Waiting { request: waited } if waited == request);
        if waits {
            *self = Self::Done { request, result };
        }
        waits
    }

    /// A confirmation is out, or its result is waiting to be taken.
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// The confirmation is still out (its result has not landed).
    pub fn is_waiting(&self) -> bool {
        matches!(self, Self::Waiting { .. })
    }

    /// The result of the one confirmation this stage holds, once: the stage
    /// returns to `Idle`. The stage is the only owner of the request, so the
    /// screen holds no copy of its id.
    pub fn take_result(&mut self) -> Option<crate::auth::DeviceLoginResult> {
        match *self {
            Self::Done { result, .. } => {
                *self = Self::Idle;
                Some(result)
            }
            _ => None,
        }
    }
}

/// The local storage clear (`optimizeStorage`): one at a time. `Clearing`
/// holds the request it waits for and leaves on that request's answer
/// (`Freed`) or error (`Failed`, the line the page shows); `Freed` and
/// `Failed` stay until the screen is reopened or the next clear starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StorageClear {
    #[default]
    Idle,
    Clearing {
        request: RequestId,
    },
    /// Bytes the last confirmed clear freed: the screen shows "{size}
    /// freed on your device!".
    Freed(i64),
    /// The clear did not go: why, for the page.
    Failed(String),
}

impl SettingsState {
    /// A `storageStatistics` answer to the automatic cleanup. A usage page
    /// that holds or waits for numbers gets the ones read from the folders;
    /// `optimizeStorage`'s own count may claim a file it failed to delete.
    pub(crate) fn cleanup_statistics(&mut self, asked: RequestId, stats: StorageStats) {
        let removal = matches!(
            self.storage_cleanup.stage(),
            crate::storage_cleanup::Stage::Removing { .. }
        );
        self.storage_cleanup
            .statistics(asked, stats.total_size, &stats.by_file_type);
        if removal {
            return;
        }
        if self.storage_stats.waits_for(asked) {
            self.storage_stats.answered(Some(asked), stats);
        } else if let Some(shown) = self.storage_stats.data_mut() {
            *shown = stats;
        }
    }

    /// A request of the automatic cleanup failed.
    pub(crate) fn cleanup_failed(&mut self, asked: RequestId) {
        self.storage_cleanup.failed(asked);
        if self.storage_stats.waits_for(asked) {
            self.storage_stats.fail("Couldn't load storage usage.");
        }
    }
}

impl StorageClear {
    pub fn is_clearing(&self) -> bool {
        matches!(self, StorageClear::Clearing { .. })
    }

    /// The `optimizeStorage` this clear waits for.
    pub fn waits_for(&self, asked: Option<RequestId>) -> bool {
        matches!(self, StorageClear::Clearing { request } if Some(*request) == asked)
    }

    /// `asked` answered with the bytes it freed: taken only by the clear
    /// that waits for it.
    pub fn answered(&mut self, asked: Option<RequestId>, freed: i64) -> bool {
        let waits = self.waits_for(asked);
        if waits {
            *self = StorageClear::Freed(freed);
        }
        waits
    }

    /// `asked` failed: only the clear that waits for it fails.
    pub fn failed_by(&mut self, asked: Option<RequestId>, why: String) -> bool {
        let waits = self.waits_for(asked);
        if waits {
            *self = StorageClear::Failed(why);
        }
        waits
    }

    pub fn freed(&self) -> Option<i64> {
        match self {
            StorageClear::Freed(bytes) => Some(*bytes),
            StorageClear::Idle | StorageClear::Clearing { .. } | StorageClear::Failed(_) => None,
        }
    }

    pub fn failed(&self) -> Option<&str> {
        match self {
            StorageClear::Failed(why) => Some(why),
            StorageClear::Idle | StorageClear::Clearing { .. } | StorageClear::Freed(_) => None,
        }
    }
}

pub struct SettingsState {
    /// Mirror of `settings::Preferences::notify_view` (tdesktop "Name" /
    /// "Text"), loaded from `prefs.json` at connect time.
    pub notify_view: crate::notify::NotifyView,
    /// Mirror of `settings::Preferences::notify_photo_previews`: a photo
    /// message's notification shows the photo.
    pub notify_photo_previews: bool,
    /// Parity slice: mirror of
    /// `settings::Preferences::inapp_sounds_enabled` (default true) —
    /// tdesktop's "Play sounds" toggle. Loaded from `prefs.json` at
    /// connect time; the notification defaults dialog writes through.
    pub inapp_sounds_enabled: bool,
    /// The app's switch, `settings::desktop_notifications` (tdesktop
    /// `desktopNotify`, toggled from Settings or the tray menu).
    pub desktop_notifications: bool,
    /// Phase 8.1: notifications decided by the reducer, drained by the UI for
    /// OS dispatch. Same-chat bursts coalesce into one entry ("N new messages").
    pub pending_notifications: Vec<QueuedNotification>,
    /// Reaction notifications waiting for what they name, and when each
    /// message was last notified about.
    pub reaction_notices: crate::state::ReactionNotices,
    /// OS alerts queued for the notifier, oldest first, each once: a
    /// notification-worthy message arrived and the UI bounces the Dock icon
    /// / flashes the taskbar (when the user wants it and the OS is not in
    /// Do Not Disturb). Queued independently of the "Desktop notifications"
    /// switch, like tdesktop's alert. Events the notifier takes, not a
    /// stage: nothing is asked and nothing answers them.
    pub pending_alerts: Vec<OsAlert>,
    /// TDLib option `disable_contact_registered_notifications`: the inverse
    /// of tdesktop's "Contact joined Telegram" event switch.
    pub disable_contact_registered_notifications: bool,
    /// Chats with an OS notification we showed (or TDLib reports active
    /// from a previous launch), and those whose toast the UI withdraws
    /// (read elsewhere or removed by TDLib; drained by the UI, which
    /// dismisses the toast). Only shown chats produce a clear.
    pub notified: ShownNotifications,
    /// `getDefaultMessageAutoDeleteTime` (seconds, 0 = off): the fetch or
    /// write in flight, the cached value, or the honest one-line failure
    /// of the last request.
    pub default_auto_delete: Fetch<i32>,
    /// Parity slice: `getSavedNotificationSounds` cache (titles / durations
    /// for the sound picker; `sound` files download on demand).
    ///
    /// `Stale` means the list changed since the last fetch
    /// (`updateSavedNotificationSounds`, an upload, a removal): the driver
    /// refetches on the next ingest. A failed fetch
    /// waits for the next change.
    pub saved_sounds: Fetch<Vec<NotificationSound>>,
    /// "Upload Sound": the file in flight, or how it ended until the
    /// screen has reacted.
    pub tone_upload: crate::tone_upload::ToneUpload,
    /// Parity slice: `getScopeNotificationSettings` results per scope; used
    /// for `use_default_*` fallback (e.g. default sound) and the scope
    /// defaults settings view.
    pub scope_notification_settings: ScopeSettings,
    /// Parity slice: `getChatNotificationSettingsExceptions` answers —
    /// chat ids with non-default notification settings per scope (the
    /// exceptions list view). No entry: never asked, or dropped as stale
    /// by `updateChatNotificationSettings`, so the page asks again; a
    /// failure stays failed until its Retry.
    pub notification_exceptions: HashMap<NotificationSettingsScope, Fetch<Vec<i64>>>,
    /// Parity slice: `updateReactionNotificationSettings` cache. No getter
    /// exists — this stays `None` until the first update arrives.
    pub reaction_notification_settings: Option<ReactionNotificationSettings>,
    /// `setScopeNotificationSettings` saves in flight: the edit shows at
    /// once (the next edit starts from it) and the answer confirms or
    /// undoes it.
    pub scope_saves: crate::state::optimistic::OptimisticSaves<
        NotificationSettingsScope,
        ScopeNotificationSettings,
    >,
    /// The same for `setReactionNotificationSettings`.
    pub reaction_saves: crate::state::optimistic::OptimisticSaves<(), ReactionNotificationSettings>,
    /// The same for `setChatNotificationSettings`, by chat: the request
    /// carries the whole object, so an edit made before the last one's
    /// update arrives must start from it.
    pub chat_saves: crate::state::optimistic::OptimisticSaves<ChatId, ChatNotificationSettings>,
    /// Phase S2: cached `getStorageStatistics` answer (aggregated by file
    /// type, TGX `TGStorageStats` style); drives the storage-usage overlay,
    /// including the "Secret media and files" category.
    pub storage_stats: Fetch<StorageStats>,
    /// Slice S4: per-network auto-download settings, the local source of
    /// truth (TDLib has no getter for the current values). Loaded from
    /// `data_storage.json` at session setup; seeded once from
    /// `getAutoDownloadSettingsPresets` when unseeded.
    pub data_storage: DataStoragePrefs,
    /// Slice S4: whether `data_storage` is on disk. The reducer marks it
    /// `Due` (a presets answer seeded it, a save was confirmed) and the
    /// driver writes it on the next ingest (the reducer cannot touch the
    /// filesystem); a write that failed leaves it `Unsaved` until the
    /// next change marks it due again.
    pub data_storage_disk: DataStorageDisk,
    /// Slice S4: last Data & Storage failure, shown on the screen
    /// (failures surface there, never as toasts — the S3 pattern).
    /// Slice S4: the failure line of each kind of Data & Storage save; it
    /// shows on the screen (never as a toast).
    pub data_storage_save: StorageSaveFailures,
    /// Batch 6: the `optimizeStorage` round trip and its result.
    pub storage_clear: StorageClear,
    /// Batch 6: the local storage limits TDLib reports (`updateOption`).
    pub storage_limits: crate::storage_limits::StorageLimits,
    /// The automatic cleanup to those limits.
    pub storage_cleanup: crate::storage_cleanup::Cleaner,
    /// B13: new-chat privacy, inactive-session TTL, 18+ option, network
    /// usage and the remember-password check.
    pub privacy_data: PrivacyData,
    /// Batch 4: new-login alert, service popups and terms of service.
    pub notices: AccountNotices,
    /// Slice A3: cached `getActiveSessions` answer (TGX `SessionsInfo`
    /// style); drives the Active Sessions overlay. Incomplete login
    /// attempts (`is_password_pending`) render in their own section.
    ///
    /// One value for the fetch: in flight, answered, or failed with the
    /// honest one-line error (classified from the TDLib error code, never the
    /// native message) of the last fetch or terminate. The cache stays
    /// visible meanwhile and the next successful fetch clears the error.
    pub sessions: Fetch<Vec<ParsedSession>>,
    /// Slice A3: a `terminateSession` / `terminateAllOtherSessions` round
    /// trip in flight (terminate buttons stay disabled meanwhile), or a
    /// terminate that succeeded — the old cache stays visible and is
    /// refetched from the authoritative answer on the next ingest (the
    /// `saved_sounds_stale` pattern); never an optimistic delete.
    pub sessions_op: crate::state::fetch::ListOp,
    /// The refusal of the last sessions change (terminate, device link, a
    /// session toggle), beside the list; the list's own fetch is not touched.
    pub sessions_note: crate::state::fetch::ChangeNote,
    /// The device-link (`confirmQrCodeAuthentication`) round trip and how
    /// it ended until the screen has reacted.
    pub device_login: DeviceLogin,
    /// Slice A7: cached `getAccountTtl` answer, in days — drives the
    /// self-destruct-if-away picker (UI half ships post-Phase-9).
    /// A `getAccountTtl` round trip is in flight, the days are known, or
    /// the read failed with the honest one-line failure (classified from
    /// the TDLib error code, never the native message); the known days
    /// stay. A write never touches it until the server confirms.
    pub account_ttl: Fetch<i32>,
    /// The account write (`setAccountTtl` or `deleteAccount`) in flight, one
    /// at a time, or its honest one-line failure: the only record of a
    /// write, so the account surfaces stay disabled while it is out.
    pub account_write: super::AccountWrite,
    /// `getSupportUser` behind Settings > Ask a Question: one ask at a time,
    /// settled by its own answer or error.
    pub support_user: Fetch<()>,
    /// Slice A4: cached `getConnectedWebsites` answer (TGX
    /// `SettingsWebsitesController` style); drives the Connected Websites
    /// overlay.
    ///
    /// One value for the fetch: in flight, answered, or failed with the
    /// honest one-line error (classified from the TDLib error code, never
    /// the native message) of the last fetch or disconnect; the cache stays
    /// visible meanwhile and the next successful fetch clears the error.
    pub connected_websites: Fetch<Vec<ParsedWebsite>>,
    /// The account's login passkeys (`crate::passkeys`).
    pub passkeys: crate::passkeys::PasskeysState,
    /// Slice A4: a `disconnectWebsite` / `disconnectAllWebsites` round trip
    /// in flight (disconnect buttons stay disabled meanwhile), or a
    /// disconnect that succeeded — the old cache stays visible and is
    /// refetched from the authoritative answer on the next ingest (the
    /// `saved_sounds_stale` pattern); never an optimistic delete.
    pub websites_op: crate::state::fetch::ListOp,
    /// The refusal of the last website disconnect, beside the list.
    pub websites_note: crate::state::fetch::ChangeNote,
    /// Parity slice: downloaded-file id → notification sound id, for files
    /// fetched as notification sounds.
    pub sound_file_ids: HashMap<i32, i64>,
    /// Parity slice: sound ids with a preview requested whose file is not
    /// local yet. When the file completes, its path lands in
    /// `pending_sound_plays`. The set belongs to the open sound picker: the
    /// UI calls `forget_sound_previews` once no picker is open, so a
    /// completion nobody waits for plays nothing.
    pub pending_sound_downloads: HashSet<i64>,
    /// Parity slice: local sound-file paths the UI should play, drained by
    /// `flush_notifications`. The reducer never spawns processes.
    pub pending_sound_plays: Vec<std::path::PathBuf>,
    /// Slice S3: per-key rule state for the Privacy screen
    /// (`userPrivacySettingShowStatus`, `ShowPhoneNumber`,
    /// `ShowProfilePhoto`, `ShowLinkInForwardedMessages`,
    /// `AllowChatInvites`; schema 1.8.67, :8981-:9003). Present only
    /// after a fetch was attempted — absent means never requested.
    pub privacy: HashMap<PrivacySettingKey, PrivacyKeyState>,
    /// Slice S3: `readDatePrivacySettings.show_read_date` (schema 1.8.67,
    /// :9026) with the request in flight, or how the last one ended.
    pub read_date: ReadDate,
    /// Slice S3: blocked user ids from `getBlockedMessageSenders`
    /// (schema 1.8.67, :14505); idle while never fetched.
    /// A blocked-senders page in flight or a failed get/set shows in the
    /// same value; the loaded ids stay meanwhile.
    pub blocked_senders: Fetch<Vec<i64>>,
    /// The refusal of the last block or unblock, beside the list: a page in
    /// flight keeps its place and the paging does not wait for a scroll.
    pub block_note: crate::state::fetch::ChangeNote,
    /// `total_count` from the last `messageSenders` answer; more pages
    /// exist while `blocked_senders.len() < blocked_total`.
    pub blocked_total: i32,
    /// MED1: local media preferences (remember-media-grouping),
    /// persisted via `settings::MediaPrefs`. Loaded at startup like
    /// `call_prefs`; the UI saves on toggle.
    pub media_prefs: MediaPrefs,
    /// Slice A6: local contacts preferences (sync toggle), persisted
    /// via `settings::ContactPrefs`. Loaded at startup like
    /// `call_prefs`; the UI saves on toggle. Client-side only — TDLib
    /// 1.8.67 has no contact-sync switch (verified concept-level; TGX
    /// implements sync client-side in `TdlibContactManager`).
    pub contact_prefs: ContactPrefs,
    /// Slice parity:chatlist-badge-settings: local badge-counter
    /// preferences (include muted/archived, messages-vs-chats),
    /// persisted via `settings::BadgePrefs`. Loaded at startup like
    /// `call_prefs`; the UI saves on toggle.
    pub badge_prefs: BadgePrefs,
    /// Slice parity:settings-language: the app language tag sent in
    /// `setTdlibParameters`, persisted via `settings::LanguagePrefs`.
    /// Loaded at startup like `call_prefs`; the UI saves on change.
    pub language_prefs: LanguagePrefs,
    /// Custom device name sent as `device_model` at startup.
    pub device_prefs: crate::settings::DevicePrefs,
    /// `parity:proxy-settings`: TDLib's proxy list, ping results and the
    /// auto-switch / IPv6 preferences.
    pub proxy: crate::proxy::ProxyState,
    /// The running or just-finished account export ("Export Telegram
    /// data"); the UI shows its progress and clears it.
    pub account_export: Option<crate::export::AccountExport>,
    /// The running or just-finished chat export; the UI shows its progress
    /// and clears it.
    pub chat_export: Option<crate::export::ChatExport>,
    /// Running "Save as HTML" exports of rich messages
    /// (`parity:menu-save-selection-html`); the driver removes each one
    /// when the UI takes its outcome.
    pub rich_html_exports: Vec<crate::rich_html::RichHtmlExport>,
    /// Cache copies the exports downloaded for themselves.
    pub export_files: ExportFiles,
    /// The `setlanguage` link whose box is open.
    pub language_link: Option<LanguageLinkLookup>,
    /// Settings → Language: packs, the switch in flight, strings to install.
    pub language: LanguageState,
    /// Quick reply shortcuts and their messages.
    pub quick_replies: QuickRepliesState,
    /// Telegram Business settings: time zones and saves in flight.
    pub business: BusinessSettingsState,
    /// Links to chat, the connected chatbot and the Business limits.
    pub business_extra: BusinessExtraState,
    /// `clearAllDraftMessages` request lifecycle.
    pub clear_drafts: ClearDraftsStage,
}

/// Stage of clearing all cloud drafts via `clearAllDraftMessages`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ClearDraftsStage {
    #[default]
    Idle,
    Clearing {
        request: RequestId,
    },
    Failed(String),
}

/// Where the Data & Storage settings stand against `data_storage.json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DataStorageDisk {
    /// What the file holds is what the session holds.
    #[default]
    Saved,
    /// The session changed them: the driver writes on its next ingest.
    Due,
    /// The last write failed (a read-only folder, a full disk): the page
    /// said so, and the next change marks them due again.
    Unsaved,
}

/// What the notifier does for the OS beside showing notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsAlert {
    /// Bounce the Dock icon / flash the taskbar for a new message.
    Attention,
}

impl SettingsState {
    /// Queue `alert` for the notifier, once until it is taken.
    pub(crate) fn queue_alert(&mut self, alert: OsAlert) {
        if !self.pending_alerts.contains(&alert) {
            self.pending_alerts.push(alert);
        }
    }

    /// The alerts queued so far, leaving none.
    pub fn take_alerts(&mut self) -> Vec<OsAlert> {
        std::mem::take(&mut self.pending_alerts)
    }

    /// The failure line of the last account-lifecycle op.
    pub fn account_error(&self) -> Option<&str> {
        self.account_ttl.error().or(self.account_write.error())
    }

    /// An account-lifecycle round trip is in flight: the surfaces stay
    /// disabled.
    pub fn account_busy(&self) -> bool {
        self.account_ttl.is_loading() || self.account_write.is_out()
    }

    /// The blocked ids loaded so far.
    pub fn blocked_ids(&self) -> &[i64] {
        self.blocked_senders.data().map_or(&[], Vec::as_slice)
    }

    /// `total_count` of the last page; more pages exist while it is above
    /// the loaded length.
    pub fn blocked_total(&self) -> i32 {
        self.blocked_total
    }

    /// A refused block or unblock: the optimistic change of `user_id`
    /// goes back, and nothing else in the list moves.
    pub fn undo_block_change(&mut self, user_id: i64, block: bool) {
        let Some(list) = self.blocked_senders.data_mut() else {
            return;
        };
        if block {
            let before = list.len();
            list.retain(|id| *id != user_id);
            if list.len() < before {
                self.blocked_total = self.blocked_total.saturating_sub(1);
            }
        } else if !list.contains(&user_id) {
            list.push(user_id);
            self.blocked_total = self.blocked_total.saturating_add(1);
        }
    }

    /// One blocked-senders page, taken only by the fetch that waits for
    /// `request`: a page asked before the list restarted (the fetch was
    /// replaced or failed since) is dropped and changes nothing, not even
    /// the total. Page 0 replaces the list; a later page extends it, without
    /// ids already there. A later page with no list left to extend ends the
    /// fetch, so it does not stay loading.
    pub fn apply_blocked_page(
        &mut self,
        request: Option<RequestId>,
        offset: i32,
        total_count: i32,
        sender_ids: Vec<i64>,
    ) {
        if !request.is_some_and(|id| self.blocked_senders.waits_for(id)) {
            return;
        }
        let held = if offset == 0 {
            Vec::new()
        } else if let Some(list) = self.blocked_senders.data_mut() {
            std::mem::take(list)
        } else {
            self.blocked_senders.cancel();
            return;
        };
        self.blocked_total = total_count;
        self.blocked_senders
            .answered(request, dedup_ids(held, sender_ids));
    }

    /// A block or unblock of `user_id` went out as `request`, applied to the
    /// list at send time. A page asked before it would replace the list
    /// without the change, so a page in flight gives way to this request:
    /// once it comes back the first page is asked again
    /// ([`Self::block_change_landed`]).
    pub fn block_change_sent(&mut self, request: RequestId, user_id: i64, blocked: bool) {
        self.blocked_senders.insert_data_if_missing(Vec::new);
        if let Some(list) = self.blocked_senders.data_mut() {
            let had = list.contains(&user_id);
            if blocked && !had {
                list.push(user_id);
                self.blocked_total = self.blocked_total.saturating_add(1);
            } else if !blocked && had {
                list.retain(|id| *id != user_id);
                self.blocked_total = self.blocked_total.saturating_sub(1);
            }
        }
        if self.blocked_senders.is_loading() {
            self.blocked_senders.begin_with(request);
        }
    }

    /// `request`, a block or unblock, came back (answered or refused): a
    /// page it replaced is fetched again (the list turns `Outdated`, and
    /// the pump asks).
    pub fn block_change_landed(&mut self, request: Option<RequestId>) {
        if request.is_some_and(|id| self.blocked_senders.waits_for(id)) {
            self.blocked_senders.outdate();
        }
    }

    /// A block or unblock of `user_id` was refused: its note says why. A
    /// sent one (`request` is known) takes its optimistic change back, and a
    /// page in flight keeps its place. One that never went out changed
    /// nothing.
    pub fn block_change_refused(
        &mut self,
        request: Option<RequestId>,
        user_id: i64,
        block: bool,
        line: String,
    ) {
        self.block_note.refused(request, line);
        if request.is_none() {
            return;
        }
        // Only the optimistic change goes back; a page fetch in flight
        // keeps its place.
        self.undo_block_change(user_id, block);
    }

    pub fn export_links(&self) -> impl Iterator<Item = &crate::export::handle::WorkerLink> {
        let chat = self.chat_export.iter().map(|export| &export.link);
        let account = self.account_export.iter().map(|export| &export.link);
        chat.chain(account)
            .chain(self.rich_html_exports.iter().map(|export| &export.link))
    }

    /// An export's request that will never be answered: its worker waits on
    /// the link for this answer, so the link is told the send failed.
    pub(crate) fn fail_lost_export(&mut self, purpose: RequestPurpose, id: RequestId) {
        match purpose {
            RequestPurpose::ExportAccount => {
                if let Some(export) = self.account_export.as_mut() {
                    export.link.fail_send(id);
                }
            }
            RequestPurpose::ExportChat => {
                if let Some(export) = self.chat_export.as_mut() {
                    export.link.fail_send(id);
                }
            }
            RequestPurpose::ExportRichHtml => {
                for export in &mut self.rich_html_exports {
                    export.link.fail_send(id);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn new() -> Self {
        Self {
            quick_replies: QuickRepliesState::default(),
            business: BusinessSettingsState::default(),
            business_extra: BusinessExtraState::default(),
            clear_drafts: ClearDraftsStage::Idle,
            notify_view: crate::notify::NotifyView::ShowPreview,
            notify_photo_previews: true,
            inapp_sounds_enabled: true,
            desktop_notifications: true,
            pending_notifications: Vec::new(),
            reaction_notices: Default::default(),
            pending_alerts: Vec::new(),
            disable_contact_registered_notifications: false,
            notified: ShownNotifications::default(),
            account_write: Default::default(),
            default_auto_delete: Fetch::Idle,
            saved_sounds: Fetch::Idle,
            tone_upload: crate::tone_upload::ToneUpload::Idle,
            scope_notification_settings: ScopeSettings::default(),
            notification_exceptions: HashMap::new(),
            reaction_notification_settings: None,
            scope_saves: Default::default(),
            reaction_saves: Default::default(),
            chat_saves: Default::default(),
            storage_stats: Fetch::Idle,
            data_storage: DataStoragePrefs::default(),
            data_storage_disk: DataStorageDisk::default(),
            data_storage_save: StorageSaveFailures::default(),
            storage_clear: StorageClear::Idle,
            storage_limits: Default::default(),
            storage_cleanup: Default::default(),
            privacy_data: Default::default(),
            notices: AccountNotices::default(),
            sessions: Fetch::Idle,
            sessions_op: Default::default(),
            sessions_note: Default::default(),
            device_login: DeviceLogin::Idle,
            account_ttl: Fetch::Idle,
            support_user: Fetch::Idle,
            connected_websites: Fetch::Idle,
            passkeys: Default::default(),
            websites_op: Default::default(),
            websites_note: Default::default(),
            sound_file_ids: HashMap::new(),
            pending_sound_downloads: HashSet::new(),
            pending_sound_plays: Vec::new(),
            privacy: HashMap::new(),
            read_date: ReadDate::Unknown,
            blocked_senders: Fetch::Idle,
            block_note: Default::default(),
            blocked_total: 0,
            media_prefs: MediaPrefs::default(),
            contact_prefs: ContactPrefs::default(),
            badge_prefs: BadgePrefs::default(),
            language_prefs: LanguagePrefs::default(),
            device_prefs: Default::default(),
            proxy: Default::default(),
            account_export: None,
            chat_export: None,
            rich_html_exports: Vec::new(),
            export_files: ExportFiles::default(),
            language_link: None,
            language: LanguageState::default(),
        }
    }
}

/// `list` followed by the ids of `more` it does not hold yet.
fn dedup_ids(mut list: Vec<i64>, more: Vec<i64>) -> Vec<i64> {
    for id in more {
        if !list.contains(&id) {
            list.push(id);
        }
    }
    list
}

impl SettingsState {
    /// The Privacy page was left: a refusal of a block shown there goes.
    pub fn leave_blocked_list(&mut self) {
        self.block_note.clear();
    }

    /// The Devices page was left: a refusal of a sessions change goes.
    pub fn leave_sessions(&mut self) {
        self.sessions_note.clear();
    }

    /// The connected websites box was closed: its refusal goes.
    pub fn leave_websites(&mut self) {
        self.websites_note.clear();
    }

    /// A terminate or a device link is out (`sessions_op`): the sessions
    /// buttons stay disabled.
    pub fn sessions_busy(&self) -> bool {
        self.sessions_op.is_mutating()
    }

    /// The Data & Storage failure line: the presets fetch, the cache clear
    /// or the last save, each from its own stage.
    pub fn data_storage_error(&self) -> Option<&str> {
        self.data_storage
            .seeded
            .failure()
            .or_else(|| self.storage_clear.failed())
            .or_else(|| self.data_storage_save.error())
    }

    /// The saved notification sounds held.
    pub fn saved_notification_sounds(&self) -> &[NotificationSound] {
        self.saved_sounds.data().map_or(&[], Vec::as_slice)
    }

    /// The "freed" line goes when the screen is reopened; a clear still on
    /// its way is not forgotten.
    pub fn reset_storage_freed(&mut self) {
        if matches!(self.storage_clear, StorageClear::Freed(_)) {
            self.storage_clear = StorageClear::Idle;
        }
    }

    /// A preview download finished: whether a picker still waits for it.
    /// Either way the request is over.
    pub fn take_sound_preview(&mut self, sound_id: i64) -> bool {
        self.pending_sound_downloads.remove(&sound_id)
    }

    /// No sound picker is open: previews asked for, and any not played yet,
    /// are no longer wanted.
    pub fn forget_sound_previews(&mut self) {
        self.pending_sound_downloads.clear();
        self.pending_sound_plays.clear();
    }
}
