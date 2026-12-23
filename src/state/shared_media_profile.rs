//! The profile-style tabs of the shared-media gallery (tdesktop
//! `info/profile/tabs`): which tabs a chat shows, the Photos / Videos split
//! (tdesktop's `profile-media-tabs-expanded` option), the tabs that load
//! from their own TDLib methods (Stories and Gifts) instead of
//! `searchChatMessages`, and the saved-music Playlist page.
//!
//! tdesktop lists the tabs in this order: Posts / Stories, Gifts, Media
//! (or Photos and Videos once expanded), Saved, Files, Links, Music, Polls,
//! Voice, GIFs. A tab with no items is hidden (`shown = count > 0`). Saved
//! Messages and the common-groups / similar tabs are not shared media.
use super::*;
use crate::ids::{FileId, RequestId};
use crate::premium_hub::GiftsPage;
use crate::state::paged::{Page, Paged};
use crate::telegram::envelope::{ChatKind, ProfileAudio, ProfileAudiosPage};
use std::collections::{HashMap, HashSet};

/// What a click on a gallery row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SharedMediaAction {
    /// Jump to the message (viewable media opens the viewer first).
    #[default]
    Message,
    /// Open the story in the story viewer.
    Story(i32),
    /// Open the chat's received gifts.
    Gift,
}

/// What a grid tile of the Stories and Gifts tabs draws.
#[derive(Debug, Clone, Default)]
pub enum SharedMediaVisual {
    #[default]
    None,
    /// A story's thumbnail: file ids to try in order, and the picture size.
    Story {
        thumbs: Vec<FileId>,
        width: i32,
        height: i32,
    },
    /// A received gift: its sticker, backdrop and price.
    Gift(Box<crate::premium_hub::ReceivedGift>),
}

/// `getChatMessageCount` / `MEDIA_COUNT_FILTERS` index of the extra
/// filters the tab bar needs (see `EXTRA_COUNT_FILTERS`).
pub const COUNT_KEY_POLLS: u8 = 7;
pub const COUNT_KEY_VOICE: u8 = 8;
/// Count keys of the tabs that load from their own method; their total
/// comes with their first page.
pub const COUNT_KEY_STORIES: u8 = 9;
pub const COUNT_KEY_GIFTS: u8 = 10;

impl SharedMediaTab {
    /// The order the tab bar shows tabs in (tdesktop's profile tab order).
    pub const DISPLAY: [SharedMediaTab; Self::COUNT] = [
        SharedMediaTab::Stories,
        SharedMediaTab::Gifts,
        SharedMediaTab::Media,
        SharedMediaTab::Photos,
        SharedMediaTab::Videos,
        SharedMediaTab::Files,
        SharedMediaTab::Links,
        SharedMediaTab::Music,
        SharedMediaTab::Polls,
        SharedMediaTab::Voice,
        SharedMediaTab::Gifs,
    ];

    /// The count keys (`chat_media_counts`) that add up to this tab's size.
    pub fn count_keys(self) -> &'static [u8] {
        match self {
            SharedMediaTab::Media => &[0, 1],
            SharedMediaTab::Photos => &[0],
            SharedMediaTab::Videos => &[1],
            SharedMediaTab::Files => &[2],
            SharedMediaTab::Music => &[3],
            SharedMediaTab::Links => &[4],
            SharedMediaTab::Gifs => &[6],
            SharedMediaTab::Polls => &[COUNT_KEY_POLLS],
            SharedMediaTab::Voice => &[COUNT_KEY_VOICE],
            SharedMediaTab::Stories => &[COUNT_KEY_STORIES],
            SharedMediaTab::Gifts => &[COUNT_KEY_GIFTS],
        }
    }

    /// Whether the tab lists messages (`searchChatMessages`).
    pub fn lists_messages(self) -> bool {
        self.filter_constructor().is_some()
    }

    /// Tab label for the chat: a channel's stories are its "Posts".
    pub fn label_in(self, is_channel: bool) -> &'static str {
        if is_channel && self == SharedMediaTab::Stories {
            "Posts"
        } else {
            self.label()
        }
    }

    /// Whether the chat can have this tab at all: stories and gifts belong
    /// to users and channels.
    pub fn available_in(self, kind: &ChatKind) -> bool {
        let user = matches!(kind, ChatKind::Private { user_id } if user_id.0 > 0);
        let channel = matches!(
            kind,
            ChatKind::Supergroup {
                is_channel: true,
                ..
            }
        );
        match self {
            SharedMediaTab::Stories | SharedMediaTab::Gifts => user || channel,
            _ => true,
        }
    }
}

