//! Phase 9.3: story posting composer — pure state, no GPUI.
//!
//! The composer takes a photo or video from the native file dialog or a
//! drop, a caption, and a 4-way privacy selector. The actual
//! TDLib shapes live in `telegram::requests` (`postStory`,
//! `canPostStory`) and `telegram::envelope` (`canPostStoryResult*`);
//! this module holds the composer-side state the UI overlay renders:
//! privacy selection, the selected-users set, the eligibility
//! gate (`canPostStory` is sent before every post), and — Phase 9.4 —
//! expiry selection, the post-to-chat-page / protect-content toggles,
//! and story areas (link + suggested-reaction types only).
//!
//! Scope: photo/video, Everyone / Contacts / Close friends /
//! Selected users, caption with entities (via `formatted_caption`),
//! expiry, post-to-chat-page, protect-content, link + reaction areas,
//! honest pending / succeeded / failed states. Out: location / venue /
//! message / weather / gift areas, editing, posting as a channel.
#![deny(clippy::indexing_slicing)]

use crate::lang::{keys, tr};
use serde_json::{Value, json};

/// Media kinds the composer accepts, detected from the path extension.
/// `Unknown` means the Post button stays disabled — the user must point
/// at a real photo/video file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoryMediaKind {
    Photo,
    Video,
    #[default]
    Unknown,
}

impl StoryMediaKind {
    /// Classify a file path by extension (case-insensitive).
    pub fn detect(path: &str) -> Self {
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "jpg" | "jpeg" | "png" | "webp" | "heic" | "bmp" => StoryMediaKind::Photo,
            // Telegram stories treat GIFs as animation videos.
            "gif" | "mp4" | "mov" | "mkv" | "webm" | "3gp" | "avi" => StoryMediaKind::Video,
            _ => StoryMediaKind::Unknown,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            StoryMediaKind::Photo => tr(keys::IN_DLG_PHOTO),
            StoryMediaKind::Video => tr(keys::IN_DLG_VIDEO),
            StoryMediaKind::Unknown => tr(keys::Q_MEDIA_STORY_MEDIA_UNKNOWN),
        }
    }
}

/// The four story privacy levels (TDLib 1.8.67, `schema/td_api.tl:8928`
/// – `td_api.tl:8937`). `except_user_ids` is unused this slice — no
/// exclusion UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoryPrivacy {
    #[default]
    Everyone,
    Contacts,
    CloseFriends,
    SelectedUsers,
}

impl StoryPrivacy {
    pub const ALL: [StoryPrivacy; 4] = [
        StoryPrivacy::Everyone,
        StoryPrivacy::Contacts,
        StoryPrivacy::CloseFriends,
        StoryPrivacy::SelectedUsers,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            StoryPrivacy::Everyone => tr(keys::Q_MEDIA_STORY_PRIVACY_EVERYONE),
            StoryPrivacy::Contacts => tr(keys::Q_MEDIA_STORY_PRIVACY_CONTACTS),
            StoryPrivacy::CloseFriends => tr(keys::Q_MEDIA_STORY_PRIVACY_CLOSE_FRIENDS),
            StoryPrivacy::SelectedUsers => tr(keys::Q_MEDIA_STORY_PRIVACY_SELECTED),
        }
    }

    /// `StoryPrivacySettings` JSON for `postStory` (schema 1.8.67
    /// `td_api.tl:8928` – `td_api.tl:8937`). `user_ids` only applies to
    /// `SelectedUsers`.
    pub fn settings_json(&self, user_ids: &[i64]) -> Value {
        match self {
            StoryPrivacy::Everyone => json!({
                "@type": "storyPrivacySettingsEveryone",
                "except_user_ids": []
            }),
            StoryPrivacy::Contacts => json!({
                "@type": "storyPrivacySettingsContacts",
                "except_user_ids": []
            }),
            StoryPrivacy::CloseFriends => json!({
                "@type": "storyPrivacySettingsCloseFriends"
            }),
            StoryPrivacy::SelectedUsers => json!({
                "@type": "storyPrivacySettingsSelectedUsers",
                "user_ids": user_ids
            }),
        }
    }

    /// Phase 9.5: parse a posted story's `privacy_settings` back into the
    /// composer enum (schema 1.8.67, `td_api.tl:8928` – `td_api.tl:8937`)
    /// so the privacy editor can prefill the current level.
    /// `except_user_ids` has no UI surface — dropped, like in 9.3.
    /// Returns the level plus the `SelectedUsers` user ids (empty
    /// otherwise).
    pub fn from_settings_json(value: &Value) -> Option<(StoryPrivacy, Vec<i64>)> {
        let user_ids = value
            .get("user_ids")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        match value.get("@type").and_then(Value::as_str) {
            Some("storyPrivacySettingsEveryone") => Some((StoryPrivacy::Everyone, Vec::new())),
            Some("storyPrivacySettingsContacts") => Some((StoryPrivacy::Contacts, Vec::new())),
            Some("storyPrivacySettingsCloseFriends") => {
                Some((StoryPrivacy::CloseFriends, Vec::new()))
            }
            Some("storyPrivacySettingsSelectedUsers") => {
                Some((StoryPrivacy::SelectedUsers, user_ids))
            }
            _ => None,
        }
    }
}

