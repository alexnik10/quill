//! What the message context menu offers per message type, as plain data.
//!
//! The menu follows Telegram Desktop's `FillContextMenuItems` order
//! (`history/view/history_view_context_menu.cpp`): Reply, Copy Selected,
//! then the "top" actions (Go To Message, View Comments, Edit, Pin), then
//! the media's own actions (`AddPhotoActions` / `AddDocumentActions`),
//! Copy Text, Translate, the link copy, Copy Post/Message Link, Forward,
//! Send Now, Delete, Report, Select, and last the "who saw it" row and
//! the date line. The orders below are the single source for that
//! sequence; the UI sorts its rows by them.
#![deny(clippy::indexing_slicing)]

use crate::ids::FileId;
use crate::lang::format::{split_bold, unmarked};
use crate::lang::{keys, tr, tr_with, trn};
use crate::local_time::{CivilTime, day_label, hhmm};
use crate::telegram::envelope::{MessageContent, MessageReadDate};

/// Sort keys for the rows of the message menu, in Telegram Desktop's order.
pub mod order {
    pub const OPEN_LINK: u8 = 4;
    pub const REPLY: u8 = 10;
    /// "Reply with timecode" follows Reply on a playing voice message.
    pub const REPLY_TIMECODE: u8 = 11;
    /// "Reply in Another Chat" is Quill's own row. A voice message can show it
    /// together with the timecode row, so it gets its own slot after it.
    pub const REPLY_ELSEWHERE: u8 = 12;
    pub const COPY_SELECTED: u8 = 13;
    /// "Translate Selected Text" (`ui/translate_ui.rs`).
    pub const TRANSLATE_SELECTED: u8 = 14;
    pub const GO_TO_MESSAGE: u8 = 15;
    pub const VIEW_COMMENTS: u8 = 16;
    pub const EDIT: u8 = 20;
    /// "Add Fact Check" / "Edit Fact Check" follows Edit.
    pub const FACT_CHECK: u8 = 21;
    pub const PIN: u8 = 30;
    /// "Statistics" of a channel post follows Pin (tdesktop).
    pub const STATISTICS: u8 = 31;
    /// First slot of the media block; each action adds its own
    /// [`MediaAction::slot`](super::MediaAction::slot), `MEDIA_SLOTS` wide.
    pub const MEDIA: u8 = 32;
    pub const COPY_TEXT: u8 = 46;
    pub const COPY_LINK: u8 = 47;
    /// "Translate" (`ui/translate_ui.rs`).
    pub const TRANSLATE: u8 = 48;
    /// "View in Explorer" of a TON address sits right after Translate.
    pub const TON_EXPLORER: u8 = 49;
    /// "Send Money" to a TON address follows View in Explorer.
    pub const TON_SEND_MONEY: u8 = 50;
    pub const COPY_POST_LINK: u8 = 51;
    /// "Summarize Post" / "Show Original" (`ui/summary_ui.rs`).
    pub const SUMMARIZE: u8 = 52;
    pub const FORWARD: u8 = 55;
    /// "Add Offer" follows Forward (tdesktop `AddOfferAction`).
    pub const ADD_OFFER: u8 = 56;
    /// "Poll Stats" (`getPollVoteStatistics`).
    pub const POLL_STATS: u8 = 58;
    /// "Retract vote" sits above "Stop Poll" (`AddPollActions`).
    pub const RETRACT_VOTE: u8 = 59;
    pub const STOP_POLL: u8 = 60;
    pub const SEND_NOW: u8 = 61;
    pub const RETRY: u8 = 63;
    pub const DELETE: u8 = 65;
    pub const REPORT: u8 = 70;
    pub const SELECT: u8 = 75;
    pub const RESCHEDULE: u8 = 77;
    /// The "N Seen" / "N Reacted" row and the date line follow a separator.
    pub const AUDIENCE: u8 = 95;
    /// A private chat's read time, under its date line (which takes AUDIENCE).
    pub const PRIVATE_READ: u8 = 96;
    pub const SENT: u8 = 97;
    /// "This message contains emoji from X pack" closes the menu.
    pub const EMOJI_PACKS: u8 = 99;
}

/// Width of the media block in sort keys: one fixed slot per [`MediaAction`],
/// taken from [`MediaAction::ALL`].
pub const MEDIA_SLOTS: usize = MediaAction::ALL.len();

const _: () = assert!(order::MEDIA as usize + MEDIA_SLOTS <= order::COPY_TEXT as usize);

/// The kinds of message content that carry a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Video,
    Animation,
    Document,
    Audio,
    Voice,
    VideoNote,
    Sticker,
}

/// The file behind a media message and how the menu names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaTarget {
    pub kind: MediaKind,
    pub file_id: FileId,
    /// The file's own name ("" when TDLib sends none).
    pub file_name: String,
    /// What "Copy Filename" copies: a document's file name, an audio's
    /// "Performer - Title"; nothing for stickers, GIFs, videos and voice.
    pub copy_name: Option<String>,
    pub set_id: i64,
    pub duration: i32,
    pub title: String,
    pub performer: String,
}