/// The tabs the tab bar shows for a chat, in display order. A tab shows
/// once its count is known to be above zero; the active tab always shows,
/// and so does Media (or, when split, Photos and Videos) while its count is
/// still unknown so the bar is never empty.
pub fn visible_tabs(
    kind: Option<&ChatKind>,
    counts: Option<&HashMap<u8, i32>>,
    media_split: bool,
    active: SharedMediaTab,
    failed: impl Fn(SharedMediaTab) -> bool,
) -> Vec<SharedMediaTab> {
    let known = |tab: SharedMediaTab| -> Option<i32> {
        let counts = counts?;
        let mut sum = 0;
        for key in tab.count_keys() {
            sum += *counts.get(key)?;
        }
        Some(sum)
    };
    SharedMediaTab::DISPLAY
        .into_iter()
        .filter(|&tab| {
            if tab == active {
                return true;
            }
            if let Some(kind) = kind
                && !tab.available_in(kind)
            {
                return false;
            }
            // A tab whose page failed has no count to judge by: it stays
            // for its Retry.
            if failed(tab) {
                return true;
            }
            match tab {
                SharedMediaTab::Media => !media_split && known(tab).is_none_or(|n| n > 0),
                SharedMediaTab::Photos | SharedMediaTab::Videos => {
                    media_split && known(tab).is_some_and(|n| n > 0)
                }
                _ => known(tab).is_some_and(|n| n > 0),
            }
        })
        .collect()
}

/// One page of a profile tab (Stories, Gifts) as it landed.
pub struct ProfilePage {
    pub items: Vec<SharedMediaItem>,
    pub total_count: i32,
    pub has_more: bool,
    /// Adds to the loaded items instead of replacing them.
    pub append: bool,
}

impl SharedMediaState {
    /// Split (`true`) or merge Media into Photos and Videos. Returns the
    /// tab the gallery should now show when the active one went away, and
    /// whether it still has to be fetched.
    pub fn set_media_split(
        &mut self,
        split: bool,
        counts: Option<&HashMap<u8, i32>>,
    ) -> Option<(SharedMediaTab, bool)> {
        if self.media_split == split {
            return None;
        }
        self.media_split = split;
        let target = match (split, self.active_tab) {
            (true, SharedMediaTab::Media) => {
                let photos = counts.and_then(|c| c.get(&0)).copied().unwrap_or(1);
                if photos > 0 {
                    SharedMediaTab::Photos
                } else {
                    SharedMediaTab::Videos
                }
            }
            (false, SharedMediaTab::Photos | SharedMediaTab::Videos) => SharedMediaTab::Media,
            _ => return None,
        };
        let needs_fetch = self.select_tab(target);
        Some((target, needs_fetch))
    }

    /// A first page of a profile tab went out as `request`: the tab waits
    /// for it alone, so an older page (an append from before the gallery was
    /// closed and reopened) is dropped. The other tabs keep their requests,
    /// so they load side by side.
    pub fn begin_profile_fetch(&mut self, tab: SharedMediaTab, request: RequestId) {
        let state = self.tab_state(tab);
        state.list_epoch = state.list_epoch.saturating_add(1);
        state.status = SharedMediaTabStatus::Loading { request };
    }

    /// Whether the tab has a next page to ask for and none is in flight.
    pub fn profile_more_askable(&self, tab: SharedMediaTab) -> bool {
        self.tab_at(tab).is_some_and(|state| state.more_askable())
    }

    /// The next page of a profile tab went out as `request`; `false`,
    /// changing nothing, when there is nothing more or a page is already
    /// loading.
    pub fn begin_profile_more(&mut self, tab: SharedMediaTab, request: RequestId) -> bool {
        self.tab_state(tab).start_more(request)
    }

    /// Whether `request` is a page (first or older) the open gallery's `tab`
    /// of `chat_id` waits for.
    pub(crate) fn accepts_profile(
        &self,
        chat_id: ChatId,
        tab: SharedMediaTab,
        request: RequestId,
    ) -> bool {
        self.accepts_first(chat_id, tab, request) || self.accepts_more(chat_id, tab, request)
    }

