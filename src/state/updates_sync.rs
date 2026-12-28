//! State behind the account-level sync updates: per-chat silent default,
//! download list totals, dice emoji list, account freeze, free speech
//! recognition quota, running live locations and age verification.
//! Pure state and copy; the UI reads it and the reducer feeds it.
use super::*;
use crate::ids::AccountKey;
use crate::ids::{ChatId, MessageId};
use crate::lang::{keys, tr, tr_with};
use crate::local_time::{civil_at, day_label};
use crate::telegram::envelope::{
    ActiveLiveShare, AgeVerificationParams, FreezeStateUpdate, ParsedFileDownload,
    SpeechTrialUpdate,
};

/// `updateFileDownloads`: totals of the whole download list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadTotals {
    pub total_size: i64,
    pub total_count: i32,
    pub downloaded_size: i64,
}

/// The account is frozen: read-only until an appeal succeeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeInfo {
    pub freezing_date: i32,
    pub deletion_date: i32,
    pub appeal_link: String,
}

/// A running live location of ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveShare {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    pub expires_at: i64,
    /// Someone opened it (`updateMessageLiveLocationViewed`).
    pub viewed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UpdatesSync {
    default_silent: HashSet<i64>,
    /// "Send silently" chosen against the chat's default, per account and
    /// chat (tdesktop's silent toggle is the channel's own setting).
    silent_choice: HashMap<(AccountKey, i64), bool>,
    pub download_totals: Option<DownloadTotals>,
    /// File names of downloads that arrived through the list sync, for
    /// files whose message is not in a loaded history.
    pub download_names: HashMap<i32, String>,
    pub dice_emojis: Vec<String>,
    pub freeze: Option<FreezeInfo>,
    pub speech_trial: Option<SpeechTrialUpdate>,
    pub live_shares: Vec<LiveShare>,
    /// The age verification the server asks for. It lives as long as the
    /// condition: how far the user took it goes with it.
    pub age_verification: Option<AgeVerification>,
}

/// How far the user took the age verification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgeCheck {
    #[default]
    NotStarted,
    /// The verification bot was opened.
    Started,
}

/// The server's age verification request and the user's progress on it.
#[derive(Debug, Clone)]
pub struct AgeVerification {
    pub params: AgeVerificationParams,
    pub check: AgeCheck,
}

/// Dice emoji Telegram supports when the server has not sent a list yet.
pub const DEFAULT_DICE_EMOJIS: [&str; 6] = [
    "\u{1F3B2}",
    "\u{1F3AF}",
    "\u{1F3C0}",
    "\u{26BD}",
    "\u{1F3B3}",
    "\u{1F3B0}",
];

impl UpdatesSync {
    pub fn set_default_silent(&mut self, chat_id: i64, silent: bool) {
        if silent {
            self.default_silent.insert(chat_id);
        } else {
            self.default_silent.remove(&chat_id);
        }
    }

    /// `chat.default_disable_notification`: sends to this chat are silent
    /// unless the user chose otherwise.
    pub fn is_default_silent(&self, chat_id: i64) -> bool {
        self.default_silent.contains(&chat_id)
    }

    /// The user's "send silently" toggle for `chat_id`; a choice that
    /// matches the chat's default is not kept.
    pub fn choose_silent(&mut self, account: &AccountKey, chat_id: i64, silent: bool) {
        let key = (account.clone(), chat_id);
        if silent == self.is_default_silent(chat_id) {
            self.silent_choice.remove(&key);
        } else {
            self.silent_choice.insert(key, silent);
        }
    }

    /// The choice kept for `chat_id`, if the user made one.
    pub fn silent_choice(&self, account: &AccountKey, chat_id: i64) -> Option<bool> {
        self.silent_choice.get(&(account.clone(), chat_id)).copied()
    }

    /// `account` logged out: its choices go.
    pub fn forget_silent_choices(&mut self, account: &AccountKey) {
        self.silent_choice.retain(|(owner, _), _| owner != account);
    }

    /// Whether a send to `chat_id` goes without sound: the user's choice,
    /// else the chat's default.
    pub fn sends_silent(&self, account: &AccountKey, chat_id: i64) -> bool {
        self.silent_choice(account, chat_id)
            .unwrap_or_else(|| self.is_default_silent(chat_id))
    }

    pub fn set_download_totals(&mut self, totals: DownloadTotals) {
        self.download_totals = (totals.total_count > 0).then_some(totals);
    }

    /// "3 files · 12.4 of 40.0 MB" style summary for the panel header.
    pub fn download_summary(&self, format_bytes: impl Fn(i64) -> String) -> Option<String> {
        let totals = self.download_totals?;
        let noun = if totals.total_count == 1 {
            "file"
        } else {
            "files"
        };
        let mut text = format!("{} {noun}", totals.total_count);
        if totals.total_size > 0 {
            text.push_str(&format!(
                " \u{b7} {} of {}",
                format_bytes(totals.downloaded_size.min(totals.total_size)),
                format_bytes(totals.total_size)
            ));
        }
        Some(text)
    }

