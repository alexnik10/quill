#![deny(clippy::indexing_slicing)]

use crate::state::{RequestPurpose, Session};
use crate::telegram::envelope::StickersPayload;
use crate::telegram::envelope::{
    EnvelopePayload, MessageContent, ParsedFile, StickerItem, StickerSetInfo,
};
use crate::telegram::envelope_emoji::{EmojiCategory, EmojiStatusItem};
use crate::text::TextEntityKind;
use std::collections::{HashMap, HashSet};

pub mod custom_lookup;
pub use custom_lookup::CustomEmojiLookups;
mod custom_stickers;
pub use custom_stickers::CustomEmojiStickers;
pub mod keyword_lookup;
pub use keyword_lookup::KeywordLookups;
mod stages;
pub use stages::{AnimatedSuggestion, KeywordEmojis, TrendingPage, TrendingSets};

/// Most resolved custom emoji kept in `EmojiPanel::custom_emoji_stickers`.
pub const CUSTOM_EMOJI_CACHE_CAP: usize = 4000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EmojiSetTab {
    #[default]
    Installed,
    Trending,
    Search,
}

/// One fetch per tab of the Emoji Sets box.
#[derive(Debug, Clone, Default)]
pub struct EmojiLists {
    pub installed: crate::state::fetch::Fetch<Vec<StickerSetInfo>>,
    /// The Trending tab holds its list and its paging in the one value.
    pub trending: TrendingSets,
    pub search: crate::state::fetch::Fetch<Vec<StickerSetInfo>>,
    /// `getRecentEmojiStatuses` (the status picker's recent row): its
    /// answer lands only while this waits for it.
    pub recent_statuses: crate::state::fetch::Fetch<Vec<EmojiStatusItem>>,
    /// `getThemedEmojiStatuses`: the picker's "trending" statuses.
    pub themed_statuses: crate::state::fetch::Fetch<Vec<i64>>,
    /// `getDefaultEmojiStatuses`.
    pub default_statuses: crate::state::fetch::Fetch<Vec<i64>>,
    /// `getDefaultChatEmojiStatuses`: the statuses of channels and groups.
    pub chat_default_statuses: crate::state::fetch::Fetch<Vec<i64>>,
    /// `getUpgradedGiftEmojiStatuses`: the collectible statuses.
    pub upgraded_gift_statuses: crate::state::fetch::Fetch<Vec<EmojiStatusItem>>,
}

/// Run `$body` with `$list` bound to the list `$purpose` loads; `None` for
/// every other request.
macro_rules! on_list {
    ($lists:expr, $purpose:expr, |$list:ident| $body:expr) => {{
        use crate::state::RequestPurpose as P;
        let lists = $lists;
        match $purpose {
            P::GetInstalledEmojiSets => {
                let $list = &mut lists.installed;
                Some($body)
            }
            P::SearchEmojiSets => {
                let $list = &mut lists.search;
                Some($body)
            }
            P::GetRecentEmojiStatuses => {
                let $list = &mut lists.recent_statuses;
                Some($body)
            }
            P::GetThemedEmojiStatuses => {
                let $list = &mut lists.themed_statuses;
                Some($body)
            }
            P::GetDefaultEmojiStatuses => {
                let $list = &mut lists.default_statuses;
                Some($body)
            }
            P::GetDefaultChatEmojiStatuses => {
                let $list = &mut lists.chat_default_statuses;
                Some($body)
            }
            P::GetUpgradedGiftEmojiStatuses => {
                let $list = &mut lists.upgraded_gift_statuses;
                Some($body)
            }
            _ => None,
        }
    }};
}

impl EmojiLists {
    /// Whether the list `purpose` loads has its request out; `None` for a
    /// request that has no list.
    pub fn loading(&mut self, purpose: crate::state::RequestPurpose) -> Option<bool> {
        on_list!(self, purpose, |list| list.is_loading())
    }