/// The media file of a message, if it has one.
pub fn media_target(content: &MessageContent) -> Option<MediaTarget> {
    let empty = |kind, file_id: FileId| MediaTarget {
        kind,
        file_id,
        file_name: String::new(),
        copy_name: None,
        set_id: 0,
        duration: 0,
        title: String::new(),
        performer: String::new(),
    };
    let target = match content {
        MessageContent::Photo(photo) => empty(MediaKind::Photo, photo.open_file_id()?),
        MessageContent::Video(video) => MediaTarget {
            file_name: video.file_name.clone(),
            duration: video.duration,
            ..empty(MediaKind::Video, video.file_id)
        },
        MessageContent::Animation(animation) => MediaTarget {
            file_name: animation.file_name.clone(),
            duration: animation.duration,
            ..empty(MediaKind::Animation, animation.file_id)
        },
        MessageContent::Document(document) => MediaTarget {
            file_name: document.file_name.clone(),
            copy_name: Some(document.file_name.clone()).filter(|name| !name.is_empty()),
            ..empty(MediaKind::Document, document.file_id)
        },
        MessageContent::Audio(audio) => MediaTarget {
            file_name: audio.file_name.clone(),
            copy_name: Some(song_name(&audio.performer, &audio.title, &audio.file_name))
                .filter(|name| !name.is_empty()),
            duration: audio.duration,
            title: audio.title.clone(),
            performer: audio.performer.clone(),
            ..empty(MediaKind::Audio, audio.file_id)
        },
        MessageContent::VoiceNote(voice) => MediaTarget {
            duration: voice.duration,
            ..empty(MediaKind::Voice, voice.file_id)
        },
        MessageContent::VideoNote(note) => MediaTarget {
            duration: note.duration,
            ..empty(MediaKind::VideoNote, note.file_id)
        },
        MessageContent::Sticker(sticker) => MediaTarget {
            set_id: sticker.set_id,
            ..empty(MediaKind::Sticker, sticker.file_id)
        },
        _ => return None,
    };
    (target.file_id.0 > 0).then_some(target)
}

/// "Performer - Title", falling back to whichever half exists, then the
/// file name (Telegram Desktop `FormatSongNameFor`).
pub fn song_name(performer: &str, title: &str, file_name: &str) -> String {
    match (performer.trim(), title.trim()) {
        ("", "") => file_name.to_string(),
        ("", title) => title.to_string(),
        (performer, "") => performer.to_string(),
        (performer, title) => format!("{performer} - {title}"),
    }
}

/// Where the media file is, read from the download tracker and the disk when
/// the menu is built (never stored): a download running (the menu then only
/// offers to cancel it), on disk, or neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaFileView {
    #[default]
    Remote,
    Downloading,
    Local,
}

/// What is known about the media right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MediaFacts {
    pub file: MediaFileView,
    /// Saving the content is allowed (`messageProperties.can_be_saved`,
    /// which is false in a protected chat).
    pub can_save: bool,
    /// The sticker's set is installed.
    pub set_installed: bool,
    /// The sticker is one of the favorites (`None` until they load).
    pub favorite: Option<bool>,
    /// The animation is already among the saved GIFs (`None` until they
    /// load).
    pub gif_saved: Option<bool>,
    /// The message is in Saved Messages (no "Save to Saved Messages").
    pub in_saved_messages: bool,
    /// The song or voice message fits the notification-tone limits.
    pub tone_ok: bool,
    /// The song is among the current user's saved music (`None` until
    /// `isProfileAudio` answers; tdesktop treats that as not saved).
    pub in_profile: Option<bool>,
    /// A set-less sticker may join one of the user's own sticker sets
    /// (there is one, and the sticker is animated or larger than an emoji).
    pub joins_sticker_set: bool,
    /// ... or one of the user's own emoji sets (animated, or at most 100 px).
    pub joins_emoji_set: bool,
    /// Native Quick Look file preview is available on this window.
    pub can_preview: bool,
}

/// How long, how big and how many notification tones Telegram accepts
/// (`notification_sound_*_max`; Telegram Desktop's `Api::Ringtones` defaults
/// when the server sends none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToneLimits {
    pub max_size: i64,
    pub max_duration: i32,
    pub max_count: usize,
}

impl Default for ToneLimits {
    fn default() -> Self {
        Self {
            max_size: 100 * 1024,
            max_duration: 5,
            max_count: 100,
        }
    }
}

/// `AddSaveSoundForNotifications`: only songs and voice messages that fit
/// the limits, while the saved list still has room.
pub fn tone_offered(
    target: &MediaTarget,
    size: i64,
    saved_count: usize,
    limits: ToneLimits,
) -> bool {
    matches!(target.kind, MediaKind::Audio | MediaKind::Voice)
        && size <= limits.max_size
        && target.duration <= limits.max_duration
        && saved_count < limits.max_count
}