/// Phase 9.4: story expiry — the only `active_period` values TDLib
/// 1.8.67 accepts (schema `td_api.tl:13715`, parameter comment: "must be
/// one of 6 * 3600, 12 * 3600, 86400, or 2 * 86400 for Telegram Premium
/// users, and 86400 otherwise"). The 6h / 12h / 48h options need
/// Premium; the server rejects them honestly for non-Premium accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StoryExpiry {
    SixHours,
    TwelveHours,
    #[default]
    Day,
    TwoDays,
}

impl StoryExpiry {
    pub const ALL: [StoryExpiry; 4] = [
        StoryExpiry::SixHours,
        StoryExpiry::TwelveHours,
        StoryExpiry::Day,
        StoryExpiry::TwoDays,
    ];

    pub fn seconds(&self) -> i32 {
        match self {
            StoryExpiry::SixHours => 21600,
            StoryExpiry::TwelveHours => 43200,
            StoryExpiry::Day => 86400,
            StoryExpiry::TwoDays => 172800,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            StoryExpiry::SixHours => "6 hours (Premium)",
            StoryExpiry::TwelveHours => "12 hours (Premium)",
            StoryExpiry::Day => "24 hours",
            StoryExpiry::TwoDays => "48 hours (Premium)",
        }
    }
}

/// `areaPosition` (schema 1.8.69, `td_api.tl:1184`) — percentages
/// of the story media. The composer has no media canvas yet, so areas
/// get these fixed sensible placements.
// ponytail: drag placement once a media canvas exists.
fn area_position(x: f64, y: f64, w: f64, h: f64, corner_radius: f64) -> Value {
    json!({
        "@type": "areaPosition",
        "x_percentage": x,
        "y_percentage": y,
        "width_percentage": w,
        "height_percentage": h,
        "rotation_angle": 0.0,
        "corner_radius_percentage": corner_radius
    })
}

/// The photo or video picked for the story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryMedia {
    /// UTF-8 so it can ride in `inputFileLocal`.
    pub path: String,
    pub kind: StoryMediaKind,
    /// `inputStoryAreas` placed on this media in the story editor; `None`
    /// for a file picked straight into the composer, whose areas come
    /// from the link and reaction inputs.
    pub areas: Option<Value>,
}

