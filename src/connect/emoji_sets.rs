//! Custom emoji pack browser; independent of regular sticker picker state.
use super::*;
use crate::emoji::{EmojiSetTab, SetMutation, StatusChange, StatusPicker};
use crate::ids::RequestId;
use crate::state::RequestPurpose;
use crate::sticker_suggest::suggest_emoji_for;
use crate::telegram::requests::{change_sticker_set, view_trending_sticker_sets};
use crate::telegram::requests_emoji::{
    get_animated_emoji, get_installed_emoji_sets, get_trending_emoji_sets, search_emoji_sets,
};

impl<S: JsonSender> ConnectDriver<S> {
    pub fn load_emoji_status_choices(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.stickers.emoji.status_picker = StatusPicker::Profile;
        self.session.stickers.emoji.reset_custom_emoji_lookups();
        for (purpose, build) in [
            (
                RequestPurpose::GetRecentEmojiStatuses,
                crate::telegram::requests_emoji::get_recent_emoji_statuses
                    as fn(RequestId) -> String,
            ),
            (
                RequestPurpose::GetThemedEmojiStatuses,
                crate::telegram::requests_emoji::get_themed_emoji_statuses
                    as fn(RequestId) -> String,
            ),
            (
                RequestPurpose::GetDefaultEmojiStatuses,
                crate::telegram::requests_emoji::get_default_emoji_statuses
                    as fn(RequestId) -> String,
            ),
            (
                RequestPurpose::GetUpgradedGiftEmojiStatuses,
                crate::telegram::requests_emoji::get_upgraded_gift_emoji_statuses
                    as fn(RequestId) -> String,
            ),
        ] {
            self.emoji_set_request(purpose, build)?;
        }
        Ok(())
    }

    /// The status selector closed: stop resolving its choices.
    pub fn close_emoji_status_choices(&mut self) {
        if self.session.stickers.emoji.status_picker == StatusPicker::Profile {
            self.session.stickers.emoji.status_picker = StatusPicker::Closed;
        }
    }

    /// Checks a status change and returns the `expiration_date` to send.
    /// Removing a status needs no Premium; setting one does.
    fn status_change_expiration(
        &self,
        custom_emoji_id: Option<i64>,
        duration_secs: i32,
    ) -> Result<i32, ConnectSendError> {
        let premium = self
            .session
            .my_user_id
            .and_then(|id| self.session.user(id))
            .is_some_and(|u| u.is_premium);
        if duration_secs < 0 || custom_emoji_id.is_some_and(|id| id <= 0 || !premium) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if custom_emoji_id.is_none() {
            return Ok(0);
        }
        crate::main_menu::emoji_status_expiration(crate::state::unix_ms_now() / 1000, duration_secs)
            .ok_or(ConnectSendError::InvalidRequest)
    }

    /// Set a collectible (upgraded gift) status for `duration_secs`
    /// (`0` keeps it). `custom_emoji_id` is the gift model's emoji, the
    /// cell the selector showed. `Ok(None)`: another change is in flight.
    pub fn change_collectible_emoji_status(
        &mut self,
        custom_emoji_id: i64,
        duration_secs: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let gift = self
            .session
            .stickers
            .emoji
            .upgraded_gift_statuses()
            .iter()
            .filter_map(|item| item.gift.clone())
            .find(|gift| gift.model_custom_emoji_id == custom_emoji_id)
            .ok_or(ConnectSendError::InvalidRequest)?;
        let expiration = self.status_change_expiration(Some(custom_emoji_id), duration_secs)?;
        self.send_status_change(None, |extra| {
            crate::telegram::requests_emoji::set_collectible_emoji_status(extra, &gift, expiration)
        })
    }