    /// A page of a profile tab landed. `append` adds to the loaded items.
    /// `false` when `request` is not a page the open gallery's tab waits
    /// for, so it changed nothing.
    pub fn accept_profile(
        &mut self,
        chat_id: ChatId,
        tab: SharedMediaTab,
        request: RequestId,
        page: ProfilePage,
    ) -> bool {
        if !self.accepts_profile(chat_id, tab, request) {
            return false;
        }
        let ProfilePage {
            items,
            total_count,
            has_more,
            append,
        } = page;
        let state = self.tab_state(tab);
        if append {
            state.items.extend(items);
        } else {
            state.items = items;
        }
        state.total_count = total_count.max(state.items.len() as i32);
        state.has_more = has_more;
        state.status = if state.items.is_empty() {
            SharedMediaTabStatus::Empty
        } else {
            SharedMediaTabStatus::ready()
        };
        true
    }

    /// A page of `tab` could not be sent: the tab shows the failure with its
    /// Retry (a first page), or the list its retry row (an `append`ed one).
    pub fn fail_profile_unsent(&mut self, tab: SharedMediaTab, append: bool, error: String) {
        let state = self.tab_state(tab);
        if append && state.status.is_ready() {
            state.fail_more_unsent(error);
            return;
        }
        state.items.clear();
        state.total_count = 0;
        state.status = SharedMediaTabStatus::Failed(error);
    }

    /// A load of `tab` failed; `true` when the tab itself failed (a failed
    /// further page keeps a loaded tab as it is).
    pub fn fail_profile(
        &mut self,
        chat_id: ChatId,
        tab: SharedMediaTab,
        request: RequestId,
        error: String,
    ) -> bool {
        if !self.accepts_profile(chat_id, tab, request) {
            return false;
        }
        let state = self.tab_state(tab);
        if state.status.is_ready() {
            state.fail_more_page(request, error);
            return false;
        }
        state.items.clear();
        state.total_count = 0;
        state.status = SharedMediaTabStatus::Failed(error);
        true
    }
}

/// The story a Stories tab item shows.
fn story_of(item: &SharedMediaItem) -> Option<i32> {
    match item.action {
        SharedMediaAction::Story(id) => Some(id),
        _ => None,
    }
}

/// Thumbnail candidates of a story, best first: the photo size nearest a
/// grid tile, or the video's thumbnail.
fn story_thumbs(story: &crate::telegram::envelope::ParsedStory) -> (Vec<FileId>, i32, i32) {
    use crate::telegram::envelope::StoryContentView;
    const TILE: i32 = 200;
    match &story.content {
        StoryContentView::Photo { sizes } => {
            let mut sorted: Vec<_> = sizes.iter().collect();
            sorted.sort_by_key(|size| (size.width - TILE).abs());
            let (width, height) = sorted.first().map_or((0, 0), |s| (s.width, s.height));
            (
                sorted.iter().map(|size| size.file_id).collect(),
                width,
                height,
            )
        }
        StoryContentView::Video {
            thumb_file_id,
            thumb_width,
            thumb_height,
            ..
        } => (
            thumb_file_id.iter().copied().collect(),
            *thumb_width,
            *thumb_height,
        ),
        _ => (Vec::new(), 0, 0),
    }
}

/// The tile for a story posted to the profile.
pub fn story_item(
    story: Option<&crate::telegram::envelope::ParsedStory>,
    id: i32,
) -> SharedMediaItem {
    let caption: String = story
        .map(|story| story.caption.chars().take(60).collect())
        .unwrap_or_default();
    let (thumbs, width, height) = story.map(story_thumbs).unwrap_or_default();
    SharedMediaItem {
        message_id: MessageId(0),
        glyph: SharedMediaTab::Stories.glyph(),
        label: caption_or(&[&caption], "Story"),
        message: None,
        date: story.map_or(0, |story| story.date),
        action: SharedMediaAction::Story(id),
        visual: SharedMediaVisual::Story {
            thumbs,
            width,
            height,
        },
        meta: SharedMediaMeta::None,
        file: FileId(0),
    }
}