mod media_actions;
pub use media_actions::MediaAction;

/// The media actions for a message, in Telegram Desktop's order
/// (`AddPhotoActions`, `AddDocumentActions`).
pub fn media_actions(target: &MediaTarget, facts: &MediaFacts) -> Vec<MediaAction> {
    let mut actions = Vec::new();
    if target.kind == MediaKind::Photo {
        if facts.can_save {
            actions.push(MediaAction::SaveAs);
            actions.push(MediaAction::CopyImage);
        }
        return actions;
    }
    if facts.file == MediaFileView::Downloading {
        return vec![MediaAction::CancelDownload];
    }
    if target.kind == MediaKind::Animation {
        // A GIF that is not on disk (not autoplayed) can be opened.
        if facts.file != MediaFileView::Local {
            actions.push(MediaAction::OpenGif);
        }
        if facts.can_save && facts.gif_saved != Some(true) {
            actions.push(MediaAction::SaveGif);
        }
    }
    if target.kind == MediaKind::Sticker {
        if target.set_id != 0 {
            actions.push(MediaAction::ViewStickerSet {
                installed: facts.set_installed,
            });
        } else {
            if facts.joins_sticker_set {
                actions.push(MediaAction::AddToSet { emoji: false });
            }
            if facts.joins_emoji_set {
                actions.push(MediaAction::AddToSet { emoji: true });
            }
        }
        if let Some(favorite) = facts.favorite {
            actions.push(MediaAction::ToggleFavorite { remove: favorite });
        }
    }
    if facts.file == MediaFileView::Local {
        if target.kind == MediaKind::Document && facts.can_save && facts.can_preview {
            actions.push(MediaAction::QuickLook);
        }
        actions.push(MediaAction::ShowInFolder);
    }
    if facts.can_save && facts.tone_ok {
        actions.push(MediaAction::SaveForNotifications);
    }
    if facts.can_save {
        if song_can_be_saved_to(target, facts) {
            actions.push(MediaAction::SaveTo);
        } else {
            actions.push(MediaAction::SaveAs);
        }
        if target.copy_name.is_some() {
            actions.push(MediaAction::CopyFilename);
        }
    }
    actions
}

/// `AddSaveDocumentAction`: a song gets the "Save to..." submenu, unless it
/// is already in the profile and sits in Saved Messages, where only the file
/// is left to save.
pub fn song_can_be_saved_to(target: &MediaTarget, facts: &MediaFacts) -> bool {
    target.kind == MediaKind::Audio
        && target.duration > 0
        && !(facts.in_saved_messages && facts.in_profile == Some(true))
}

/// What the "who saw it" row means for a message (Telegram Desktop
/// `DetectSeenType`): voice notes are "listened", round videos "watched".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenKind {
    Seen,
    Listened,
    Watched,
}

pub fn seen_kind(content: &MessageContent) -> SeenKind {
    match content {
        MessageContent::VoiceNote(_) => SeenKind::Listened,
        MessageContent::VideoNote(_) => SeenKind::Watched,
        _ => SeenKind::Seen,
    }
}

/// "3 Seen", "1 Listened", "Nobody Viewed" ... (`lng_context_seen_*`).
pub fn seen_label(kind: SeenKind, count: usize) -> String {
    match (kind, count) {
        (SeenKind::Seen, 0) => tr(keys::CONTEXT_SEEN_TEXT_NONE).to_owned(),
        (SeenKind::Seen, n) => trn(keys::CONTEXT_SEEN_TEXT, n),
        (SeenKind::Listened, 0) => tr(keys::CONTEXT_SEEN_LISTENED_NONE).to_owned(),
        (SeenKind::Listened, n) => trn(keys::CONTEXT_SEEN_LISTENED, n),
        // Telegram Desktop words the round-video row "Listened" too.
        (SeenKind::Watched, 0) => tr(keys::CONTEXT_SEEN_WATCHED_NONE).to_owned(),
        (SeenKind::Watched, n) => trn(keys::CONTEXT_SEEN_WATCHED, n),
    }
}

/// "3 Reacted", "Nobody Reacted" (`lng_context_seen_reacted*`).
pub fn reacted_label(count: usize) -> String {
    if count == 0 {
        tr(keys::CONTEXT_SEEN_REACTED_NONE).to_owned()
    } else {
        trn(keys::CONTEXT_SEEN_REACTED, count)
    }
}

/// "today at 12:34", "yesterday at 12:34", "Oct 6 at 12:34"
/// (`FormatReadDate`).
pub fn read_date_label(date: &CivilTime, now: &CivilTime) -> String {
    crate::message_menu_origin::original_date_text(date, now)
}