    pub fn set_dice_emojis(&mut self, emojis: Vec<String>) {
        self.dice_emojis = emojis;
    }

    /// The emoji the send menu offers: the server list, or the known set
    /// until the server has sent one.
    pub fn dice_menu(&self) -> Vec<String> {
        if self.dice_emojis.is_empty() {
            DEFAULT_DICE_EMOJIS.iter().map(|e| e.to_string()).collect()
        } else {
            self.dice_emojis.clone()
        }
    }

    pub fn set_freeze(&mut self, state: FreezeStateUpdate) {
        self.freeze = state.is_frozen.then_some(FreezeInfo {
            freezing_date: state.freezing_date,
            deletion_date: state.deletion_date,
            appeal_link: state.appeal_link,
        });
    }

    pub fn set_speech_trial(&mut self, trial: SpeechTrialUpdate) {
        self.speech_trial = Some(trial);
    }

    /// Replace the running shares; ones we already knew keep their
    /// "viewed" mark.
    pub fn set_live_shares(&mut self, shares: Vec<ActiveLiveShare>) {
        let old = std::mem::take(&mut self.live_shares);
        self.live_shares = shares
            .into_iter()
            .map(|share| LiveShare {
                chat_id: share.chat_id,
                message_id: share.message_id,
                expires_at: share.expires_at,
                viewed: old.iter().any(|o| {
                    o.viewed && o.chat_id == share.chat_id && o.message_id == share.message_id
                }),
            })
            .collect();
    }

    pub fn mark_live_viewed(&mut self, chat_id: ChatId, message_id: MessageId) {
        if let Some(share) = self
            .live_shares
            .iter_mut()
            .find(|s| s.chat_id == chat_id && s.message_id == message_id)
        {
            share.viewed = true;
        }
    }

    /// Shares still running at `now`.
    pub fn live_shares_at(&self, now: i64) -> impl Iterator<Item = &LiveShare> {
        self.live_shares.iter().filter(move |s| s.expires_at > now)
    }

    /// The server repeats, changes or lifts the request. A repeat of the
    /// same request keeps the user's progress; a different one (or lifting
    /// it) ends the check, so the start made for the old request does not
    /// count for the new one.
    pub fn set_age_verification(&mut self, parameters: Option<AgeVerificationParams>) {
        let check = self
            .age_verification
            .as_ref()
            .filter(|verification| Some(&verification.params) == parameters.as_ref())
            .map(|verification| verification.check)
            .unwrap_or_default();
        self.age_verification = parameters.map(|params| AgeVerification { params, check });
    }

    /// The user opened the verification bot.
    pub fn start_age_check(&mut self) {
        if let Some(verification) = self.age_verification.as_mut() {
            verification.check = AgeCheck::Started;
        }
    }

    /// Whether the user already started the verification being asked for.
    pub fn age_check_started(&self) -> bool {
        self.age_verification
            .as_ref()
            .is_some_and(|verification| verification.check == AgeCheck::Started)
    }
}

/// Turning on "Show 18+ Content" needs the age verification prompt while
/// the server asks for one and the user has not started it yet.
pub fn age_gate_blocks(turning_on: bool, verification_needed: bool, started: bool) -> bool {
    turning_on && verification_needed && !started
}

/// "Sharing live location in 2 chats" for the strip above the chat.
pub fn live_strip_label(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "Sharing your live location".to_string(),
        n => format!("Sharing your live location in {n} chats"),
    }
}

/// Time left of a share as "42 min left" / "1 h 05 min left" / "No time limit".
pub fn live_left_label(expires_at: i64, now: i64) -> String {
    if expires_at == i64::MAX {
        return "No time limit".into();
    }
    let left = (expires_at - now).max(0);
    if left >= 3600 {
        format!("{} h {:02} min left", left / 3600, (left % 3600) / 60)
    } else if left >= 60 {
        format!("{} min left", (left + 59) / 60)
    } else {
        format!("{left} s left")
    }
}

/// The toast after a free transcription used up part of the quota
/// (tdesktop `ShowTrialTranscribesToast`, shown when the remaining count
/// changes). Premium accounts and accounts without a quota never see it;
/// the first update of a session only records the count.
pub fn speech_trial_toast(
    previous: Option<SpeechTrialUpdate>,
    trial: SpeechTrialUpdate,
    premium: bool,
    now: i64,
) -> Option<String> {
    let previous = previous?;
    (!premium && trial.supported() && previous.left_count != trial.left_count)
        .then(|| speech_trial_hint(&trial, now))
}

