//! Connect driver: stories.
use super::*;
use crate::clock::Instant;
use crate::ids::{ChatId, RequestId};
use crate::state::{ActiveGroupCall, LiveStoryJoinIntent};
use crate::state::{RequestPurpose, UploadId, UploadStage};
use crate::story_composer::{StoryMediaKind, StoryPrivacy};
use crate::story_page::story_page_op_label;
use crate::telegram::envelope::{StoryContentView, StoryListView};
use crate::telegram::requests::StoryMusicInput;
use crate::telegram::requests::{
    activate_story_stealth_mode as activate_story_stealth_mode_request,
    can_post_story as can_post_story_request, close_story, delete_story,
    edit_story as edit_story_request, edit_story_cover as edit_story_cover_request,
    get_chat_active_stories, get_chats_to_post_stories as get_chats_to_post_stories_request,
    get_story, get_story_available_reactions,
    get_story_custom_emoji_stickers as get_story_custom_emoji_stickers_request,
    get_story_interactions as get_story_interactions_request, load_active_stories, open_story,
    post_story as post_story_request, report_story as report_story_request, send_text_story_reply,
    set_story_custom_emoji_reaction as set_story_custom_emoji_reaction_request,
    set_story_privacy_settings as set_story_privacy_settings_request, set_story_reaction,
};
use crate::telegram::requests_story::{
    add_story_album_stories, create_story_album, delete_story_album, get_chat_archived_stories,
    get_chat_posted_to_chat_page_stories, get_chat_story_albums,
    get_close_friends as get_close_friends_request, get_story_album_stories,
    remove_story_album_stories, reorder_story_album_stories, reorder_story_albums,
    set_chat_active_stories_list, set_chat_pinned_stories,
    set_close_friends as set_close_friends_request, set_story_album_name,
    toggle_story_is_posted_to_chat_page,
};

mod albums;
mod music;
mod posting;
mod reply_media;