    /// `purpose` went out as `request`: its list waits for that answer.
    pub fn sent(&mut self, purpose: crate::state::RequestPurpose, request: crate::ids::RequestId) {
        on_list!(self, purpose, |list| {
            list.begin_with(request);
        });
    }

    /// `purpose` could not be sent: its list says so (a list marked out of
    /// date keeps its mark through the later ask).
    pub fn send_failed(&mut self, purpose: crate::state::RequestPurpose, error: String) {
        on_list!(self, purpose, |list| list.fail(error));
    }

    /// The error answer of `request`: only the list that waits for it fails.
    pub fn request_failed(
        &mut self,
        purpose: crate::state::RequestPurpose,
        request: Option<crate::ids::RequestId>,
        error: String,
    ) {
        on_list!(self, purpose, |list| list.failed(request, error, false));
    }

    /// The request is dropped (the connection was lost): back to what the
    /// list held before it.
    pub fn cancel(&mut self, purpose: crate::state::RequestPurpose) {
        on_list!(self, purpose, |list| list.cancel());
    }

    /// The failure a tab shows.
    pub fn error_of(&self, tab: EmojiSetTab) -> Option<&str> {
        match tab {
            EmojiSetTab::Installed => self.installed.error(),
            EmojiSetTab::Trending => self.trending.error(),
            EmojiSetTab::Search => self.search.error(),
        }
    }
}

/// The install or removal of one emoji set (`changeStickerSet`): at most
/// one at a time. Only the answer of `Running`'s own request settles it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SetMutation {
    #[default]
    Idle,
    Running {
        request: crate::ids::RequestId,
        set_id: i64,
        installed: bool,
    },
    /// The change failed; the box says so until the next change, the next
    /// answer or the box opens again.
    Failed,
}

impl SetMutation {
    /// The set being changed and whether it is being installed.
    pub fn running(self) -> Option<(i64, bool)> {
        match self {
            Self::Running {
                set_id, installed, ..
            } => Some((set_id, installed)),
            _ => None,
        }
    }

    pub fn is_failed(self) -> bool {
        self == Self::Failed
    }

    pub fn is_running(self) -> bool {
        matches!(self, Self::Running { .. })
    }

    /// `request` is the change this stage waits for.
    pub fn waits_for(self, request: Option<crate::ids::RequestId>) -> bool {
        matches!(self, Self::Running { request: waiting, .. } if Some(waiting) == request)
    }

    /// A failure line from an earlier change goes; a change in flight
    /// stays.
    pub fn forget_failure(&mut self) {
        if self.is_failed() {
            *self = Self::Idle;
        }
    }
}

/// Which screen reads the emoji status choices, so their custom emoji are
/// looked up. One at a time: a status picker and the chat appearance box
/// are not open together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatusPicker {
    #[default]
    Closed,
    /// The profile's status selector.
    Profile,
    /// The Appearance box of a chat (its status choices).
    ChatAppearance,
}

/// The emoji-status call in flight (one at a time), and the emoji a success
/// adds to the recents. The answer or the refusal of that request ends it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatusChange {
    #[default]
    Idle,
    /// `setEmojiStatus` is out.
    Setting {
        request: crate::ids::RequestId,
        /// `None` removes the status, or sets a gift's.
        emoji: Option<i64>,
    },
    /// `clearRecentEmojiStatuses` is out.
    Clearing { request: crate::ids::RequestId },
}

impl StatusChange {
    pub fn is_busy(self) -> bool {
        self != Self::Idle
    }

    /// `request` answered: the change it was ends, and the emoji it set
    /// (`Some(None)`: nothing to remember) comes back. `None`: it was not
    /// the change in flight.
    pub fn answered(&mut self, request: Option<crate::ids::RequestId>) -> Option<Option<i64>> {
        let emoji = match *self {
            Self::Setting {
                request: waiting,
                emoji,
            } if Some(waiting) == request => emoji,
            Self::Clearing { request: waiting } if Some(waiting) == request => None,
            _ => return None,
        };
        *self = Self::Idle;
        Some(emoji)
    }