/// The tile for a received gift: its price or collectible name, with the
/// sender's note as the label when there is one.
pub fn gift_item(gift: &crate::premium_hub::ReceivedGift) -> SharedMediaItem {
    let label = if gift.text.is_empty() {
        gift.headline()
    } else {
        format!("{} — {}", gift.headline(), gift.text)
    };
    SharedMediaItem {
        message_id: MessageId(0),
        glyph: SharedMediaTab::Gifts.glyph(),
        label,
        message: None,
        date: gift.date,
        action: SharedMediaAction::Gift,
        visual: SharedMediaVisual::Gift(Box::new(gift.clone())),
        meta: SharedMediaMeta::None,
        file: FileId(0),
    }
}

/// A user's saved music (`getUserProfileAudios`), shown on the Playlist
/// page and as the profile's music button.
#[derive(Debug, Clone, Default)]
pub struct Playlist {
    /// Not asked, a page in flight, answered, outdated (a change of the
    /// playlist failed: the driver loads it again) or failed.
    pub list: Paged<PlaylistData>,
}

/// The tracks of a playlist so far and the count the server reports.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaylistData {
    pub tracks: Vec<ProfileAudio>,
    pub total_count: i32,
}

impl PlaylistData {
    /// A page of tracks; a track the page repeats is kept once.
    pub fn from_page(audios: Vec<ProfileAudio>, total_count: i32) -> Self {
        let mut data = Self::default();
        data.add(audios);
        data.total_count = total_count.max(data.tracks.len() as i32);
        data
    }

    fn add(&mut self, audios: Vec<ProfileAudio>) {
        for track in audios {
            let known =
                track.file_id.0 != 0 && self.tracks.iter().any(|old| old.file_id == track.file_id);
            if !known {
                self.tracks.push(track);
            }
        }
    }
}

impl Page for PlaylistData {
    /// The next page is asked by the number of tracks held, not an offset.
    fn next_offset(&self) -> &str {
        ""
    }

    fn append(&mut self, later: Self) {
        self.add(later.tracks);
        self.total_count = later.total_count.max(self.tracks.len() as i32);
    }
}

impl Playlist {
    /// Show `tracks` as the answered playlist.
    pub fn set_ready(&mut self, tracks: Vec<ProfileAudio>) {
        let total_count = tracks.len() as i32;
        self.list = Paged::Ready(PlaylistData {
            tracks,
            total_count,
        });
    }

    pub fn tracks(&self) -> &[ProfileAudio] {
        self.list.data().map_or(&[], |d| d.tracks.as_slice())
    }

    pub fn total_count(&self) -> i32 {
        self.list.data().map_or(0, |d| d.total_count)
    }

    pub fn loading(&self) -> bool {
        self.list.loading()
    }

    pub fn error(&self) -> Option<&str> {
        self.list.error()
    }

    /// The first page arrived (or failed).
    pub fn loaded(&self) -> bool {
        match &self.list {
            Paged::Idle => false,
            Paged::Loading { append, .. } => *append,
            _ => true,
        }
    }

    /// The first page is due: never asked, or a change outdated the list.
    /// An answer or a failure is not asked again (Retry resets it).
    pub fn asks_first_page(&self) -> bool {
        matches!(self.list, Paged::Idle | Paged::Outdated(_))
    }

    pub fn has_more(&self) -> bool {
        self.loaded() && !self.loading() && (self.tracks().len() as i32) < self.total_count()
    }
}

/// The message id the player uses for a playlist track. Tracks have no
/// message, so the (positive) file id is negated; real message ids are
/// never negative.
pub fn playlist_message_id(file_id: FileId) -> MessageId {
    MessageId(-i64::from(file_id.0))
}

/// "Performer — Title" for a saved track, or its file name.
pub fn track_name(audio: &ProfileAudio) -> String {
    let name = if !audio.performer.is_empty() || !audio.title.is_empty() {
        format!(
            "{} — {}",
            non_empty_or(&audio.performer, "Unknown artist"),
            non_empty_or(&audio.title, "Unknown track"),
        )
    } else {
        String::new()
    };
    caption_or(&[&name, &audio.file_name], "Music")
}