    /// The one way a status change goes out: refused while another change
    /// is in flight, and the stage holds the request until its answer or
    /// refusal. `emoji` is what a success adds to the recents.
    fn send_status_change(
        &mut self,
        emoji: Option<i64>,
        build: impl FnOnce(RequestId) -> String,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if self.session.stickers.emoji.status_change.is_busy() {
            return Ok(None);
        }
        let request = self.emoji_set_request(RequestPurpose::SetEmojiStatus, build)?;
        if let Some(request) = request {
            self.session.stickers.emoji.status_change = StatusChange::Setting { request, emoji };
        }
        Ok(request)
    }

    /// `custom_emoji_id: None` removes the status.
    pub fn change_emoji_status(
        &mut self,
        custom_emoji_id: Option<i64>,
        duration_secs: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let expiration = self.status_change_expiration(custom_emoji_id, duration_secs)?;
        self.send_status_change(custom_emoji_id, |extra| {
            crate::telegram::requests_emoji::set_emoji_status(extra, custom_emoji_id, expiration)
        })
    }

    pub fn clear_recent_emoji_statuses(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if self.session.stickers.emoji.status_change.is_busy() {
            return Ok(None);
        }
        let request = self.emoji_set_request(
            RequestPurpose::ClearRecentEmojiStatuses,
            crate::telegram::requests_emoji::clear_recent_emoji_statuses,
        )?;
        if let Some(request) = request {
            self.session.stickers.emoji.status_change = StatusChange::Clearing { request };
        }
        Ok(request)
    }

    /// `getCustomEmojiStickers` for one custom emoji a mini app suggests as the
    /// emoji status, so its sticker can be checked and shown. It does not wait
    /// for the shared lookup's other batches (a resolve pass that gets the
    /// slot first every time would starve it): TDLib answers the two side by
    /// side. A rate-limit hold is not bypassed; the lookup then fails, as the
    /// mini app hears `SUGGESTED_EMOJI_INVALID`.
    pub fn resolve_suggested_emoji(
        &mut self,
        custom_emoji_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        if custom_emoji_id <= 0 || !self.chats_path_active() || self.custom_emoji_hold.is_some() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.send_custom_emoji_lookup(&[custom_emoji_id])
    }

    /// `getCustomEmojiStickers` for one custom emoji on the shared lookup.
    /// `Ok(None)`: it is busy with another batch; ask again later.
    pub fn resolve_custom_emoji(
        &mut self,
        custom_emoji_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if custom_emoji_id <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.lookup_custom_emoji(&[custom_emoji_id])
    }

    /// No `getCustomEmojiStickers` is out and no rate limit holds them, so
    /// a resolve pass may send one. A lookup the stale-request sweep dropped
    /// unanswered counts as failed first, so its ids are asked for again.
    pub(crate) fn custom_emoji_lookup_idle(&mut self) -> bool {
        let requests = &self.session.requests;
        self.session
            .stickers
            .emoji
            .sweep_custom_emoji_lookups(|request| requests.get(request).is_some());
        self.custom_emoji_hold.is_none()
            && !self.session.stickers.emoji.custom_emoji_lookup_in_flight()
    }

    /// The one way a `getCustomEmojiStickers` goes out: `ids` are marked
    /// attempted while it is out, and asked for again when it is not sent
    /// or fails (`emoji::custom_lookup`). `Ok(None)` when another lookup
    /// is still out.
    pub(crate) fn lookup_custom_emoji(
        &mut self,
        ids: &[i64],
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if ids.is_empty() || !self.custom_emoji_lookup_idle() {
            return Ok(None);
        }
        self.send_custom_emoji_lookup(ids).map(Some)
    }