    /// `request` was refused or lost: the change it was ends.
    pub fn failed(&mut self, request: Option<crate::ids::RequestId>) {
        let _ = self.answered(request);
    }
}

/// Slice S10: custom-emoji backend (packs + statuses + picker search).
/// Mirrors `StickerPanel`'s shape but stays separate — emoji sets, statuses
/// and picker answers are a different domain from regular stickers, and the
/// two panels must never share a slot.
#[derive(Debug, Clone, Default)]
pub struct EmojiPanel {
    pub mutation: SetMutation,
    /// Sets whose cover previews were asked for, so a repaint never asks twice.
    pub covers_requested: HashSet<i64>,
    pub status_change: StatusChange,
    pub status_picker: StatusPicker,
    /// Where each custom emoji id's `getCustomEmojiStickers` stands: asked,
    /// answered, failed or given up ([`custom_lookup`]).
    pub custom_lookups: CustomEmojiLookups,
    pub open: bool,
    /// Each set list's own fetch: a failure shows on its tab only, and no
    /// other request clears it.
    pub lists: EmojiLists,
    pub tab: EmojiSetTab,
    pub search_query: String,
    /// `getAnimatedEmoji` for the composer's "suggest animated emoji": the
    /// emoji asked (it dedupes requests across keystrokes) and its answer.
    pub animated: AnimatedSuggestion,
    /// Slice S10: last `getCustomEmojiStickers` answer.
    pub custom_emoji_stickers: CustomEmojiStickers,
    /// `searchEmojis` answers for the composer's emoji suggestions.
    pub keyword_lookups: KeywordLookups,
    /// B11: `getKeywordEmojis` answer for the panel's emoji search, with
    /// the query it is for.
    pub keyword_emojis: KeywordEmojis,
    /// `getEmojiCategories` for the sticker panel (`GetStickerCategories`).
    /// One value: not asked, in flight, answered, or failed (the strip
    /// stays hidden and the next panel open asks again).
    pub sticker_categories: crate::state::fetch::Fetch<Vec<EmojiCategory>>,
}

impl EmojiPanel {
    /// The recent statuses held (the picker's recent row).
    pub fn recent_statuses(&self) -> &[EmojiStatusItem] {
        self.lists.recent_statuses.items()
    }

    /// The picker's "trending" statuses held.
    pub fn themed_status_ids(&self) -> &[i64] {
        self.lists.themed_statuses.items()
    }

    /// The default statuses held.
    pub fn default_status_ids(&self) -> &[i64] {
        self.lists.default_statuses.items()
    }

    /// The statuses a channel or group may wear, as held.
    pub fn chat_default_status_ids(&self) -> &[i64] {
        self.lists.chat_default_statuses.items()
    }

    /// The upgraded-gift statuses held.
    pub fn upgraded_gift_statuses(&self) -> &[EmojiStatusItem] {
        self.lists.upgraded_gift_statuses.items()
    }
}

/// B11: input-language codes for `getKeywordEmojis`: the script of what
/// was typed (tdesktop searches the keyword packs of every keyboard
/// language in use), then the system language, then English.
pub fn keyword_language_codes(query: &str, locale: Option<&str>) -> Vec<String> {
    fn push(out: &mut Vec<String>, code: &str) {
        if !code.is_empty() && !out.iter().any(|c| c == code) {
            out.push(code.to_string());
        }
    }
    let mut out = Vec::new();
    for c in query.chars() {
        let codes: &[&str] = match c as u32 {
            0x0400..=0x052F => &["ru", "uk"],
            0x0590..=0x05FF => &["he"],
            0x0600..=0x06FF | 0x0750..=0x077F => &["ar", "fa"],
            0x0370..=0x03FF => &["el"],
            0x0E00..=0x0E7F => &["th"],
            0x0900..=0x097F => &["hi"],
            0x3040..=0x30FF => &["ja"],
            0xAC00..=0xD7AF | 0x1100..=0x11FF => &["ko"],
            0x4E00..=0x9FFF => &["zh", "ja"],
            _ => &[],
        };
        for code in codes {
            push(&mut out, code);
        }
    }
    if let Some(locale) = locale {
        let lang = locale
            .split(['_', '-', '.', '@'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if lang.len() == 2 || lang.len() == 3 {
            push(&mut out, &lang);
        }
    }
    push(&mut out, "en");
    out
}

/// The system language for [`keyword_language_codes`] (`LC_ALL`,
/// `LC_MESSAGES`, `LANG`; unset on Windows, where English is the fallback).
pub fn system_locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty() && value != "C" && value != "POSIX")
}