/// What the composer waits on after Post or Save. Each stage names the
/// request it sent and leaves with the answer to that request only (the
/// UI tick, `ui/story_composer_stage.rs`), so another composer's or
/// another call's answer never moves it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ComposerStage {
    /// The composer is not on screen; it holds nothing else.
    #[default]
    Closed,
    /// Nothing sent: the Post button is live.
    Editing,
    /// `canPostStory` for `target` is out; its answer posts or says why not.
    Checking {
        request: crate::ids::RequestId,
        target: crate::ids::ChatId,
    },
    /// The eligibility check passed and the music is being mixed into
    /// the story's media for `target` (ffmpeg, off the UI thread); the
    /// mixed files post. Closing the composer drops the work.
    Mixing {
        target: crate::ids::ChatId,
        _job: crate::task_hold::TaskHold,
    },
    /// `editStory` is out; leaves with its answer.
    Saving { request: crate::ids::RequestId },
    /// Nothing is out and the last press (or a pick) failed or was refused:
    /// the composer shows the line and Post is live. Cleared on the next
    /// edit.
    Failed(String),
}

impl ComposerStage {
    /// A press of Post or Save is still being answered, or has been.
    pub fn busy(&self) -> bool {
        !matches!(self, Self::Closed | Self::Editing | Self::Failed(_))
    }

    /// A request of this press is out and only its answer can report it:
    /// the composer stays open until then.
    pub fn in_flight(&self) -> bool {
        matches!(self, Self::Checking { .. } | Self::Saving { .. })
    }
}

/// A story of a poster chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoryRef {
    pub poster: crate::ids::ChatId,
    pub story_id: i32,
}

/// What the composer is for. Edit and repost are exclusive; each carries
/// the story it works on, and the modes that post carry the chat they post
/// as, so an edit can never hold a "post as" chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerMode {
    /// A new story. `post_as` is the channel or supergroup it goes to
    /// (`getChatsToPostStories`, `td_api.tl:13698`); `None` = the current
    /// user's own stories. Privacy is server-ignored for channel/supergroup
    /// posts, so the UI hides the selector when this is `Some`.
    New { post_as: Option<crate::ids::ChatId> },
    /// Phase 9.5: the source story, sent as `postStory.from_story_full_id`
    /// (`td_api.tl:13715`).
    Repost {
        source: StoryRef,
        post_as: Option<crate::ids::ChatId>,
    },
    /// Phase 9.5: the posted story being edited (`editStory`,
    /// `td_api.tl:13732`). The media path is optional (empty = keep
    /// current content); caption + areas are prefilled from the story.
    Edit { story: StoryRef },
}

impl Default for ComposerMode {
    fn default() -> Self {
        Self::New { post_as: None }
    }
}

/// Composer state. Pure (no GPUI); the UI layer owns the text inputs (caption,
/// link, reaction emoji) and passes what they hold when it posts.
/// [`ComposerStage::Closed`] is the closed composer: `close` resets
/// everything else with it.
#[derive(Debug, Clone, Default)]
pub struct StoryComposer {
    /// Which opening of the composer this is (0 while closed): an answer
    /// that was asked by an earlier composer (the file dialog) finds a
    /// different id and is dropped.
    pub id: u64,
    /// Picked with the native file dialog or dropped on the composer. In
    /// edit mode `None` keeps the story's current media.
    pub media: Option<StoryMedia>,
    pub privacy: StoryPrivacy,
    pub selected_user_ids: Vec<i64>,
    /// Phase 9.4: expiry selection, post-to-chat-page and protect-content.
    pub expiry: StoryExpiry,
    pub post_to_chat_page: bool,
    pub protect_content: bool,
    /// Where the composer is: closed, or where the Post / Save press
    /// stands (`ComposerStage`).
    pub stage: ComposerStage,
    /// What the composer posts: a new story, a repost or an edit.
    pub mode: ComposerMode,
    /// Music for a new story (`postStory.music`), mixed into its sound.
    pub music: crate::story_music::StoryMusicSlot,
}