impl Session {
    /// The tabs the gallery shows for the open chat.
    pub fn shared_media_visible_tabs(&self) -> Vec<SharedMediaTab> {
        let gallery = &self.media.shared_media;
        let chat_id = gallery.chat_id();
        let kind = chat_id
            .and_then(|id| self.chats.get(&id.0))
            .map(|chat| &chat.kind);
        let counts =
            chat_id.and_then(|id| self.media.chat_media_counts.get(&(id.0, gallery.topic)));
        visible_tabs(
            kind,
            counts,
            gallery.media_split,
            gallery.active_tab,
            |tab| {
                gallery
                    .tabs
                    .get(tab.index())
                    .is_some_and(|state| matches!(state.status, SharedMediaTabStatus::Failed(_)))
            },
        )
    }

    /// Only into the entry the gallery's counts fetch opened, as a `count`
    /// answer does: an answer for a chat whose counts went meanwhile would
    /// make a partial entry that stops the next fetch.
    fn set_profile_count(&mut self, chat_id: ChatId, key: u8, count: i32) {
        if let Some(counts) = self
            .media
            .chat_media_counts
            .get_mut(&(chat_id.0, crate::ids::TopicId::None))
        {
            counts.insert(key, count);
        }
    }

    /// Ask for the thumbnails of the files (the next ingest downloads them).
    fn want_profile_thumbs(&mut self, ids: impl IntoIterator<Item = FileId>) {
        self.media
            .profile_thumbs_due
            .extend(ids.into_iter().filter(|id| id.0 != 0));
    }

    /// Thumbnails the Stories and Gifts grids still need.
    pub fn take_profile_thumbs(&mut self) -> Vec<FileId> {
        let mut seen = HashSet::new();
        std::mem::take(&mut self.media.profile_thumbs_due)
            .into_iter()
            .filter(|id| seen.insert(*id) && self.should_download(*id))
            .collect()
    }

    /// A page of `getChatPostedToChatPageStories` landed (the loaded ids
    /// are already merged into `stories.chat_page_stories`).
    pub(crate) fn apply_profile_stories(
        &mut self,
        chat_id: ChatId,
        request: RequestId,
        page: &[i32],
        total_count: i32,
    ) {
        let tab = SharedMediaTab::Stories;
        let state = self.media.shared_media.tab_at(tab);
        let older = state.is_some_and(|state| state.more_page_waits_for(request));
        // The tab lists its own pages: the chat's loaded list is shared with
        // the stories page, whose first page restarts it. An older page adds
        // what is not listed yet (a pinned story comes round again).
        let mut listed: HashSet<i32> = state
            .filter(|_| older)
            .map(|state| state.items.iter().filter_map(story_of).collect())
            .unwrap_or_default();
        let items: Vec<SharedMediaItem> = page
            .iter()
            .filter(|id| listed.insert(**id))
            .map(|id| story_item(self.stories.stories.get(&(chat_id.0, *id)), *id))
            .collect();
        let thumbs: Vec<FileId> = items
            .iter()
            .filter_map(|item| match &item.visual {
                SharedMediaVisual::Story { thumbs, .. } => thumbs.first().copied(),
                _ => None,
            })
            .collect();
        // tdesktop `Stories::albumIdsLoadMore`: the next page continues
        // from the last story of this one, and an empty page ends the list.
        // The total can stay above what TDLib still returns.
        let next = page.last().map(i32::to_string);
        let cursor = state.map(|state| state.next_offset.as_str());
        let has_more = next.is_some() && !(older && next.as_deref() == cursor);
        self.want_profile_thumbs(thumbs);
        self.set_profile_count(chat_id, COUNT_KEY_STORIES, total_count);
        // Only the gallery's own request fills the tab: a page the stories
        // page asked for is not the request the tab waits for.
        let accepted = self.media.shared_media.accept_profile(
            chat_id,
            tab,
            request,
            ProfilePage {
                items,
                total_count,
                has_more,
                append: older,
            },
        );
        if accepted {
            self.media.shared_media.tab_state(tab).next_offset = next.unwrap_or_default();
        }
    }