/// The private-chat "seen" line for an outgoing message
/// (`getMessageReadDate`).
pub fn read_status_label(read: MessageReadDate, now: &CivilTime) -> String {
    match read {
        MessageReadDate::Read(unix) => {
            let date = crate::local_time::civil_local(i64::from(unix));
            tr_with(
                keys::Q_CHAT_SEEN_AT,
                &[("date", &read_date_label(&date, now))],
            )
        }
        MessageReadDate::Unread => tr(keys::Q_CHAT_NOT_SEEN_YET).to_owned(),
        MessageReadDate::TooOld => tr(keys::Q_CHAT_SEEN_A_LONG_TIME_AGO).to_owned(),
        MessageReadDate::UserPrivacyRestricted | MessageReadDate::MyPrivacyRestricted => {
            tr(keys::Q_CHAT_SEEN_TIME_HIDDEN).to_owned()
        }
    }
}

/// The footer line about custom emoji packs (`lng_context_animated_emoji`
/// and `lng_context_animated_emoji_many`): the text before the bold part,
/// the bold part, the text after. One known pack is named; otherwise the
/// packs are counted. `None` when the message uses no pack.
pub fn emoji_pack_footer(packs: usize, name: Option<&str>) -> Option<(String, String, String)> {
    if packs == 0 {
        return None;
    }
    let text = match (packs, name.filter(|name| !name.is_empty())) {
        (1, Some(name)) => tr_with(keys::CONTEXT_ANIMATED_EMOJI, &[("name", &unmarked(name))]),
        (count, _) => trn(keys::CONTEXT_ANIMATED_EMOJI_MANY, count),
    };
    // A translation without a bold run still shows, all plain.
    let (plain, bold) = split_bold(&text);
    let bold = bold.first().cloned().unwrap_or(plain.len()..plain.len());
    let part = |range: std::ops::Range<usize>| plain.get(range).unwrap_or_default().to_owned();
    Some((
        part(0..bold.start),
        part(bold.clone()),
        part(bold.end..plain.len()),
    ))
}

/// "Sent today at 12:34" (`lng_context_sent_today` and its siblings).
pub fn sent_label(date: &CivilTime, now: &CivilTime) -> String {
    let time = hhmm(date);
    match now.day_number() - date.day_number() {
        0 => tr_with(keys::Q_CHAT_SENT_TODAY, &[("time", &time)]),
        1 => tr_with(keys::Q_CHAT_SENT_YESTERDAY, &[("time", &time)]),
        _ => tr_with(
            keys::Q_CHAT_SENT_DATE,
            &[("date", &day_label(date, now)), ("time", &time)],
        ),
    }
}

/// "today at 12:36": the bare date of the Edited row. tdesktop's
/// `WhenEdited` shows only the date; the pencil icon says what it is.
pub fn edited_label(date: &CivilTime, now: &CivilTime) -> String {
    read_date_label(date, now)
}

/// The file name "Save As..." proposes: the file's own name, else the
/// local file's name, with the audio's "Performer - Title" preferred over
/// a bare id-like name.
pub fn suggested_save_name(target: &MediaTarget, local_name: &str) -> String {
    if !target.file_name.is_empty() {
        return crate::export::names::safe_file_name(&target.file_name);
    }
    let extension = std::path::Path::new(local_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    match (&target.copy_name, extension) {
        (Some(name), "") => name.clone(),
        (Some(name), ext) => format!("{name}.{ext}"),
        (None, _) => local_name.to_string(),
    }
}

/// Telegram Desktop's wording for the link item: a supergroup gets "Copy
/// Message Link", a channel "Copy Post Link"
/// (`lng_context_copy_message_link` / `lng_context_copy_post_link`).
pub fn copy_link_label(is_channel: bool) -> &'static str {
    if is_channel {
        tr(keys::Q_CHAT_COPY_POST_LINK)
    } else {
        tr(keys::Q_CHAT_COPY_MESSAGE_LINK)
    }
}

/// "Add Fact Check" or, once one exists, "Edit Fact Check"
/// (`lng_context_add_factcheck` / `lng_context_edit_factcheck`).
pub fn fact_check_label(has_fact_check: bool) -> &'static str {
    if has_fact_check {
        tr(keys::Q_CHAT_EDIT_FACT_CHECK)
    } else {
        tr(keys::Q_CHAT_ADD_FACT_CHECK)
    }
}

/// A playback position as Telegram Desktop writes it into a reply
/// (`Ui::FormatDurationText`): "0:07", "12:03" or "1:02:03".
pub fn timecode_text(position_secs: f64) -> String {
    let total = position_secs.max(0.0) as u64;
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// "Reply with timecode" is offered on a voice message that is playing (or
/// paused part-way) when the chat takes replies.
pub fn timecode_offered(content: &MessageContent, playing_now: bool, can_reply: bool) -> bool {
    playing_now && can_reply && matches!(content, MessageContent::VoiceNote(_))
}

/// What the composer receives for the timecode: a space first when the text
/// before the cursor does not end in whitespace, and a space after
/// (`Menu::InsertTextAtCursor`).
pub fn timecode_insertion(before_cursor: &str, timecode: &str) -> String {
    let space_first = before_cursor
        .chars()
        .last()
        .is_some_and(|c| !c.is_whitespace());
    format!("{}{timecode} ", if space_first { " " } else { "" })
}

/// The note after "Copy Post Link" / "Copy Message Link": a public link says
/// so, a private one warns that only members can open it
/// (`lng_channel_public_link_copied` / `lng_context_about_private_link`).
pub fn link_copied_note(public: bool) -> &'static str {
    if public {
        tr(keys::CHANNEL_PUBLIC_LINK_COPIED)
    } else {
        tr(keys::CONTEXT_ABOUT_PRIVATE_LINK)
    }
}