impl<S: JsonSender> ConnectDriver<S> {
    /// The next `loadActiveStories` page of `list`. Each `ok` asks for the
    /// next until a 404, because TDLib sends no updates for chats past the
    /// point loaded. The stories arrive as `updateChatActiveStories`
    /// updates and feed the story tray above the chat list.
    pub fn maybe_load_active_stories(
        &mut self,
        list: StoryListView,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let purpose = match list {
            StoryListView::Main => RequestPurpose::LoadActiveStories,
            StoryListView::Archive => RequestPurpose::LoadHiddenStories,
        };
        if !self.chats_path_active() || !self.session.stories.paging(list).may_load(Instant::now())
        {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        match self.sender.send_json(&load_active_stories(extra, list)) {
            Ok(()) => {
                self.session.stories.paging_mut(list).begin(extra);
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Story lists waiting out a failed page go on once the wait is over.
    pub(crate) fn active_stories_tick(&mut self, now: Instant) -> bool {
        let mut sent = false;
        for list in [StoryListView::Main, StoryListView::Archive] {
            let paging = self.session.stories.paging(list);
            if paging.retry().is_some() && paging.may_load(now) {
                sent |= matches!(self.maybe_load_active_stories(list), Ok(Some(_)));
            }
        }
        sent
    }

    /// Phase 9.1: refresh one chat's active stories (`getChatActiveStories`).
    /// The response is `chatActiveStories`, handled like the update.
    /// Asks for the active stories of every chat the reducer queued
    /// (`StoriesState::tray_refresh`). Run by the ingest that queued them;
    /// a chat whose send failed stays queued for the next ingest.
    pub fn refresh_story_trays(&mut self) {
        let chats: Vec<i64> = self.session.stories.tray_refresh.iter().copied().collect();
        for chat_id in chats {
            if self.get_chat_active_stories(ChatId(chat_id)).is_ok() {
                self.session.stories.tray_refresh.remove(&chat_id);
            }
        }
    }

    pub fn get_chat_active_stories(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .stories
            .asks
            .chat_out(chat_id.0, &self.session.requests)
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetChatActiveStories, Some(chat_id));
        match self
            .sender
            .send_json(&get_chat_active_stories(extra, chat_id))
        {
            Ok(()) => {
                self.session
                    .stories
                    .asks
                    .chat_sent(chat_id.0, extra, &self.session.requests);
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// stories-live-play: join the group call behind a live story
    /// (`storyContentLive.group_call_id`, `schema/td_api.tl:6662`).
    /// Two-step: `getGroupCall` (via `send_get_group_call`) creates the
    /// story stream's unjoined tracker, and the ingest pump issues
    /// `joinLiveStory` once it exists (`pending_live_story_join`). The
    /// story plays beside any 1:1 call or video chat you are in, which
    /// stay as they are (tdesktop `registerVideoStream`). A second join
    /// for the same story while its first is pending is refused.
    pub fn join_live_story(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Nothing would play the stream: no fetch, no join.
        if !self.ensure_call_engine() {
            return Err(ConnectSendError::CallsUnavailable);
        }
        let group_call_id = match self.session.stories.stories.get(&(chat_id.0, story_id)) {
            Some(story) => match story.content {
                StoryContentView::Live { group_call_id, .. } => group_call_id,
                _ => return Err(ConnectSendError::InvalidRequest),
            },
            None => return Err(ConnectSendError::InvalidRequest),
        };
        // This story's join is already on its way.
        if self
            .session
            .calls
            .pending_live_story_join
            .is_some_and(|join| join.group_call_id == group_call_id)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let failed = self
            .session
            .calls
            .story_stream
            .as_ref()
            .is_some_and(ActiveGroupCall::join_failed);
        if failed
            || self
                .session
                .stories
                .live
                .as_ref()
                .is_some_and(|live| live.group_call_id != group_call_id)
        {
            self.leave_live_story()?;
        }
        self.session.calls.pending_live_story_join = None;
        let extra = self.send_get_group_call(group_call_id)?;
        self.session
            .begin_live_story(chat_id.0, story_id, group_call_id);
        // A Join pressed again asks once more for what failed to load.
        if let Some(live) = self.session.live_story_mut(group_call_id) {
            live.retry_extras();
        }
        self.session.calls.pending_live_story_join = Some(LiveStoryJoinIntent {
            group_call_id,
            request: extra,
        });
        Ok(extra)
    }

    /// Phase 9.1: fetch one story's full content (`getStory`). Deduped by
    /// the story cache + in-flight per-story requests, and held back while
    /// a failed ask waits out its retry clock; the `story` response is
    /// authoritative on `(poster_chat_id, id)`.
    ///
    /// A send that is refused counts as a failed ask: its retry clock runs,
    /// so an open waiting for the story is dropped with the failure note
    /// instead of waiting for an answer that cannot come.
    pub fn get_story(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let sent = self.send_get_story(chat_id, story_id);
        if sent.is_err() {
            self.session.stories.story_fetch.failed(
                (chat_id.0, story_id),
                None,
                crate::clock::Instant::now(),
            );
        }
        sent
    }

    fn send_get_story(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let stories = &self.session.stories;
        if stories.stories.contains_key(&(chat_id.0, story_id))
            || stories.story_fetch_waiting((chat_id.0, story_id), crate::clock::Instant::now())
            || stories
                .asks
                .story_out((chat_id.0, story_id), &self.session.requests)
        {
            return Ok(None);
        }
        let extra = self
            .session
            .request_for_story(RequestPurpose::GetStory, chat_id, story_id);
        match self.sender.send_json(&get_story(extra, chat_id, story_id)) {
            Ok(()) => {
                self.session.stories.asks.story_sent(
                    (chat_id.0, story_id),
                    extra,
                    &self.session.requests,
                );
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// The user opened this story: a wait left by a failed `getStory` no
    /// longer holds it back.
    pub fn get_story_now(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.session
            .stories
            .story_fetch
            .forget_retry((chat_id.0, story_id));
        self.get_story(chat_id, story_id)
    }

    /// Phase 9.1: `openStory` — the user opened a story for viewing.
    /// Fire-and-forget; the `ok` answer needs no handling.
    pub fn open_story(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::OpenStory, Some(chat_id));
        match self.sender.send_json(&open_story(extra, chat_id, story_id)) {
            Ok(()) => {
                // The heart is ready to burst before the selector was ever
                // opened (tdesktop `Reactions::ready`). A send that fails
                // is asked again at the next story.
                let _ = self.request_reaction_stickers("\u{2764}");
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Phase 9.1: `closeStory` — the user closed a story. Fire-and-forget.
    pub fn close_story(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::CloseStory, Some(chat_id));
        match self
            .sender
            .send_json(&close_story(extra, chat_id, story_id))
        {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Phase 9.2: `getStoryAvailableReactions` (row_size 10, within the
    /// schema's 5–25 range). The `availableReactions` response feeds the
    /// story viewer's reaction picker. Deduped while a request is
    /// in-flight; cached afterwards (`Session::story_available_reactions`).
    pub fn get_story_available_reactions(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.stories.available_reactions.can_ask() {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetStoryAvailableReactions, None);
        self.session.stories.available_reactions.begin_with(extra);
        match self
            .sender
            .send_json(&get_story_available_reactions(extra, 10))
        {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                self.session.stories.available_reactions.cancel();
                Err(err)
            }
        }
    }

    /// Phase 9.2+: `getCustomEmojiStickers` for custom-emoji reaction
    /// visuals (picker options and the chosen reaction badge). Dedupes
    /// against the cache; one in-flight request at a time. The viewer
    /// tick calls this while open — it is a no-op when there is nothing
    /// new to fetch.
    pub fn maybe_fetch_story_custom_emoji_stickers(
        &mut self,
        ids: &[i64],
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.stories.custom_emoji_fetch.is_asking() {
            return Ok(None);
        }
        let ids: Vec<i64> = ids
            .iter()
            .copied()
            .filter(|id| *id > 0 && !self.session.stories.custom_emoji_stickers.contains_key(id))
            .collect();
        if ids.is_empty() {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetStoryCustomEmojiStickers, None);
        match self
            .sender
            .send_json(&get_story_custom_emoji_stickers_request(extra, &ids))
        {
            Ok(()) => {
                self.session.stories.custom_emoji_fetch.asked(extra);
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// [`Self::maybe_fetch_story_custom_emoji_stickers`] for the viewer's
    /// warm-up: whether its ids are settled. A fetch sent, or nothing left
    /// to fetch, is; a fetch refused, or one still out for other ids, is
    /// not, so the viewer asks again (it is no-op'd while the fetch is out).
    pub fn warm_story_custom_emoji_stickers(&mut self, ids: &[i64]) -> bool {
        match self.maybe_fetch_story_custom_emoji_stickers(ids) {
            Ok(Some(_)) => true,
            Ok(None) => !self.session.stories.custom_emoji_fetch.is_asking(),
            Err(_) => false,
        }
    }

    /// Phase 9.2: `setStoryReaction` — set (or with `None`, remove) the
    /// user's emoji reaction on a story. Gates: the story must be cached
    /// and must not be live (`setStoryReaction` is not supported for live
    /// stories, TDLib 1.8.67 `schema/td_api.tl:13809`). The reaction shows
    /// up via the follow-up `updateStory` (`story.chosen_reaction_type`).
    pub fn set_story_reaction(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
        emoji: Option<&str>,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let story = self
            .session
            .stories
            .stories
            .get(&(chat_id.0, story_id))
            .ok_or(ConnectSendError::InvalidRequest)?;
        if matches!(story.content, StoryContentView::Live { .. }) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if emoji.is_some_and(|emoji| emoji.trim().is_empty()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = if emoji.is_some() {
            RequestPurpose::SetStoryReaction
        } else {
            RequestPurpose::RemoveStoryReaction
        };
        let extra = self.session.request_for_story(purpose, chat_id, story_id);
        match self
            .sender
            .send_json(&set_story_reaction(extra, chat_id, story_id, emoji))
        {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Phase 9.2+: `setStoryReaction` with a `reactionTypeCustomEmoji`.
    /// Same gates as the emoji path (chats path, story cached, not live);
    /// the id must be positive. Premium enforcement is server-side —
    /// TDLib rejects non-Premium callers and the error surfaces on the
    /// in-flight request; the picker gates on
    /// `availableReaction.needs_premium`. Reuses
    /// `RequestPurpose::SetStoryReaction`: the `ok` is ignored either way
    /// (the truth arrives via `updateStory` → `chosen_reaction_type`).
    pub fn set_story_custom_emoji_reaction(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
        custom_emoji_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let story = self
            .session
            .stories
            .stories
            .get(&(chat_id.0, story_id))
            .ok_or(ConnectSendError::InvalidRequest)?;
        if matches!(story.content, StoryContentView::Live { .. }) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if custom_emoji_id <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra =
            self.session
                .request_for_story(RequestPurpose::SetStoryReaction, chat_id, story_id);
        match self
            .sender
            .send_json(&set_story_custom_emoji_reaction_request(
                extra,
                chat_id,
                story_id,
                custom_emoji_id,
            )) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Phase 9.2: `deleteStory` — delete a story posted by the current
    /// user. Gated on `story.can_be_deleted`. The deletion lands as
    /// `updateStoryDeleted`.
    pub fn delete_story(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let deletable = self
            .session
            .stories
            .stories
            .get(&(chat_id.0, story_id))
            .is_some_and(|story| story.can_be_deleted);
        if !deletable {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request_for_story(RequestPurpose::DeleteStory, chat_id, story_id);
        match self
            .sender
            .send_json(&delete_story(extra, chat_id, story_id))
        {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Phase 9.7: send a story-page request; on transport failure take the
    /// pending request back and mark the page op failed (the UI surfaces
    /// it; the driver never silently swallows it).
    fn send_story_page(
        &mut self,
        purpose: RequestPurpose,
        extra: RequestId,
        json: &str,
    ) -> Result<RequestId, ConnectSendError> {
        match self.sender.send_json(json) {
            Ok(()) => Ok(extra),
            Err(err) => {
                let chat_id = self.session.requests.take(extra).and_then(|p| p.chat_id);
                self.session.fail_story_page_send(
                    story_page_op_label(purpose),
                    extra,
                    chat_id,
                    "could not send".to_string(),
                );
                Err(err)
            }
        }
    }

    /// Phase 9.7: the chat must exist for story-page requests (or be the
    /// user's own account, whose Saved Messages chat may not be loaded yet).
    fn story_page_chat(&self, chat_id: ChatId) -> bool {
        self.chats_path_active()
            && (self.session.chats.contains_key(&chat_id.0)
                || Some(chat_id.0) == self.session.my_user_id)
    }
}