/// Custom emoji ids in the caption of a photo, video or animation: the
/// media viewer renders captions with them.
fn viewer_caption_custom_emoji(content: &MessageContent) -> Vec<i64> {
    let entities = match content {
        MessageContent::Photo(photo) => &photo.caption_entities,
        MessageContent::Video(video) => &video.caption_entities,
        MessageContent::Animation(animation) => &animation.caption_entities,
        _ => return Vec::new(),
    };
    entities
        .iter()
        .filter_map(|entity| match entity.kind {
            TextEntityKind::CustomEmoji { custom_emoji_id } => Some(custom_emoji_id),
            _ => None,
        })
        .collect()
}

impl Session {
    pub fn remember_emoji_pack_usage(&mut self, custom_emoji_ids: &[i64]) -> bool {
        for id in custom_emoji_ids.iter().filter(|id| **id > 0) {
            self.settings
                .media_prefs
                .recent_custom_emoji_ids
                .retain(|old| old != id);
            self.settings
                .media_prefs
                .recent_custom_emoji_ids
                .insert(0, *id);
            self.settings
                .media_prefs
                .recent_custom_emoji_ids
                .truncate(128);
        }
        let mut packs = Vec::new();
        // ponytail: 128 recents; stable vector scans, index the cache if this limit grows.
        for id in &self.settings.media_prefs.recent_custom_emoji_ids {
            if let Some(set_id) = self
                .stickers
                .emoji
                .custom_emoji_stickers
                .iter()
                .find(|item| item.custom_emoji_id == Some(*id))
                .map(|item| item.set_id)
                .filter(|id| *id > 0)
                && !packs.contains(&set_id)
            {
                packs.push(set_id);
            }
        }
        for id in &self.settings.media_prefs.recent_emoji_packs {
            if !packs.contains(id) {
                packs.push(*id);
            }
        }
        packs.truncate(128);
        let changed = packs != self.settings.media_prefs.recent_emoji_packs;
        self.settings.media_prefs.recent_emoji_packs = packs;
        changed
    }

    pub fn ordered_emoji_packs(&self) -> Vec<&StickerSetInfo> {
        let mut sets: Vec<_> = self.stickers.emoji.lists.installed.items().iter().collect();
        if self.settings.media_prefs.dynamic_emoji_pack_order {
            sets.sort_by_key(|set| {
                self.settings
                    .media_prefs
                    .recent_emoji_packs
                    .iter()
                    .position(|id| *id == set.id)
                    .unwrap_or(usize::MAX)
            });
        }
        sets
    }

    fn remember_cover_files(&mut self, sets: &[StickerSetInfo]) {
        for set in sets {
            self.remember_files(&set.cover_files);
        }
    }

    /// Slice S10: store the installed emoji sets.
    pub fn accept_installed_emoji_sets(
        &mut self,
        request: Option<crate::ids::RequestId>,
        sets: Vec<StickerSetInfo>,
    ) {
        let installed: std::collections::HashSet<_> = sets.iter().map(|set| set.id).collect();
        let covers = sets.clone();
        if !self.stickers.emoji.lists.installed.answered(request, sets) {
            return;
        }
        self.remember_cover_files(&covers);
        let emoji = &mut self.stickers.emoji;
        for set in emoji
            .lists
            .search
            .data_mut()
            .into_iter()
            .flatten()
            .chain(emoji.lists.trending.sets_mut().iter_mut())
        {
            set.is_installed = installed.contains(&set.id);
        }
    }