/// tdesktop `lng_audio_transcribe_trials_left` / `_trials_over` text for
/// the free voice-to-text quota.
pub fn speech_trial_hint(trial: &SpeechTrialUpdate, now: i64) -> String {
    let date = speech_trial_reset_label(trial, now);
    if trial.left_count > 0 {
        let noun = if trial.left_count == 1 {
            "transcription"
        } else {
            "transcriptions"
        };
        format!(
            "You have {} free {noun} left until {date}.",
            trial.left_count
        )
    } else {
        tr_with(
            keys::AUDIO_TRANSCRIBE_TRIALS_OVER,
            &[
                ("date", &date),
                ("link", tr(keys::SETTINGS_PRIVACY_PREMIUM_LINK)),
            ],
        )
    }
}

/// The transcribe button is locked: a free account that used its weekly
/// transcriptions before the quota resets (tdesktop
/// `TranscribeButton::hasLock`).
pub fn speech_trial_locked(trial: Option<SpeechTrialUpdate>, premium: bool, now: i64) -> bool {
    !premium
        && trial
            .is_some_and(|trial| trial.left_count == 0 && i64::from(trial.next_reset_date) > now)
}

/// The day the free transcription quota resets.
pub fn speech_trial_reset_label(trial: &SpeechTrialUpdate, now: i64) -> String {
    day_label(
        &civil_at(i64::from(trial.next_reset_date), 0),
        &civil_at(now, 0),
    )
}

/// The frozen-account appeal deadline as a date.
pub fn freeze_deadline_label(info: &FreezeInfo, now: i64) -> String {
    day_label(
        &civil_at(i64::from(info.deletion_date), 0),
        &civil_at(now, 0),
    )
}

/// "You must be 18 or over" copy for the age verification dialog.
pub fn age_verification_about(params: &AgeVerificationParams) -> String {
    if params.min_age > 0 {
        format!(
            "To view this content you need to confirm you are {} or older.",
            params.min_age
        )
    } else {
        "To view this content you need to confirm your age.".to_string()
    }
}

/// `t.me` link of the verification bot, or `None` when the name is empty.
pub fn age_verification_bot_url(params: &AgeVerificationParams) -> Option<String> {
    let name = params.verification_bot_username.trim_start_matches('@');
    (!name.is_empty()).then(|| format!("https://t.me/{name}"))
}

impl Session {
    /// A download that appeared in the list, possibly started on another
    /// device: track it like one started here.
    pub(crate) fn apply_download_added(&mut self, download: ParsedFileDownload) {
        self.remember_message_files(&download.files);
        let id = download.file_id;
        if let Some(name) = download.name {
            self.sync.download_names.insert(id, name);
        }
        match (download.chat_id, download.message_id) {
            (Some(chat_id), Some(message_id)) => {
                self.media.downloads.note_origin(id, chat_id, message_id);
            }
            (Some(chat_id), None) => self.media.downloads.note_chat(id, chat_id),
            _ => {}
        }
        if download.complete_date != 0 {
            self.media.downloads.record_finished(id);
            self.queue_folder_save_from_map(id);
            self.media.downloads.forget(id);
        } else {
            self.media.downloads.adopt(id, download.is_paused);
        }
    }

    /// The answer to the search for downloads a low or full disk paused
    /// before this TDLib instance: the ones still paused whose message was
    /// saved come back as tracked downloads, due for a resume
    /// (`ConnectDriver::resume_disk_paused_found`), or held for the next
    /// healthy reading if the disk went low again meanwhile. Saved messages
    /// the list no longer has are dropped; a pause saved or undone since the
    /// search went out is left as it stands.
    pub(crate) fn apply_disk_paused_found(
        &mut self,
        request: RequestId,
        found: Vec<ParsedFileDownload>,
    ) {
        let DiskSearch::Asked {
            request: asked_as,
            keys: asked,
            ..
        } = self.media.disk_search.clone()
        else {
            return;
        };
        if asked_as != request {
            return;
        }
        self.media.disk_search = DiskSearch::Done;
        let low = self.media.disk.is_pressed();
        let mut held = std::collections::BTreeSet::new();
        for download in found {
            let key = download
                .chat_id
                .zip(download.message_id)
                .map(|(chat, message)| (chat.0, message));
            let saved = &self.settings.data_storage.disk_paused;
            let wanted = key.filter(|key| asked.contains(key) && saved.contains(key));
            if let Some(key) = wanted.filter(|_| download.is_paused && download.complete_date == 0)
            {
                let id = download.file_id;
                self.apply_download_added(download);
                if low {
                    held.insert(key);
                    self.media.disk_paused.hold(id);
                } else {
                    self.media.disk_resume_due.push(id);
                }
            }
        }
        self.media.disk_paused.forget_unheld(
            &mut self.settings.data_storage.disk_paused,
            &asked,
            &held,
        );
    }

    /// The download left the list (removed here or on another device).
    pub(crate) fn apply_download_removed(&mut self, file_id: i32) {
        self.media.downloads.forget(file_id);
        self.media.downloads.drop_finished(file_id);
        self.sync.download_names.remove(&file_id);
    }

    /// Whether sends should be refused locally: a frozen account is read-only.
    pub fn is_frozen(&self) -> bool {
        self.sync.freeze.is_some()
    }
}