    /// A `receivedGifts` page asked for by the gallery's Gifts tab.
    pub(crate) fn apply_profile_gifts(&mut self, page: GiftsPage, pending: &PendingRequest) {
        let Some(chat_id) = pending.chat_id else {
            return;
        };
        let RequestPurpose::Media(MediaPurpose::GetProfileGifts { append }) = pending.purpose
        else {
            return;
        };
        let files: Vec<_> = page
            .gifts
            .iter()
            .flat_map(|gift| gift.gift.files.iter().cloned())
            .collect();
        self.remember_files(&files);
        self.want_profile_thumbs(files.iter().map(|file| file.id));
        let items = page.gifts.iter().map(gift_item).collect();
        // A further page with nothing in it cannot make progress.
        let has_more = !page.next_offset.is_empty() && !(append && page.gifts.is_empty());
        self.set_profile_count(chat_id, COUNT_KEY_GIFTS, page.total_count);
        let accepted = self.media.shared_media.accept_profile(
            chat_id,
            SharedMediaTab::Gifts,
            pending.id,
            ProfilePage {
                items,
                total_count: page.total_count,
                has_more,
                append,
            },
        );
        if accepted {
            let state = self.media.shared_media.tab_state(SharedMediaTab::Gifts);
            state.next_offset = page.next_offset;
        }
    }

    /// A `getUserProfileAudios` page for the user's playlist.
    pub(crate) fn apply_profile_audios(
        &mut self,
        page: ProfileAudiosPage,
        pending: Option<&PendingRequest>,
    ) {
        let Some(user_id) = pending.and_then(|p| p.user_id()) else {
            return;
        };
        self.remember_files(&page.files);
        let Some(request) = pending.map(|p| p.id) else {
            return;
        };
        // Only the page in flight lands; a change that outdated the list
        // meanwhile dropped it.
        self.media
            .playlists
            .entry(user_id)
            .or_default()
            .list
            .answer(
                request,
                PlaylistData::from_page(page.audios, page.total_count),
            );
    }

    /// A `getUserProfileAudios` request failed. `request` is the page that
    /// failed; `None` is a page that never left, which fails whatever the
    /// playlist was doing.
    pub(crate) fn fail_profile_audios(
        &mut self,
        user_id: i64,
        request: Option<RequestId>,
        error: String,
    ) {
        let list = &mut self.media.playlists.entry(user_id).or_default().list;
        match request {
            Some(_) => {
                list.fail(request, error);
            }
            None => list.send_failed(error),
        }
    }