    /// Slice S10: store a trending emoji sets page: the first replaces
    /// the list, a later one joins it. Only the ask the list waits for
    /// lands.
    pub fn accept_trending_emoji_sets(
        &mut self,
        request: Option<crate::ids::RequestId>,
        sets: Vec<StickerSetInfo>,
        total: i32,
        is_premium: bool,
    ) {
        self.remember_cover_files(&sets);
        self.stickers
            .emoji
            .lists
            .trending
            .answered(request, sets, total, is_premium);
    }

    /// Slice S10: store a `searchStickerSets` answer (emoji type).
    pub fn accept_found_emoji_sets(
        &mut self,
        request: Option<crate::ids::RequestId>,
        sets: Vec<StickerSetInfo>,
    ) {
        let covers = sets.clone();
        if !self.stickers.emoji.lists.search.answered(request, sets) {
            return;
        }
        self.remember_cover_files(&covers);
    }

    /// Slice S10: an emoji-set mutation (`changeStickerSet` /
    /// `reorderInstalledStickerSets` with `stickerTypeCustomEmoji`) succeeded —
    /// drop the installed-emoji-sets cache so the settings screen
    /// refetches the authoritative list.
    pub fn invalidate_installed_emoji_sets(&mut self) {
        self.stickers.emoji.lists.installed = Default::default();
    }

    /// Slice S10: purpose-gated dispatch for the emoji payloads. Stray
    /// answers (no matching purpose) are ignored, like the original arms.
    pub fn dispatch_emoji_payload(
        &mut self,
        purpose: Option<RequestPurpose>,
        request: Option<crate::ids::RequestId>,
        payload: EnvelopePayload,
    ) {
        match payload {
            EnvelopePayload::Stickers(StickersPayload::EmojiStatuses { statuses }) => {
                self.accept_emoji_statuses(purpose, request, statuses);
            }
            EnvelopePayload::Stickers(StickersPayload::EmojiStatusCustomEmojis {
                custom_emoji_ids,
            }) => {
                self.accept_emoji_status_ids(purpose, request, custom_emoji_ids);
            }
            EnvelopePayload::Stickers(StickersPayload::AnimatedEmoji { sticker, files }) => {
                self.accept_animated_emoji(purpose, request, sticker, files);
            }
            EnvelopePayload::Stickers(StickersPayload::Emojis { emojis }) => {
                if purpose == Some(RequestPurpose::GetKeywordEmojis) {
                    self.stickers.emoji.keyword_emojis.answered(request, emojis);
                }
            }
            EnvelopePayload::Stickers(StickersPayload::EmojiCategories { categories, files }) => {
                self.accept_emoji_categories(purpose, request, categories, files);
            }
            _ => {}
        }
    }

    /// Slice S10: store `emojiStatuses` for the list whose request answered.
    pub fn accept_emoji_statuses(
        &mut self,
        purpose: Option<RequestPurpose>,
        request: Option<crate::ids::RequestId>,
        statuses: Vec<EmojiStatusItem>,
    ) {
        // Only the ask a list waits for fills it: an older one, asked
        // before a status change, carries the old list.
        let lists = &mut self.stickers.emoji.lists;
        if purpose == Some(RequestPurpose::GetRecentEmojiStatuses) {
            lists.recent_statuses.answered(request, statuses);
        } else if purpose == Some(RequestPurpose::GetUpgradedGiftEmojiStatuses) {
            lists.upgraded_gift_statuses.answered(request, statuses);
        }
    }