    /// Sends the lookup for `ids` and records it as out.
    pub(super) fn send_custom_emoji_lookup(
        &mut self,
        ids: &[i64],
    ) -> Result<RequestId, ConnectSendError> {
        let extra = self
            .session
            .request(RequestPurpose::GetCustomEmojiStickers, None);
        self.session
            .stickers
            .emoji
            .begin_custom_emoji_lookup(extra, ids);
        let json = crate::telegram::requests_emoji::get_custom_emoji_stickers(extra, ids);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            let emoji = &mut self.session.stickers.emoji;
            emoji.custom_emoji_lookup_not_sent(extra);
            return Err(err);
        }
        Ok(extra)
    }

    pub(crate) fn maybe_resolve_emoji_status_choices(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active()
            || self.session.stickers.emoji.status_picker == StatusPicker::Closed
            || !self.custom_emoji_lookup_idle()
        {
            return Ok(());
        }
        let mut ids: Vec<_> = self
            .session
            .stickers
            .emoji
            .recent_statuses()
            .iter()
            .map(|s| s.custom_emoji_id)
            .chain(
                self.session
                    .stickers
                    .emoji
                    .themed_status_ids()
                    .iter()
                    .copied(),
            )
            .chain(
                self.session
                    .stickers
                    .emoji
                    .default_status_ids()
                    .iter()
                    .copied(),
            )
            .chain(
                self.session
                    .stickers
                    .emoji
                    .chat_default_status_ids()
                    .iter()
                    .copied(),
            )
            .chain(
                self.session
                    .stickers
                    .emoji
                    .upgraded_gift_statuses()
                    .iter()
                    .filter_map(|item| item.gift.as_ref().map(|g| g.model_custom_emoji_id)),
            )
            .filter(|id| {
                *id > 0
                    && !self.session.stickers.emoji.custom_lookups.attempted(*id)
                    && !self
                        .session
                        .stickers
                        .emoji
                        .custom_emoji_stickers
                        .iter()
                        .any(|s| s.custom_emoji_id == Some(*id))
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.truncate(200);
        self.lookup_custom_emoji(&ids)?;
        Ok(())
    }

    /// Resolve custom emoji ids referenced by the open chat's message text.
    /// Unlike the status-panel variant this has no panel-open gate — message
    /// text renders in the normal chat view. Shares the status pipeline's
    /// purpose, cache, and attempted-set.
    pub(crate) fn maybe_resolve_message_custom_emoji(
        &mut self,
        open_chat_ids: &[i64],
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || !self.custom_emoji_lookup_idle() {
            return Ok(());
        }
        let mut ids = self
            .session
            .unresolved_custom_emoji_ids(open_chat_ids.to_vec());
        ids.extend(
            self.session
                .settings
                .media_prefs
                .recent_custom_emoji_ids
                .iter()
                .copied()
                .filter(|id| self.session.custom_emoji_needs_resolving(*id)),
        );
        ids.sort_unstable();
        ids.dedup();
        ids.truncate(200);
        self.lookup_custom_emoji(&ids)?;
        Ok(())
    }

    pub(super) fn emoji_set_request(
        &mut self,
        purpose: RequestPurpose,
        build: impl FnOnce(RequestId) -> String,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // A list is busy while its own fetch waits (an older ask that a
        // change outdated was dropped with its stage), a set change while
        // its stage holds the request. Nothing else is kept beside the stage.
        let busy = match self.session.stickers.emoji.lists.loading(purpose) {
            Some(loading) => loading,
            None if purpose == RequestPurpose::ChangeEmojiSet => {
                self.session.stickers.emoji.mutation.is_running()
            }
            None => false,
        };
        if busy {
            return Ok(None);
        }
        let extra = self.session.request(purpose, None);
        if let Err(err) = self.sender.send_json(&build(extra)) {
            self.session.requests.take(extra);
            self.session.stickers.emoji.lists.send_failed(
                purpose,
                crate::lang::tr(crate::lang::keys::Q_MEDIA_COULD_NOT_UPDATE_EMOJI_PACKS)
                    .to_string(),
            );
            return Err(err);
        }
        self.session.stickers.emoji.lists.sent(purpose, extra);
        Ok(Some(extra))
    }

    /// `getTrendingEmojiSets` from `from` (0 = the first page, which
    /// replaces the list; the list stays on screen meanwhile). The ask is
    /// the list's own stage: its answer lands only while it waits for it.
    fn ask_trending_emoji_sets(
        &mut self,
        from: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // The list's own stage says whether its page is out.
        if self.session.stickers.emoji.lists.trending.is_loading() {
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::GetTrendingEmojiSets, None);
        if let Err(err) = self
            .sender
            .send_json(&get_trending_emoji_sets(extra, from, 100))
        {
            self.session.requests.take(extra);
            self.session
                .stickers
                .emoji
                .lists
                .trending
                .fail(crate::lang::tr(
                    crate::lang::keys::Q_MEDIA_COULD_NOT_UPDATE_EMOJI_PACKS,
                ));
            return Err(err);
        }
        // Only a page that went out is waited for.
        self.session
            .stickers
            .emoji
            .lists
            .trending
            .begin(from, extra);
        Ok(Some(extra))
    }

    pub(crate) fn mark_emoji_packs_viewed(
        &mut self,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let ids: Vec<_> = self
            .session
            .stickers
            .emoji
            .lists
            .trending
            .sets()
            .iter()
            .map(|set| set.id)
            .collect();
        if ids.is_empty() {
            return Ok(None);
        }
        self.emoji_set_request(RequestPurpose::ViewTrendingEmojiSets, |id| {
            view_trending_sticker_sets(id, &ids)
        })
    }

    pub fn open_emoji_sets(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.stickers.emoji.open = true;
        // A cover whose download failed is tried again each time the box
        // opens.
        self.session.stickers.emoji.covers_requested.clear();
        // "Could not update emoji packs" was the last box's; a change
        // still in flight sets it again if it fails.
        self.session.stickers.emoji.mutation.forget_failure();
        self.select_emoji_set_tab(EmojiSetTab::Installed)
    }

    pub fn select_emoji_set_tab(
        &mut self,
        tab: EmojiSetTab,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.stickers.emoji.tab = tab;
        match tab {
            EmojiSetTab::Installed => self.emoji_set_request(
                RequestPurpose::GetInstalledEmojiSets,
                get_installed_emoji_sets,
            ),
            EmojiSetTab::Trending => {
                let asked = self.session.stickers.emoji.lists.trending.request();
                self.drop_request(asked);
                self.session.stickers.emoji.lists.trending.cancel();
                self.ask_trending_emoji_sets(0)
            }
            EmojiSetTab::Search => Ok(None),
        }
    }

    /// Download the cover previews of the sets the box lists, once each.
    pub fn ensure_emoji_pack_covers(&mut self) -> Result<(), ConnectSendError> {
        let emoji = &mut self.session.stickers.emoji;
        let listed: &[crate::telegram::envelope::StickerSetInfo] = match emoji.tab {
            EmojiSetTab::Installed => emoji.lists.installed.items(),
            EmojiSetTab::Trending => emoji.lists.trending.sets(),
            EmojiSetTab::Search => emoji.lists.search.items(),
        };
        let wanted: Vec<(i64, Vec<crate::ids::FileId>)> = listed
            .iter()
            .filter(|set| !emoji.covers_requested.contains(&set.id))
            .map(|set| {
                let files = set
                    .covers
                    .iter()
                    .filter_map(|cover| cover.display_file_id())
                    .collect();
                (set.id, files)
            })
            .collect();
        // A set counts as asked once its downloads went out, so a refused
        // send is tried again on the next draw.
        for (set_id, files) in wanted {
            self.ensure_media_files(&files)?;
            self.session.stickers.emoji.covers_requested.insert(set_id);
        }
        Ok(())
    }

    /// B11: the panel's emoji search also asks `getKeywordEmojis`, in the
    /// language of what was typed, the system language and English; the
    /// matches join the catalog's. Every query holds its own search, so
    /// another window's query is not replaced.
    pub fn search_keyword_emojis(&mut self, query: &str) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let query = query.trim();
        if query.is_empty() {
            self.session.stickers.emoji.keyword_emojis.cleared();
            return Ok(());
        }
        if self.session.stickers.emoji.keyword_emojis.asking(query) {
            return Ok(());
        }
        let codes =
            crate::emoji::keyword_language_codes(query, crate::emoji::system_locale().as_deref());
        let extra = self.session.request(RequestPurpose::GetKeywordEmojis, None);
        if let Err(err) = self
            .sender
            .send_json(&crate::telegram::requests::get_keyword_emojis(
                extra, query, &codes,
            ))
        {
            self.session.requests.take(extra);
            self.session.stickers.emoji.keyword_emojis.unsent(query);
            return Err(err);
        }
        self.session
            .stickers
            .emoji
            .keyword_emojis
            .asked(query, extra);
        Ok(())
    }

    /// Ask TDLib's on-device keyword search (`searchEmojis`) for each
    /// normalized query that has no answer yet, a few at a time; the
    /// answers land in `keyword_lookups`. Cheap to call on every sync.
    pub fn lookup_emoji_keywords<'a>(
        &mut self,
        queries: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let requests = &self.session.requests;
        let connected =
            self.session.connection == crate::telegram::envelope::ConnectionState::Ready;
        self.session
            .stickers
            .emoji
            .keyword_lookups
            .retain_in_flight(|id| requests.get(id).is_some(), connected);
        let locale = crate::emoji::system_locale();
        for query in queries {
            if !self.session.stickers.emoji.keyword_lookups.wants(query) {
                continue;
            }
            let codes = crate::emoji::keyword_language_codes(query, locale.as_deref());
            let extra = self.session.request(RequestPurpose::SearchEmojis, None);
            if let Err(err) = self
                .sender
                .send_json(&crate::telegram::search_emojis(extra, query, &codes))
            {
                self.session.requests.take(extra);
                return Err(err);
            }
            self.session
                .stickers
                .emoji
                .keyword_lookups
                .sent(extra, query.to_string());
        }
        Ok(())
    }

    /// The composer's emoji suggestions offer custom emoji from the
    /// installed emoji sets (tdesktop `SuggestionsWidget::appendCustom`):
    /// load the installed list when it was never asked for, and the sets'
    /// contents. Loaded and loading sets are skipped, so this is cheap to
    /// call whenever the strip is rebuilt; a failed list is not asked for
    /// again from here ([`Self::retry_suggestion_emoji_sets`]).
    pub fn ensure_suggestion_emoji_sets(&mut self) -> Result<(), ConnectSendError> {
        self.suggestion_emoji_sets(false)
    }

    /// [`Self::ensure_suggestion_emoji_sets`] for a new list opening (a
    /// `:` query, a word's bar): a list whose last request failed is
    /// asked for again.
    pub fn retry_suggestion_emoji_sets(&mut self) -> Result<(), ConnectSendError> {
        self.suggestion_emoji_sets(true)
    }

    fn suggestion_emoji_sets(&mut self, retry_failed: bool) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let installed = &self.session.stickers.emoji.lists.installed;
        if (installed.is_idle() || (retry_failed && installed.can_ask()))
            && self
                .session
                .stickers
                .emoji
                .lists
                .installed
                .items()
                .is_empty()
        {
            self.emoji_set_request(
                RequestPurpose::GetInstalledEmojiSets,
                get_installed_emoji_sets,
            )?;
        }
        let ids: Vec<i64> = self
            .session
            .stickers
            .emoji
            .lists
            .installed
            .items()
            .iter()
            .map(|set| set.id)
            .collect();
        self.ensure_library_sets(&ids)
    }

    pub fn search_emoji_packs(
        &mut self,
        query: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.select_emoji_set_tab(EmojiSetTab::Search)?;
        let asked = self.session.stickers.emoji.lists.search.request();
        self.drop_request(asked);
        // A new query shows none of the last query's sets.
        self.session.stickers.emoji.lists.search = Default::default();
        self.session.stickers.emoji.search_query = query.trim().to_string();
        let query = self.session.stickers.emoji.search_query.clone();
        self.emoji_set_request(RequestPurpose::SearchEmojiSets, |id| {
            search_emoji_sets(id, &query)
        })
    }

    pub fn more_trending_emoji_packs(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let trending = &self.session.stickers.emoji.lists.trending;
        if !trending.has_more() || trending.is_loading() {
            return Ok(None);
        }
        let offset = trending.next_offset();
        self.ask_trending_emoji_sets(offset)
    }

    pub fn set_emoji_pack_installed(
        &mut self,
        set_id: i64,
        installed: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || set_id <= 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.session.stickers.emoji.mutation.forget_failure();
        let request = self.emoji_set_request(RequestPurpose::ChangeEmojiSet, |id| {
            change_sticker_set(id, set_id, installed, false)
        })?;
        if let Some(request) = request {
            self.session.stickers.emoji.mutation = SetMutation::Running {
                request,
                set_id,
                installed,
            };
        }
        Ok(request)
    }

    pub(crate) fn refresh_emoji_pack_catalog(&mut self) -> Result<(), ConnectSendError> {
        // TDLib sends this update while it loads the list a request asked
        // for, so a dropped in-flight request is sent again; a cached list
        // (the composer panel's) is refreshed too.
        let asked = self.session.stickers.emoji.lists.installed.request();
        let was_asking = asked.is_some();
        self.drop_request(asked);
        self.session.stickers.emoji.lists.installed.cancel();
        let installed_wanted = was_asking
            || !self.session.stickers.emoji.lists.installed.is_idle()
            || self.session.stickers.emoji.open;
        let lists = &mut self.session.stickers.emoji.lists;
        let asked = [lists.search.request(), lists.trending.request()];
        lists.search.cancel();
        lists.trending.cancel();
        for request in asked {
            self.drop_request(request);
        }
        if !self.chats_path_active() {
            return Ok(());
        }
        if installed_wanted {
            self.emoji_set_request(
                RequestPurpose::GetInstalledEmojiSets,
                get_installed_emoji_sets,
            )?;
        }
        if !self.session.stickers.emoji.open {
            return Ok(());
        }
        match self.session.stickers.emoji.tab {
            EmojiSetTab::Search => {
                let query = self.session.stickers.emoji.search_query.clone();
                self.search_emoji_packs(&query)?;
            }
            EmojiSetTab::Trending => {
                self.select_emoji_set_tab(EmojiSetTab::Trending)?;
            }
            EmojiSetTab::Installed => {}
        }
        Ok(())
    }

    /// Suggest-animated-emoji: refresh the composer's animated emoji
    /// suggestion for the current composer text. No trailing emoji
    /// clears the suggestion; an unchanged emoji is not re-requested;
    /// a stale in-flight `GetAnimatedEmoji` is dropped before the new
    /// one goes out, so a late answer can never land under a newer
    /// emoji. Returns the issued `RequestId` when a `getAnimatedEmoji`
    /// went out. The UI calls this on composer text change.
    pub fn update_animated_emoji_suggestion(
        &mut self,
        text: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(emoji) = suggest_emoji_for(text) else {
            let asked = self.session.stickers.emoji.animated.request();
            self.drop_request(asked);
            self.session.stickers.emoji.animated = crate::emoji::AnimatedSuggestion::Idle;
            return Ok(None);
        };
        if self.session.stickers.emoji.animated.emoji_for() == Some(emoji) {
            return Ok(None);
        }
        let asked = self.session.stickers.emoji.animated.request();
        self.drop_request(asked);
        let extra = self.session.request(RequestPurpose::GetAnimatedEmoji, None);
        match self.sender.send_json(&get_animated_emoji(extra, emoji)) {
            Ok(()) => {
                self.session.stickers.emoji.animated = crate::emoji::AnimatedSuggestion::Asking {
                    emoji: emoji.to_string(),
                    request: extra,
                };
                Ok(Some(extra))
            }
            Err(err) => {
                self.session.requests.take(extra);
                self.session.stickers.emoji.animated = crate::emoji::AnimatedSuggestion::Idle;
                Err(err)
            }
        }
    }
}