    /// A profile tab's request failed: the tab shows the error with its
    /// Retry and stays in the bar.
    pub(crate) fn fail_profile_tab(
        &mut self,
        chat_id: ChatId,
        tab: SharedMediaTab,
        request: RequestId,
        error: String,
    ) {
        // The count stays unknown: the tab is kept for its Retry.
        self.media
            .shared_media
            .fail_profile(chat_id, tab, request, error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::UserId;

    fn user() -> ChatKind {
        ChatKind::Private { user_id: UserId(5) }
    }

    fn counts(pairs: &[(u8, i32)]) -> HashMap<u8, i32> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn display_order_lists_every_tab_once() {
        let mut seen = SharedMediaTab::DISPLAY.to_vec();
        seen.sort_by_key(|tab| tab.index());
        assert_eq!(seen, SharedMediaTab::ALL.to_vec());
        for (index, tab) in SharedMediaTab::ALL.iter().enumerate() {
            assert_eq!(tab.index(), index);
        }
    }

    #[test]
    fn filters_match_tdesktop_media_types() {
        let filter = |tab: SharedMediaTab| tab.filter_constructor();
        assert_eq!(
            filter(SharedMediaTab::Photos),
            Some("searchMessagesFilterPhoto")
        );
        assert_eq!(
            filter(SharedMediaTab::Videos),
            Some("searchMessagesFilterVideo")
        );
        assert_eq!(
            filter(SharedMediaTab::Polls),
            Some("searchMessagesFilterPoll")
        );
        // tdesktop's `RoundVoiceFile`: round videos live under Voice.
        assert_eq!(
            filter(SharedMediaTab::Voice),
            Some("searchMessagesFilterVoiceAndVideoNote")
        );
        for tab in [SharedMediaTab::Stories, SharedMediaTab::Gifts] {
            assert!(!tab.lists_messages());
        }
    }

    #[test]
    fn tabs_hide_until_their_count_is_above_zero() {
        let counts = counts(&[
            (0, 4),
            (1, 0),
            (2, 0),
            (3, 2),
            (4, 0),
            (6, 0),
            (7, 1),
            (8, 0),
        ]);
        let tabs = visible_tabs(
            Some(&user()),
            Some(&counts),
            false,
            SharedMediaTab::Media,
            |_| false,
        );
        assert_eq!(
            tabs,
            vec![
                SharedMediaTab::Media,
                SharedMediaTab::Music,
                SharedMediaTab::Polls
            ]
        );
    }

    #[test]
    fn unknown_counts_keep_media_and_hide_the_rest() {
        let tabs = visible_tabs(Some(&user()), None, false, SharedMediaTab::Media, |_| false);
        assert_eq!(tabs, vec![SharedMediaTab::Media]);
    }

    #[test]
    fn split_replaces_media_with_photos_and_videos() {
        let counts = counts(&[(0, 3), (1, 2)]);
        let tabs = visible_tabs(
            Some(&user()),
            Some(&counts),
            true,
            SharedMediaTab::Photos,
            |_| false,
        );
        assert_eq!(tabs, vec![SharedMediaTab::Photos, SharedMediaTab::Videos]);
        // Only videos: Photos is hidden.
        let counts = self::counts(&[(0, 0), (1, 2)]);
        let tabs = visible_tabs(
            Some(&user()),
            Some(&counts),
            true,
            SharedMediaTab::Videos,
            |_| false,
        );
        assert_eq!(tabs, vec![SharedMediaTab::Videos]);
    }

    #[test]
    fn active_tab_always_shows_and_unavailable_tabs_never() {
        let counts = counts(&[(COUNT_KEY_GIFTS, 2)]);
        let group = ChatKind::BasicGroup { basic_group_id: 1 };
        let tabs = visible_tabs(
            Some(&group),
            Some(&counts),
            false,
            SharedMediaTab::Files,
            |_| false,
        );
        assert!(!tabs.contains(&SharedMediaTab::Gifts));
        assert!(tabs.contains(&SharedMediaTab::Files));
        let channel = ChatKind::Supergroup {
            supergroup_id: 1,
            is_channel: true,
        };
        let tabs = visible_tabs(
            Some(&channel),
            Some(&counts),
            false,
            SharedMediaTab::Media,
            |_| false,
        );
        assert!(tabs.contains(&SharedMediaTab::Gifts));
        assert_eq!(SharedMediaTab::Stories.label_in(true), "Posts");
        assert_eq!(SharedMediaTab::Stories.label_in(false), "Stories");
    }

    #[test]
    fn story_tabs_lead_the_bar() {
        let counts = counts(&[(0, 1), (COUNT_KEY_STORIES, 5), (COUNT_KEY_GIFTS, 1)]);
        let tabs = visible_tabs(
            Some(&user()),
            Some(&counts),
            false,
            SharedMediaTab::Media,
            |_| false,
        );
        assert_eq!(
            tabs,
            vec![
                SharedMediaTab::Stories,
                SharedMediaTab::Gifts,
                SharedMediaTab::Media
            ]
        );
    }

    #[test]
    fn splitting_moves_the_active_tab() {
        let mut gallery = SharedMediaState::default();
        gallery.open_for(ChatId(1));
        let c = counts(&[(0, 0), (1, 3)]);
        let moved = gallery.set_media_split(true, Some(&c));
        assert_eq!(moved, Some((SharedMediaTab::Videos, true)));
        assert_eq!(gallery.active_tab, SharedMediaTab::Videos);
        assert_eq!(gallery.set_media_split(true, Some(&c)), None);
        let moved = gallery.set_media_split(false, Some(&c));
        assert_eq!(moved, Some((SharedMediaTab::Media, true)));
    }

    #[test]
    fn profile_pages_append_and_fail_without_losing_ready_items() {
        let mut gallery = SharedMediaState::default();
        gallery.open_for(ChatId(1));
        let row = |label: &str| SharedMediaItem {
            message_id: MessageId(0),
            glyph: "",
            label: label.into(),
            message: None,
            date: 0,
            action: SharedMediaAction::Gift,
            visual: SharedMediaVisual::None,
            meta: SharedMediaMeta::None,
            file: FileId(0),
        };
        let tab = SharedMediaTab::Gifts;
        let first = RequestId(1);
        gallery.begin_profile_fetch(tab, first);
        gallery.accept_profile(
            ChatId(1),
            tab,
            first,
            ProfilePage {
                items: vec![row("a")],
                total_count: 2,
                has_more: true,
                append: false,
            },
        );
        assert!(gallery.tabs[tab.index()].status.is_ready());
        let more = RequestId(2);
        assert!(gallery.begin_profile_more(tab, more));
        assert!(!gallery.begin_profile_more(tab, RequestId(3)));
        gallery.accept_profile(
            ChatId(1),
            tab,
            more,
            ProfilePage {
                items: vec![row("b")],
                total_count: 2,
                has_more: false,
                append: true,
            },
        );
        assert_eq!(gallery.tabs[tab.index()].items.len(), 2);
        assert!(!gallery.tabs[tab.index()].can_load_more());
        // A late failure keeps the list; another chat's answer is ignored.
        gallery.fail_profile(ChatId(1), tab, more, "boom".into());
        assert!(gallery.tabs[tab.index()].status.is_ready());
        gallery.accept_profile(
            ChatId(2),
            tab,
            more,
            ProfilePage {
                items: vec![],
                total_count: 0,
                has_more: false,
                append: false,
            },
        );
        assert_eq!(gallery.tabs[tab.index()].items.len(), 2);
    }

    #[test]
    fn a_page_from_before_the_gallery_was_reopened_is_dropped() {
        let mut gallery = SharedMediaState::default();
        gallery.open_for(ChatId(1));
        let tab = SharedMediaTab::Gifts;
        let row = SharedMediaItem {
            message_id: MessageId(0),
            glyph: "",
            label: "a".into(),
            message: None,
            date: 0,
            action: SharedMediaAction::Gift,
            visual: SharedMediaVisual::None,
            meta: SharedMediaMeta::None,
            file: FileId(0),
        };
        let first = RequestId(1);
        gallery.begin_profile_fetch(tab, first);
        gallery.accept_profile(
            ChatId(1),
            tab,
            first,
            ProfilePage {
                items: vec![row],
                total_count: 5,
                has_more: true,
                append: false,
            },
        );
        let more = RequestId(2);
        assert!(gallery.begin_profile_more(tab, more));
        gallery.close();
        gallery.open_for(ChatId(1));
        let fresh = RequestId(3);
        gallery.begin_profile_fetch(tab, fresh);
        assert!(!gallery.accept_profile(
            ChatId(1),
            tab,
            more,
            ProfilePage {
                items: vec![],
                total_count: 5,
                has_more: false,
                append: true
            }
        ));
        assert_eq!(
            gallery.tabs[tab.index()].status,
            SharedMediaTabStatus::Loading { request: fresh }
        );
        assert!(!gallery.fail_profile(ChatId(1), tab, more, "late".into()));
        assert!(gallery.accept_profile(
            ChatId(1),
            tab,
            fresh,
            ProfilePage {
                items: vec![],
                total_count: 5,
                has_more: true,
                append: false
            }
        ));
    }

    #[test]
    fn rows_for_stories_tracks_and_split_state() {
        let audio = ProfileAudio {
            file_id: crate::ids::FileId(1),
            title: "Night Drive".into(),
            performer: "Ada".into(),
            file_name: String::new(),
            duration: 214,
        };
        assert_eq!(track_name(&audio), "Ada — Night Drive");
        assert_eq!(playlist_message_id(audio.file_id), MessageId(-1));
        assert_eq!(story_item(None, 7).action, SharedMediaAction::Story(7));
        assert_eq!(story_item(None, 7).label, "Story");
        // With the option on, a fresh gallery opens on Photos, not Media.
        let mut gallery = SharedMediaState {
            media_split: true,
            ..Default::default()
        };
        assert_eq!(gallery.open_for(ChatId(1)), SharedMediaTab::Photos);
    }

    #[test]
    fn playlist_pages_until_the_total() {
        let mut playlist = Playlist::default();
        assert!(!playlist.has_more());
        let track = ProfileAudio {
            file_id: crate::ids::FileId(1),
            title: String::new(),
            performer: String::new(),
            file_name: "a.mp3".into(),
            duration: 0,
        };
        playlist.list = Paged::Ready(PlaylistData {
            tracks: vec![track.clone()],
            total_count: 2,
        });
        assert!(playlist.has_more());
        playlist.list = Paged::Ready(PlaylistData {
            tracks: vec![track; 2],
            total_count: 2,
        });
        assert!(!playlist.has_more());
    }
}