    /// Slice S10: store `emojiStatusCustomEmojis` for the list whose request
    /// answered.
    pub fn accept_emoji_status_ids(
        &mut self,
        purpose: Option<RequestPurpose>,
        request: Option<crate::ids::RequestId>,
        custom_emoji_ids: Vec<i64>,
    ) {
        let lists = &mut self.stickers.emoji.lists;
        if purpose == Some(RequestPurpose::GetThemedEmojiStatuses) {
            lists.themed_statuses.answered(request, custom_emoji_ids);
        } else if purpose == Some(RequestPurpose::GetDefaultEmojiStatuses) {
            lists.default_statuses.answered(request, custom_emoji_ids);
        } else if purpose == Some(RequestPurpose::GetDefaultChatEmojiStatuses) {
            lists
                .chat_default_statuses
                .answered(request, custom_emoji_ids);
        }
    }

    /// Slice S10: store `animatedEmoji` under `GetAnimatedEmoji`.
    pub fn accept_animated_emoji(
        &mut self,
        purpose: Option<RequestPurpose>,
        request: Option<crate::ids::RequestId>,
        sticker: Option<StickerItem>,
        files: Vec<ParsedFile>,
    ) {
        if purpose == Some(RequestPurpose::GetAnimatedEmoji)
            && self.stickers.emoji.animated.answered(request, sticker)
        {
            self.remember_files(&files);
        }
    }

    /// Store `emojiCategories` under `GetStickerCategories`.
    pub fn accept_emoji_categories(
        &mut self,
        purpose: Option<RequestPurpose>,
        request: Option<crate::ids::RequestId>,
        categories: Vec<EmojiCategory>,
        files: Vec<ParsedFile>,
    ) {
        if purpose == Some(RequestPurpose::GetStickerCategories)
            && self
                .stickers
                .emoji
                .sticker_categories
                .answered(request, categories)
        {
            self.remember_files(&files);
        }
    }

    /// Slice S10: store a `getCustomEmojiStickers` answer in the emoji panel.
    ///
    /// A re-sent sticker replaces the old entry and moves to the end. Past
    /// [`CUSTOM_EMOJI_CACHE_CAP`] entries the oldest are dropped, except ids
    /// [`Self::open_chat_custom_emoji_ids`] says are on screen; a dropped
    /// id is resolved again the next time it shows (its attempt mark is
    /// cleared so the request goes out).
    pub fn accept_custom_emoji_stickers(&mut self, stickers: Vec<StickerItem>) {
        let emoji = &mut self.stickers.emoji;
        // The last occurrence of an id wins, like the old retain + push.
        let mut newest: HashMap<(Option<i64>, i64), usize> = HashMap::new();
        for (ix, sticker) in stickers.iter().enumerate() {
            newest.insert(Self::custom_emoji_key(sticker), ix);
        }
        emoji.custom_emoji_stickers.update(|list| {
            list.retain(|old| !newest.contains_key(&Self::custom_emoji_key(old)));
            list.extend(
                stickers
                    .into_iter()
                    .enumerate()
                    .filter(|(ix, sticker)| {
                        newest.get(&Self::custom_emoji_key(sticker)) == Some(ix)
                    })
                    .map(|(_, sticker)| sticker),
            );
        });
        let mut excess = self
            .stickers
            .emoji
            .custom_emoji_stickers
            .len()
            .saturating_sub(CUSTOM_EMOJI_CACHE_CAP);
        if excess == 0 {
            return;
        }
        // What the screen shows right now is never evicted; derived from
        // state each time, so there is no second list to keep in sync.
        let wanted: HashSet<i64> = self.open_chat_custom_emoji_ids().into_iter().collect();
        let emoji = &mut self.stickers.emoji;
        let mut dropped_ids = Vec::new();
        emoji.custom_emoji_stickers.update(|list| {
            list.retain(|sticker| {
                let visible = sticker
                    .custom_emoji_id
                    .is_some_and(|id| wanted.contains(&id));
                if excess == 0 || visible {
                    return true;
                }
                excess -= 1;
                dropped_ids.extend(sticker.custom_emoji_id);
                false
            });
        });
        for id in dropped_ids {
            emoji.custom_lookups.forget(id);
        }
    }