/// Telegram Desktop's line under a menu with nothing to copy or forward
/// (`lng_context_noforwards_info_*`).
pub fn noforwards_info(is_channel: bool, is_group: bool, is_bot: bool, mine: bool) -> &'static str {
    if is_channel {
        tr(keys::CONTEXT_NOFORWARDS_INFO_CHANNEL)
    } else if is_group {
        tr(keys::CONTEXT_NOFORWARDS_INFO_GROUP)
    } else if is_bot {
        tr(keys::CONTEXT_NOFORWARDS_INFO_BOT)
    } else if mine {
        tr(keys::CONTEXT_NOFORWARDS_INFO_MINE)
    } else {
        tr(keys::Q_CHAT_NOFORWARDS_INFO_CHAT)
    }
}

/// [`noforwards_info`] with the peer named in a private chat the other
/// side restricted (`lng_context_noforwards_info_his`).
pub fn noforwards_text(
    is_channel: bool,
    is_group: bool,
    is_bot: bool,
    mine: bool,
    peer: Option<&str>,
) -> String {
    match peer {
        Some(name) if !is_channel && !is_group && !is_bot && !mine => {
            tr_with(keys::CONTEXT_NOFORWARDS_INFO_HIS, &[("user", name)])
        }
        _ => noforwards_info(is_channel, is_group, is_bot, mine).to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn emoji_pack_footer_names_one_pack_or_counts_them() {
        use super::emoji_pack_footer;
        assert_eq!(emoji_pack_footer(0, Some("x")), None);
        assert_eq!(
            emoji_pack_footer(1, Some("Fun")),
            Some((
                "This message contains emoji from ".into(),
                "Fun pack".into(),
                ".".into()
            ))
        );
        assert_eq!(emoji_pack_footer(1, None).unwrap().1, "1 pack");
        assert_eq!(emoji_pack_footer(1, Some("")).unwrap().1, "1 pack");
        assert_eq!(emoji_pack_footer(3, Some("Fun")).unwrap().1, "3 packs");
    }

    use crate::local_time::civil_at;
    use crate::message_menu::{
        MediaAction, MediaFacts, MediaFileView, MediaKind, MediaTarget, ToneLimits,
        copy_link_label, fact_check_label, link_copied_note, media_actions, media_target,
        reacted_label, read_date_label, read_status_label, seen_kind, seen_label, sent_label,
        song_name, timecode_insertion, timecode_offered, timecode_text, tone_offered,
    };
    use crate::telegram::envelope::{MessageContent, MessageReadDate};

    // 2026-09-28 21:42 UTC, a Monday.
    const NOW: i64 = 1_790_631_720;

    fn target(kind: MediaKind) -> MediaTarget {
        MediaTarget {
            kind,
            file_id: crate::ids::FileId(5),
            file_name: "name.bin".into(),
            copy_name: Some("name.bin".into()),
            set_id: 0,
            duration: 0,
            title: String::new(),
            performer: String::new(),
        }
    }

    fn local() -> MediaFacts {
        MediaFacts {
            file: MediaFileView::Local,
            can_save: true,
            ..MediaFacts::default()
        }
    }

    #[test]
    fn a_set_less_sticker_offers_the_owned_sets_it_fits() {
        let sticker = target(MediaKind::Sticker);
        let facts = MediaFacts {
            joins_sticker_set: true,
            joins_emoji_set: true,
            favorite: Some(false),
            ..local()
        };
        assert_eq!(
            media_actions(&sticker, &facts),
            vec![
                MediaAction::AddToSet { emoji: false },
                MediaAction::AddToSet { emoji: true },
                MediaAction::ToggleFavorite { remove: false },
                MediaAction::ShowInFolder,
                MediaAction::SaveAs,
                MediaAction::CopyFilename,
            ]
        );
        assert_eq!(
            MediaAction::AddToSet { emoji: true }.label(false),
            "Add to Emoji Set"
        );
        // A sticker in a set shows the set instead.
        let in_set = MediaTarget {
            set_id: 77,
            ..sticker
        };
        assert!(!media_actions(&in_set, &facts).contains(&MediaAction::AddToSet { emoji: false }));
    }

    #[test]
    fn photo_offers_save_as_and_copy_image_when_saving_is_allowed() {
        assert_eq!(
            media_actions(&target(MediaKind::Photo), &local()),
            vec![MediaAction::SaveAs, MediaAction::CopyImage]
        );
        let protected = MediaFacts {
            can_save: false,
            ..local()
        };
        assert!(media_actions(&target(MediaKind::Photo), &protected).is_empty());
    }

    #[test]
    fn downloading_documents_only_offer_cancel() {
        let facts = MediaFacts {
            file: MediaFileView::Downloading,
            ..local()
        };
        for kind in [MediaKind::Document, MediaKind::Video, MediaKind::Audio] {
            assert_eq!(
                media_actions(&target(kind), &facts),
                vec![MediaAction::CancelDownload]
            );
        }
    }

    #[test]
    fn document_in_telegram_desktop_order() {
        assert_eq!(
            media_actions(&target(MediaKind::Document), &local()),
            vec![
                MediaAction::ShowInFolder,
                MediaAction::SaveAs,
                MediaAction::CopyFilename
            ]
        );
        // Not downloaded: nothing to show in the folder.
        let remote = MediaFacts {
            file: MediaFileView::Remote,
            ..local()
        };
        assert_eq!(
            media_actions(&target(MediaKind::Document), &remote),
            vec![MediaAction::SaveAs, MediaAction::CopyFilename]
        );
        // Native Quick Look shows for local, savable documents when the window supports it.
        let previewable = MediaFacts {
            can_preview: true,
            ..local()
        };
        assert_eq!(
            media_actions(&target(MediaKind::Document), &previewable),
            vec![
                MediaAction::QuickLook,
                MediaAction::ShowInFolder,
                MediaAction::SaveAs,
                MediaAction::CopyFilename
            ]
        );
        assert!(
            !media_actions(
                &target(MediaKind::Document),
                &MediaFacts {
                    can_save: false,
                    ..previewable
                }
            )
            .contains(&MediaAction::QuickLook)
        );
        assert!(
            !media_actions(
                &target(MediaKind::Document),
                &MediaFacts {
                    file: MediaFileView::Remote,
                    ..previewable
                }
            )
            .contains(&MediaAction::QuickLook)
        );
        assert!(
            !media_actions(
                &target(MediaKind::Document),
                &MediaFacts {
                    file: MediaFileView::Downloading,
                    ..previewable
                }
            )
            .contains(&MediaAction::QuickLook)
        );
        for kind in [MediaKind::Video, MediaKind::Audio, MediaKind::Photo] {
            assert!(
                !media_actions(&target(kind), &previewable).contains(&MediaAction::QuickLook),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn video_and_voice_have_no_copy_filename() {
        let mut video = target(MediaKind::Video);
        video.copy_name = None;
        assert_eq!(
            media_actions(&video, &local()),
            vec![MediaAction::ShowInFolder, MediaAction::SaveAs]
        );
    }

    #[test]
    fn gif_offers_open_when_not_on_disk_and_add_to_gifs_once() {
        let mut animation = target(MediaKind::Animation);
        animation.copy_name = None;
        let remote = MediaFacts {
            file: MediaFileView::Remote,
            gif_saved: Some(false),
            ..local()
        };
        assert_eq!(
            media_actions(&animation, &remote),
            vec![
                MediaAction::OpenGif,
                MediaAction::SaveGif,
                MediaAction::SaveAs
            ]
        );
        let saved = MediaFacts {
            gif_saved: Some(true),
            ..local()
        };
        assert_eq!(
            media_actions(&animation, &saved),
            vec![MediaAction::ShowInFolder, MediaAction::SaveAs]
        );
    }

    #[test]
    fn sticker_offers_its_set_and_favorites_before_the_file_actions() {
        let mut sticker = target(MediaKind::Sticker);
        sticker.set_id = 77;
        sticker.copy_name = None;
        let facts = MediaFacts {
            set_installed: false,
            favorite: Some(false),
            ..local()
        };
        assert_eq!(
            media_actions(&sticker, &facts),
            vec![
                MediaAction::ViewStickerSet { installed: false },
                MediaAction::ToggleFavorite { remove: false },
                MediaAction::ShowInFolder,
                MediaAction::SaveAs
            ]
        );
        let installed = MediaFacts {
            set_installed: true,
            favorite: Some(true),
            ..local()
        };
        let labels: Vec<_> = media_actions(&sticker, &installed)
            .into_iter()
            .map(|a| a.label(false))
            .collect();
        assert_eq!(
            labels,
            [
                "View Sticker Set",
                "Remove from Favorites",
                "Show in Folder",
                "Save As…"
            ]
        );
        // A sticker without a set offers neither.
        sticker.set_id = 0;
        assert!(
            !media_actions(&sticker, &facts)
                .iter()
                .any(|a| matches!(a, MediaAction::ViewStickerSet { .. }))
        );
    }

    #[test]
    fn songs_save_to_a_destination_instead_of_save_as() {
        let mut song = target(MediaKind::Audio);
        song.duration = 200;
        song.copy_name = Some("Artist - Song".into());
        assert_eq!(
            media_actions(&song, &local()),
            vec![
                MediaAction::ShowInFolder,
                MediaAction::SaveTo,
                MediaAction::CopyFilename
            ]
        );
    }

    #[test]
    fn a_saved_song_in_saved_messages_only_offers_save_as() {
        let mut song = target(MediaKind::Audio);
        song.duration = 200;
        let in_saved = MediaFacts {
            in_saved_messages: true,
            in_profile: Some(true),
            ..local()
        };
        assert_eq!(
            media_actions(&song, &in_saved),
            vec![
                MediaAction::ShowInFolder,
                MediaAction::SaveAs,
                MediaAction::CopyFilename
            ]
        );
        // In the profile but elsewhere, or in Saved Messages but not in the
        // profile (or not known yet), the song still has destinations.
        for facts in [
            MediaFacts {
                in_profile: Some(true),
                ..local()
            },
            MediaFacts {
                in_saved_messages: true,
                in_profile: Some(false),
                ..local()
            },
            MediaFacts {
                in_saved_messages: true,
                ..local()
            },
        ] {
            assert!(media_actions(&song, &facts).contains(&MediaAction::SaveTo));
        }
    }

    #[test]
    fn short_songs_and_voice_notes_offer_a_notification_tone() {
        let limits = ToneLimits::default();
        let mut voice = target(MediaKind::Voice);
        voice.duration = 4;
        assert!(tone_offered(&voice, 20_000, 3, limits));
        // Too long, too big, or no room left in the saved list.
        voice.duration = 6;
        assert!(!tone_offered(&voice, 20_000, 3, limits));
        voice.duration = 4;
        assert!(!tone_offered(&voice, 200_000, 3, limits));
        assert!(!tone_offered(&voice, 20_000, 100, limits));
        // Videos and documents never qualify.
        for kind in [MediaKind::Video, MediaKind::Document, MediaKind::VideoNote] {
            assert!(!tone_offered(&target(kind), 100, 0, limits));
        }
    }

    #[test]
    fn notification_tone_sits_between_show_in_folder_and_save() {
        let mut voice = target(MediaKind::Voice);
        voice.copy_name = None;
        let facts = MediaFacts {
            tone_ok: true,
            ..local()
        };
        assert_eq!(
            media_actions(&voice, &facts),
            vec![
                MediaAction::ShowInFolder,
                MediaAction::SaveForNotifications,
                MediaAction::SaveAs
            ]
        );
        // A protected chat offers neither the tone nor Save As.
        let protected = MediaFacts {
            can_save: false,
            ..facts
        };
        assert_eq!(
            media_actions(&voice, &protected),
            vec![MediaAction::ShowInFolder]
        );
    }

    #[test]
    fn finder_wording_on_macos() {
        assert_eq!(MediaAction::ShowInFolder.label(true), "Show in Finder");
        assert_eq!(MediaAction::ShowInFolder.label(false), "Show in Folder");
    }

    #[test]
    fn text_has_no_media_target() {
        assert!(media_target(&MessageContent::ScreenshotTaken).is_none());
    }

    #[test]
    fn song_names() {
        assert_eq!(song_name("A", "B", "f.mp3"), "A - B");
        assert_eq!(song_name("", "B", "f.mp3"), "B");
        assert_eq!(song_name("A", "", "f.mp3"), "A");
        assert_eq!(song_name("", "", "f.mp3"), "f.mp3");
    }

    #[test]
    fn audience_labels_follow_telegram_desktop() {
        assert_eq!(
            seen_label(seen_kind(&MessageContent::ScreenshotTaken), 3),
            "3 Seen"
        );
        assert_eq!(
            seen_label(crate::message_menu::SeenKind::Seen, 0),
            "Nobody Viewed"
        );
        assert_eq!(
            seen_label(crate::message_menu::SeenKind::Listened, 2),
            "2 Listened"
        );
        assert_eq!(
            seen_label(crate::message_menu::SeenKind::Watched, 0),
            "Nobody Listened"
        );
        assert_eq!(reacted_label(0), "Nobody Reacted");
        assert_eq!(reacted_label(4), "4 Reacted");
    }

    #[test]
    fn dates_say_today_yesterday_or_the_day() {
        let now = civil_at(NOW, 0);
        let today = civil_at(NOW - 3600, 0);
        let yesterday = civil_at(NOW - 86_400, 0);
        let older = civil_at(NOW - 5 * 86_400, 0);
        assert_eq!(read_date_label(&today, &now), "today at 20:42");
        assert_eq!(read_date_label(&yesterday, &now), "yesterday at 21:42");
        assert_eq!(read_date_label(&older, &now), "Sep 23 at 21:42");
        assert_eq!(sent_label(&today, &now), "Sent today at 20:42");
        assert_eq!(sent_label(&yesterday, &now), "Sent yesterday at 21:42");
        assert_eq!(sent_label(&older, &now), "Sent September 23 at 21:42");
    }

    #[test]
    fn read_status_covers_every_privacy_state() {
        let now = civil_at(NOW, 0);
        assert_eq!(
            read_status_label(MessageReadDate::Unread, &now),
            "Not seen yet"
        );
        assert_eq!(
            read_status_label(MessageReadDate::UserPrivacyRestricted, &now),
            "Seen time hidden"
        );
        assert_eq!(
            read_status_label(MessageReadDate::MyPrivacyRestricted, &now),
            "Seen time hidden"
        );
        assert_eq!(
            read_status_label(MessageReadDate::TooOld, &now),
            "Seen a long time ago"
        );
    }

    #[test]
    fn save_names_prefer_the_files_own_name() {
        let mut t = target(MediaKind::Document);
        assert_eq!(
            crate::message_menu::suggested_save_name(&t, "/cache/x1.bin"),
            "name.bin"
        );
        t.file_name.clear();
        t.copy_name = Some("Artist - Song".into());
        assert_eq!(
            crate::message_menu::suggested_save_name(&t, "/cache/x1.mp3"),
            "Artist - Song.mp3"
        );
        t.copy_name = None;
        assert_eq!(
            crate::message_menu::suggested_save_name(&t, "/cache/photo_7.jpg"),
            "/cache/photo_7.jpg".to_string()
        );
    }

    #[test]
    fn edited_row_is_the_bare_read_date() {
        let now = civil_at(NOW, 0);
        let earlier = civil_at(NOW - 600, 0);
        assert_eq!(
            crate::message_menu::edited_label(&earlier, &now),
            "today at 21:32"
        );
        let last_year = civil_at(NOW - 400 * 86_400, 0);
        assert_eq!(
            crate::message_menu::edited_label(&last_year, &now),
            "24.08.25 at 21:42"
        );
    }

    #[test]
    fn the_clock_follows_the_pinned_style() {
        let now = civil_at(NOW, 0);
        let earlier = civil_at(NOW - 600, 0);
        let _twelve = crate::clock_style::ClockStyle::Hour12.pin();
        assert_eq!(
            crate::message_menu::edited_label(&earlier, &now),
            "today at 9:32 PM"
        );
    }

    #[test]
    fn fact_check_wording_follows_the_existing_note() {
        assert_eq!(fact_check_label(false), "Add Fact Check");
        assert_eq!(fact_check_label(true), "Edit Fact Check");
    }

    #[test]
    fn timecodes_read_like_a_player() {
        assert_eq!(timecode_text(0.0), "0:00");
        assert_eq!(timecode_text(7.9), "0:07");
        assert_eq!(timecode_text(723.0), "12:03");
        assert_eq!(timecode_text(3723.0), "1:02:03");
        assert_eq!(timecode_text(-4.0), "0:00");
    }

    #[test]
    fn timecode_row_is_for_a_playing_voice_note_you_can_reply_to() {
        use crate::telegram::envelope::VoiceNoteContent;
        let voice = MessageContent::VoiceNote(VoiceNoteContent {
            duration: 20,
            waveform: Vec::new(),
            mime_type: String::new(),
            caption: String::new(),
            caption_entities: Vec::new(),
            is_listened: false,
            file_id: crate::ids::FileId(3),
            transcription: None,
        });
        assert!(timecode_offered(&voice, true, true));
        assert!(!timecode_offered(&voice, false, true));
        assert!(!timecode_offered(&voice, true, false));
        assert!(!timecode_offered(
            &MessageContent::ScreenshotTaken,
            true,
            true
        ));
    }

    #[test]
    fn timecode_insertion_pads_with_spaces() {
        assert_eq!(timecode_insertion("", "0:07"), "0:07 ");
        assert_eq!(timecode_insertion("see ", "0:07"), "0:07 ");
        assert_eq!(timecode_insertion("see", "0:07"), " 0:07 ");
    }

    #[test]
    fn private_links_warn_that_only_members_can_open_them() {
        assert_eq!(link_copied_note(true), "Link copied to clipboard.");
        assert_eq!(
            link_copied_note(false),
            "This link will only work for members of this chat."
        );
    }

    #[test]
    fn link_wording() {
        assert_eq!(copy_link_label(true), "Copy Post Link");
        assert_eq!(copy_link_label(false), "Copy Message Link");
    }

    #[test]
    fn noforwards_line_names_the_chat() {
        use crate::message_menu::noforwards_text;
        assert_eq!(
            noforwards_text(true, false, false, false, None),
            "Copying and forwarding is not allowed in this channel."
        );
        assert_eq!(
            noforwards_text(false, true, false, false, None),
            "Copying and forwarding is not allowed in this group."
        );
        assert_eq!(
            noforwards_text(false, false, true, false, Some("Bot")),
            "Copying and forwarding is not allowed from this bot."
        );
        assert_eq!(
            noforwards_text(false, false, false, true, Some("Mom")),
            "You disabled copying and forwarding in this chat."
        );
        assert_eq!(
            noforwards_text(false, false, false, false, Some("Mom")),
            "Mom disabled copying and forwarding in this chat."
        );
        assert_eq!(
            noforwards_text(false, false, false, false, None),
            "Copying and forwarding is not allowed in this chat."
        );
    }
}