/// The next opening's id: never 0, never repeated.
fn next_composer_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl StoryComposer {
    pub fn open() -> Self {
        Self {
            id: next_composer_id(),
            stage: ComposerStage::Editing,
            ..Default::default()
        }
    }

    /// Phase 9.5: open the composer in edit mode for a posted story.
    pub fn open_edit(poster_chat_id: i64, story_id: i32) -> Self {
        Self {
            id: next_composer_id(),
            stage: ComposerStage::Editing,
            mode: ComposerMode::Edit {
                story: StoryRef {
                    poster: crate::ids::ChatId(poster_chat_id),
                    story_id,
                },
            },
            ..Default::default()
        }
    }

    /// Phase 9.5: open the composer in repost mode for a source story.
    pub fn open_repost(poster_chat_id: i64, story_id: i32) -> Self {
        Self {
            id: next_composer_id(),
            stage: ComposerStage::Editing,
            mode: ComposerMode::Repost {
                source: StoryRef {
                    poster: crate::ids::ChatId(poster_chat_id),
                    story_id,
                },
                post_as: None,
            },
            ..Default::default()
        }
    }

    /// The composer is on screen.
    pub fn is_open(&self) -> bool {
        self.stage != ComposerStage::Closed
    }

    /// Phase 9.5: true in edit mode — the media path may be empty (keep).
    pub fn is_edit(&self) -> bool {
        matches!(self.mode, ComposerMode::Edit { .. })
    }

    /// Edit mode: `(poster_chat_id, story_id)` of the posted story.
    pub fn edit_target(&self) -> Option<(i64, i32)> {
        match self.mode {
            ComposerMode::Edit { story } => Some((story.poster.0, story.story_id)),
            _ => None,
        }
    }

    /// Repost mode: `(poster_chat_id, story_id)` of the source story, sent
    /// as `postStory.from_story_full_id` (`td_api.tl:13715`).
    pub fn repost_source(&self) -> Option<(i64, i32)> {
        match self.mode {
            ComposerMode::Repost { source, .. } => Some((source.poster.0, source.story_id)),
            _ => None,
        }
    }

    /// The channel or supergroup the post goes to; `None` = the user's own
    /// stories (and always in edit mode).
    pub fn post_as(&self) -> Option<i64> {
        match self.mode {
            ComposerMode::New { post_as } | ComposerMode::Repost { post_as, .. } => {
                post_as.map(|chat| chat.0)
            }
            ComposerMode::Edit { .. } => None,
        }
    }

    /// Choose where the post goes (`None` = own stories). An edit has no
    /// such choice and ignores it.
    pub fn set_post_as(&mut self, chat_id: Option<i64>) {
        let chosen = chat_id.map(crate::ids::ChatId);
        match &mut self.mode {
            ComposerMode::New { post_as } | ComposerMode::Repost { post_as, .. } => {
                *post_as = chosen;
            }
            ComposerMode::Edit { .. } => {}
        }
    }

    /// UI-local validation / flow error (no valid media path yet, no users
    /// selected, demo mode, …).
    pub fn error(&self) -> Option<&str> {
        match &self.stage {
            ComposerStage::Failed(error) => Some(error),
            _ => None,
        }
    }

    /// Show `error`. A press still being answered keeps its stage.
    pub fn set_error(&mut self, error: impl Into<String>) {
        if self.is_open() && !self.stage.busy() {
            self.stage = ComposerStage::Failed(error.into());
        }
    }

    pub fn clear_error(&mut self) {
        if matches!(self.stage, ComposerStage::Failed(_)) {
            self.stage = ComposerStage::Editing;
        }
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Take a picked or dropped file. A file that is not a photo or video
    /// (or has a non-UTF-8 path) is refused and the earlier pick stays.
    pub fn pick_media(&mut self, path: &std::path::Path) -> bool {
        let Some(path) = path.to_str() else {
            return false;
        };
        let kind = StoryMediaKind::detect(path);
        if kind == StoryMediaKind::Unknown {
            return false;
        }
        self.media = Some(StoryMedia {
            path: path.to_string(),
            kind,
            areas: None,
        });
        self.clear_error();
        true
    }

    /// Take the story the editor drew, with the areas placed on it.
    pub fn pick_edited(&mut self, path: &std::path::Path, areas: Value) -> bool {
        if !self.pick_media(path) {
            return false;
        }
        if let Some(media) = self.media.as_mut() {
            media.areas = Some(areas);
        }
        true
    }

    /// The areas come from the editor's canvas, not the form inputs.
    pub fn areas_from_editor(&self) -> bool {
        self.media
            .as_ref()
            .is_some_and(|media| media.areas.is_some())
    }

    /// Music goes only with a new story of your own media (tdesktop adds
    /// it in the editor of a new story; edits and reposts keep theirs).
    pub fn takes_music(&self) -> bool {
        matches!(self.mode, ComposerMode::New { .. }) && self.media.is_some()
    }

    /// Music can be picked in the editor of a new story, before its media
    /// is drawn (a reposted post has none of its own).
    pub fn is_new_story(&self) -> bool {
        matches!(self.mode, ComposerMode::New { .. })
    }

    /// `true` when the privacy selector needs at least one picked user.
    pub fn needs_users(&self) -> bool {
        matches!(self.privacy, StoryPrivacy::SelectedUsers) && self.selected_user_ids.is_empty()
    }

    pub fn toggle_user(&mut self, user_id: i64) {
        if let Some(pos) = self.selected_user_ids.iter().position(|id| *id == user_id) {
            self.selected_user_ids.remove(pos);
        } else {
            self.selected_user_ids.push(user_id);
        }
    }

    /// `inputStoryAreas` JSON for `postStory` (schema 1.8.67,
    /// `td_api.tl:6619` / `td_api.tl:6610`). Built from what the link and
    /// reaction-emoji inputs hold now (`link_url`, `reaction_emojis`) — the
    /// only area types expressible
    /// with plain text inputs: a link area (`inputStoryAreaTypeLink`,
    /// `td_api.tl:6597`; HTTP or tg:// URL; schema limits: Premium-only,
    /// up to `story_link_area_count_max`), and one
    /// `inputStoryAreaTypeSuggestedReaction` (`td_api.tl:6588`) with
    /// `reactionTypeEmoji` (`td_api.tl:2915`) per emoji.
    /// Location / venue / message / weather / gift areas need pickers or
    /// live data that don't exist yet (DECISIONS.md Phase 9.4).
    /// The returned value is baked into the `postStory` request JSON, so
    /// the areas ride along with the post→answer correlation (temp
    /// story id → `updateStoryPostSucceeded`/`updateStoryPostFailed`).
    pub fn areas_json(link_url: &str, reaction_emojis: &str) -> Value {
        let mut areas = Vec::new();
        let url = link_url.trim();
        if !url.is_empty() {
            areas.push(json!({
                "@type": "inputStoryArea",
                "position": area_position(35.0, 80.0, 30.0, 9.0, 20.0),
                "type": { "@type": "inputStoryAreaTypeLink", "url": url }
            }));
        }
        // ponytail: UI-level cap of 5 emojis; server enforces the real
        // `story_suggested_reaction_area_count_max`. Raise the take() bound if
        // the server max is ever surfaced client-side.
        for (i, emoji) in reaction_emojis.split_whitespace().take(5).enumerate() {
            areas.push(json!({
                "@type": "inputStoryArea",
                "position": area_position(44.0, 24.0 + i as f64 * 13.0, 12.0, 12.0, 50.0),
                "type": {
                    "@type": "inputStoryAreaTypeSuggestedReaction",
                    "reaction_type": { "@type": "reactionTypeEmoji", "emoji": emoji },
                    "is_dark": false,
                    "is_flipped": false
                }
            }));
        }
        json!({ "@type": "inputStoryAreas", "areas": areas })
    }

    /// Light validation for the link area (schema 1.8.67 `td_api.tl:6597`:
    /// "An area pointing to a HTTP or tg:// link"). Empty = no link area.
    pub fn link_url_error(link_url: &str) -> Option<&'static str> {
        let url = link_url.trim();
        if url.is_empty() {
            return None;
        }
        if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("tg://") {
            None
        } else {
            Some("Link sticker URL must start with http://, https:// or tg://")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_kind_detection() {
        assert_eq!(StoryMediaKind::detect("/a/b.jpg"), StoryMediaKind::Photo);
        assert_eq!(StoryMediaKind::detect("clip.MP4"), StoryMediaKind::Video);
        // Telegram stories treat GIFs as animation videos.
        assert_eq!(StoryMediaKind::detect("anim.gif"), StoryMediaKind::Video);
        assert_eq!(StoryMediaKind::detect("noext"), StoryMediaKind::Unknown);
        assert_eq!(StoryMediaKind::detect("a.txt"), StoryMediaKind::Unknown);
    }

    #[test]
    fn privacy_settings_json_shapes() {
        let json = StoryPrivacy::Everyone.settings_json(&[]);
        assert_eq!(json["@type"], "storyPrivacySettingsEveryone");
        assert_eq!(json["except_user_ids"], json!([]));
        let json = StoryPrivacy::CloseFriends.settings_json(&[]);
        assert_eq!(json["@type"], "storyPrivacySettingsCloseFriends");
        let json = StoryPrivacy::SelectedUsers.settings_json(&[7, 9]);
        assert_eq!(json["@type"], "storyPrivacySettingsSelectedUsers");
        assert_eq!(json["user_ids"], json!([7, 9]));
    }

    #[test]
    fn only_photos_and_videos_are_picked() {
        let mut composer = StoryComposer::open();
        composer.set_error("pick one");
        assert!(composer.pick_media(std::path::Path::new("/a/b.JPG")));
        assert_eq!(
            composer.media.as_ref().map(|m| m.kind),
            Some(StoryMediaKind::Photo)
        );
        assert_eq!(composer.error(), None);
        assert!(!composer.pick_media(std::path::Path::new("/a/notes.txt")));
        assert_eq!(
            composer.media.as_ref().map(|m| m.path.as_str()),
            Some("/a/b.JPG")
        );
        composer.close();
        assert_eq!(composer.media, None);
    }

    #[test]
    fn composer_open_close_toggle_users() {
        let mut c = StoryComposer::open();
        assert!(c.is_open());
        assert!(!c.needs_users());
        c.privacy = StoryPrivacy::SelectedUsers;
        assert!(c.needs_users());
        c.toggle_user(7);
        assert!(!c.needs_users());
        c.toggle_user(7);
        assert!(c.needs_users());
        c.close();
        assert!(!c.is_open());
        assert_eq!(c.stage, ComposerStage::Closed);
        assert!(c.selected_user_ids.is_empty());
    }

    #[test]
    fn expiry_maps_to_schema_legal_values() {
        // td_api.tl:13715 comment: 6 * 3600, 12 * 3600, 86400, 2 * 86400.
        assert_eq!(StoryExpiry::SixHours.seconds(), 21600);
        assert_eq!(StoryExpiry::TwelveHours.seconds(), 43200);
        assert_eq!(StoryExpiry::Day.seconds(), 86400);
        assert_eq!(StoryExpiry::TwoDays.seconds(), 172800);
        // Default is the non-Premium legal value.
        assert_eq!(StoryComposer::default().expiry, StoryExpiry::Day);
    }

    #[test]
    fn areas_json_shapes_match_1_8_67() {
        // Empty inputs → empty areas.
        let v = StoryComposer::areas_json("", "");
        assert_eq!(v["@type"], "inputStoryAreas");
        assert_eq!(v["areas"], json!([]));

        let v = StoryComposer::areas_json(" https://t.me/quill ", "❤️ 🔥");
        let areas = v["areas"].as_array().unwrap();
        assert_eq!(areas.len(), 3);
        // Link area: td_api.tl:6610 (inputStoryArea) / td_api.tl:6597
        // (inputStoryAreaTypeLink); position td_api.tl:1184 (1.8.69).
        assert_eq!(areas[0]["@type"], "inputStoryArea");
        assert_eq!(areas[0]["position"]["@type"], "areaPosition");
        assert_eq!(areas[0]["type"]["@type"], "inputStoryAreaTypeLink");
        assert_eq!(areas[0]["type"]["url"], "https://t.me/quill");
        // Reaction areas: td_api.tl:6588 + td_api.tl:2915.
        assert_eq!(
            areas[1]["type"]["@type"],
            "inputStoryAreaTypeSuggestedReaction"
        );
        assert_eq!(
            areas[1]["type"]["reaction_type"]["@type"],
            "reactionTypeEmoji"
        );
        assert_eq!(areas[1]["type"]["reaction_type"]["emoji"], "❤️");
        assert_eq!(areas[1]["type"]["is_dark"], false);
        assert_eq!(areas[1]["type"]["is_flipped"], false);
        assert_eq!(areas[2]["type"]["reaction_type"]["emoji"], "🔥");
    }

    #[test]
    fn link_url_validation_accepts_schema_schemes() {
        assert!(StoryComposer::link_url_error("").is_none());
        for url in ["http://a.b", "https://t.me/quill", "tg://resolve"] {
            assert!(StoryComposer::link_url_error(url).is_none(), "{url}");
        }
        assert!(StoryComposer::link_url_error("t.me/quill").is_some());
    }

    #[test]
    fn privacy_from_settings_json_round_trips() {
        // Phase 9.5: posted-story `privacy_settings` (td_api.tl:8928-8937)
        // parse back into the composer enum for the privacy editor.
        for (json, expected) in [
            (
                json!({"@type": "storyPrivacySettingsEveryone", "except_user_ids": []}),
                StoryPrivacy::Everyone,
            ),
            (
                json!({"@type": "storyPrivacySettingsContacts", "except_user_ids": []}),
                StoryPrivacy::Contacts,
            ),
            (
                json!({"@type": "storyPrivacySettingsCloseFriends"}),
                StoryPrivacy::CloseFriends,
            ),
            (
                json!({"@type": "storyPrivacySettingsSelectedUsers", "user_ids": [7, 9]}),
                StoryPrivacy::SelectedUsers,
            ),
        ] {
            let (privacy, user_ids) = StoryPrivacy::from_settings_json(&json).expect("parsed");
            assert_eq!(privacy, expected);
            if expected == StoryPrivacy::SelectedUsers {
                assert_eq!(user_ids, vec![7, 9]);
            } else {
                assert!(user_ids.is_empty());
            }
        }
        assert!(
            StoryPrivacy::from_settings_json(&json!({"@type": "storyPrivacySettingsNope"}))
                .is_none()
        );
        assert!(StoryPrivacy::from_settings_json(&Value::Null).is_none());
    }

    #[test]
    fn edit_and_repost_modes() {
        let mut c = StoryComposer::open_edit(11, 5);
        assert!(c.is_open() && c.is_edit());
        assert_eq!(c.edit_target(), Some((11, 5)));
        assert_eq!(c.repost_source(), None);
        c.set_post_as(Some(9));
        assert_eq!(c.post_as(), None, "an edit has no post-as chat");
        let mut c = StoryComposer::open_repost(22, 3);
        assert!(c.is_open() && !c.is_edit());
        assert_eq!(c.repost_source(), Some((22, 3)));
        assert_eq!(c.post_as(), None);
        c.set_post_as(Some(9));
        assert_eq!(c.post_as(), Some(9));
        assert_eq!(c.repost_source(), Some((22, 3)), "the source stays");
    }

    #[test]
    fn a_closed_composer_takes_no_error_and_holds_nothing() {
        let mut c = StoryComposer::open_repost(22, 3);
        c.set_post_as(Some(9));
        c.close();
        c.set_error("late");
        assert_eq!(c.stage, ComposerStage::Closed, "no error reopens it");
        assert_eq!(c.error(), None);
        assert_eq!(c.mode, ComposerMode::default());
        assert!(!c.stage.busy());
    }
}