    /// Identity of a resolved custom emoji: its id, or (for items without
    /// one) the sticker's file.
    fn custom_emoji_key(sticker: &StickerItem) -> (Option<i64>, i64) {
        match sticker.custom_emoji_id {
            Some(id) => (Some(id), 0),
            None => (None, i64::from(sticker.file_id.0)),
        }
    }

    /// Custom emoji the chats on screen show (the main window's and each
    /// chat window's, with their threads and Saved Messages views): ids in
    /// message text and style link cards, custom-emoji reactions under
    /// messages, and those the open reaction picker offers. Sorted and
    /// deduplicated.
    pub fn open_chat_custom_emoji_ids(&self) -> Vec<i64> {
        use crate::telegram::envelope::{LinkPreviewKind, ReactionType};
        let mut ids = Vec::new();
        for message in self.shown_messages() {
            if let Some(reactions) = message
                .interaction_info
                .as_ref()
                .and_then(|info| info.reactions.as_ref())
            {
                ids.extend(reactions.reactions.iter().filter_map(|reaction| {
                    match reaction.reaction_type {
                        ReactionType::CustomEmoji { custom_emoji_id } => Some(custom_emoji_id),
                        _ => None,
                    }
                }));
            }
            if let MessageContent::Text(text) = &message.content {
                ids.extend(text.entities.iter().filter_map(|entity| match entity.kind {
                    TextEntityKind::CustomEmoji { custom_emoji_id } => Some(custom_emoji_id),
                    _ => None,
                }));
                if let Some(LinkPreviewKind::TextCompositionStyle { custom_emoji_id }) =
                    text.link_preview.as_ref().map(|preview| &preview.kind)
                    && *custom_emoji_id != 0
                {
                    ids.push(*custom_emoji_id);
                }
            }
            // The custom emoji in the text of a poll's options.
            if let MessageContent::Poll(poll) = &message.content {
                for option in &poll.poll.options {
                    ids.extend(
                        option
                            .entities
                            .iter()
                            .filter_map(|entity| match entity.kind {
                                TextEntityKind::CustomEmoji { custom_emoji_id } => {
                                    Some(custom_emoji_id)
                                }
                                _ => None,
                            }),
                    );
                }
            }
            ids.extend(viewer_caption_custom_emoji(&message.content));
            // The status after a sender's name in a group.
            ids.extend(self.sender_status_id(message));
        }
        // The status next to the name in the open profile panel.
        if let Some(crate::state::InfoPanelTarget::User(user_id)) = self.users_state.open_info_panel
            && let Some(user) = self.user(user_id)
            && user.is_premium
        {
            ids.push(user.emoji_status_id);
        }
        // The emoji repeated behind reply strips.
        ids.extend(self.reply_background_emoji_ids());
        // Captions of the Shared Media lists the viewer pages over.
        for item in self
            .media
            .shared_media
            .tabs
            .iter()
            .flat_map(|tab| tab.items.iter())
        {
            if let Some(message) = &item.message {
                ids.extend(viewer_caption_custom_emoji(&message.content));
            }
        }
        // Custom emoji in chat-list previews.
        for chat in self.chats.values() {
            ids.extend(
                chat.last_preview_style()
                    .entities
                    .iter()
                    .filter_map(|entity| match entity.kind {
                        TextEntityKind::CustomEmoji { custom_emoji_id } => Some(custom_emoji_id),
                        _ => None,
                    }),
            );
            // Premium emoji statuses after row titles.
            if let Some(crate::peer_badge::TitleBadge::EmojiStatus(id)) =
                self.chat_title_badge(chat)
            {
                ids.push(id);
            }
            // The verifying bot's icon before the title.
            ids.extend(self.chat_bot_verification_icon(chat));
        }
        // Custom emoji icons of the topics listed on forum rows, and the
        // custom emoji in the topic rows' previews.
        for topic in self.threads.forum_topics.values().flatten() {
            ids.push(topic.icon_custom_emoji_id);
            let entities = topic.last_message.iter().flat_map(|m| &m.style.entities);
            ids.extend(entities.filter_map(|entity| match entity.kind {
                TextEntityKind::CustomEmoji { custom_emoji_id } => Some(custom_emoji_id),
                _ => None,
            }));
        }
        // The quick reaction, drawn in Settings.
        if let Some(crate::state::ReactionChoice::CustomEmoji(id)) = self.stickers.default_reaction
        {
            ids.push(id);
        }
        for options in self.stickers.message_reaction_options.ready_options() {
            ids.extend(options.all().into_iter().filter_map(|choice| match choice {
                crate::state::ReactionChoice::CustomEmoji(id) => Some(id),
                crate::state::ReactionChoice::Emoji(_) => None,
            }));
        }
        ids.retain(|id| *id > 0);
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// [`Self::open_chat_custom_emoji_ids`] that are neither resolved
    /// (`custom_emoji_stickers`) nor already attempted, capped at the
    /// server's 200-ids-per-call limit.
    pub fn message_custom_emoji_ids_to_resolve(&self) -> Vec<i64> {
        self.unresolved_custom_emoji_ids(self.open_chat_custom_emoji_ids())
    }

    /// `ids` minus the resolved and already attempted ones, capped at 200.
    pub fn unresolved_custom_emoji_ids(&self, mut ids: Vec<i64>) -> Vec<i64> {
        ids.retain(|id| self.custom_emoji_needs_resolving(*id));
        ids.truncate(200);
        ids
    }

    /// Neither resolved nor already asked for.
    pub fn custom_emoji_needs_resolving(&self, id: i64) -> bool {
        let emoji = &self.stickers.emoji;
        !emoji.custom_lookups.attempted(id) && emoji.custom_emoji_stickers.lookup(id).is_none()
    }

    /// Image files of the open chat's resolved custom emoji that still need
    /// a download (the renderer shows the fallback emoji until they land).
    pub fn open_chat_custom_emoji_files(&self) -> Vec<crate::ids::FileId> {
        self.custom_emoji_files_for(&self.open_chat_custom_emoji_ids())
    }

    /// [`Self::open_chat_custom_emoji_files`] for `ids`.
    pub fn custom_emoji_files_for(&self, ids: &[i64]) -> Vec<crate::ids::FileId> {
        let stickers = &self.stickers.emoji.custom_emoji_stickers;
        ids.iter()
            .filter_map(|id| stickers.lookup(*id)?.display_file_id())
            .filter(|file| self.should_download(*file))
            .collect()
    }

    /// Slice S10: an emoji-status or emoji-set mutation succeeded — drop the
    /// affected cache so the next fetch shows the server-confirmed state.
    pub fn invalidate_emoji_caches(
        &mut self,
        purpose: Option<RequestPurpose>,
        request: Option<crate::ids::RequestId>,
    ) {
        if purpose == Some(RequestPurpose::ChangeEmojiSet) {
            let mutation = &mut self.stickers.emoji.mutation;
            if mutation.waits_for(request) || mutation.is_failed() {
                *mutation = SetMutation::Idle;
            }
        }
        if matches!(
            purpose,
            Some(RequestPurpose::SetEmojiStatus | RequestPurpose::ClearRecentEmojiStatuses)
        ) {
            if let Some(Some(id)) = self.stickers.emoji.status_change.answered(request) {
                self.remember_emoji_pack_usage(&[id]);
            }
            // The recents the change made wrong go, and a fetch still out
            // asked before it: its request is dropped with its stage.
            let recent = &mut self.stickers.emoji.lists.recent_statuses;
            let asked = recent.request();
            *recent = crate::state::fetch::Fetch::Idle;
            if let Some(asked) = asked {
                drop(self.requests.take(asked));
            }
        }
        if matches!(
            purpose,
            Some(RequestPurpose::ChangeEmojiSet | RequestPurpose::ReorderInstalledEmojiSets)
        ) {
            self.invalidate_installed_emoji_sets();
        }
    }
}

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod keyword_language_tests;
