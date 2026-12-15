//! Connect driver: TDLib 1.8.72 Newsfeed methods (chronological channel feeds
//! by chat folder, recommended "For You" feed and search, interest categories,
//! message interest, feed events, sponsored messages) and hiding channels from
//! the chat lists.
use super::*;
use crate::ids::RequestId;
use crate::state::fetch::Fetch;
use crate::state::{
    FeedEdge, FeedPage, InterestSave, NewsfeedPurpose, NewsfeedSponsored, RecommendedSearch,
    RequestPurpose,
};
use crate::telegram::envelope::NewsfeedPosition;
use crate::telegram::requests::{
    NEWSFEED_PAGE_MAX, NewsfeedEvent, RECOMMENDED_NEWSFEED_MAX, click_newsfeed_sponsored_message,
    get_newsfeed, get_newsfeed_interest_categories, get_newsfeed_sponsored_messages,
    get_recommended_newsfeed, read_newsfeed, report_newsfeed_sponsored_message,
    search_recommended_newsfeed, send_newsfeed_event, set_newsfeed_interest_categories,
    set_newsfeed_message_interest, toggle_chat_is_hidden_from_chat_lists,
    view_newsfeed_sponsored_message,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// `getNewsfeed`: loads one page of a chronological channel feed for
    /// `chat_folder_id` (`0` = all joined channels). Requires
    /// `is_newsfeed_available` (and Premium when `need_premium_for_newsfeed`).
    pub fn fetch_newsfeed(
        &mut self,
        chat_folder_id: i32,
        page: FeedPage,
        limit: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.newsfeed_available() {
            return Ok(None);
        }
        let limit = limit.clamp(1, NEWSFEED_PAGE_MAX);
        let (from_position, from_read_position, offset) = {
            let feed = self
                .session
                .newsfeed
                .feeds
                .entry(chat_folder_id)
                .or_default();
            if feed.page.is_loading() {
                return Ok(None);
            }
            match page {
                FeedPage::Newest => (None, false, 0),
                FeedPage::FromRead => (None, true, 0),
                FeedPage::Older => {
                    if feed.cursor().older == FeedEdge::End {
                        return Ok(None);
                    }
                    let Some(oldest) = feed.oldest_position() else {
                        return Ok(None);
                    };
                    (Some(oldest), false, 0)
                }
                FeedPage::Newer => {
                    if feed.cursor().newer == FeedEdge::End {
                        return Ok(None);
                    }
                    let Some(newest) = feed.newest_position() else {
                        return Ok(None);
                    };
                    let neg = -(limit.min(NEWSFEED_PAGE_MAX - 1));
                    (Some(newest), false, neg)
                }
            }
        };
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::GetFeed {
            chat_folder_id,
            page,
        });
        let extra = self.session.request(purpose, None);
        let json = get_newsfeed(
            extra,
            chat_folder_id,
            from_position.as_ref(),
            from_read_position,
            offset,
            limit,
        );
        self.session
            .newsfeed
            .feeds
            .entry(chat_folder_id)
            .or_default()
            .page
            .begin_with(extra);
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                if let Some(feed) = self.session.newsfeed.feeds.get_mut(&chat_folder_id) {
                    let stale = feed.page.take_data();
                    feed.page = stale.map_or(Fetch::Idle, Fetch::Ready);
                }
                Err(err)
            }
        }
    }

    /// `readNewsfeed`: advances the read mark of `chat_folder_id` when
    /// `position` moves past what is already read or in flight.
    pub fn read_newsfeed(
        &mut self,
        chat_folder_id: i32,
        position: NewsfeedPosition,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.newsfeed.read_moves(chat_folder_id, &position) {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::Read { chat_folder_id });
        let extra = self.session.request(purpose, None);
        let json = read_newsfeed(extra, chat_folder_id, &position);
        let sent = self.send_json_request(extra, &json)?;
        self.session
            .newsfeed
            .reads
            .begin(sent, (chat_folder_id, position));
        Ok(Some(sent))
    }

    /// `getRecommendedNewsfeed`: loads recommended ("For You") items.
    /// `append` appends to existing lists; otherwise replaces them.
    pub fn fetch_recommended_newsfeed(
        &mut self,
        limit: i32,
        refresh: bool,
        append: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.newsfeed_available() {
            return Ok(None);
        }
        if self.session.newsfeed.recommended.is_loading() {
            return Ok(None);
        }
        let limit = limit.clamp(1, RECOMMENDED_NEWSFEED_MAX);
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::GetRecommended { refresh, append });
        let extra = self.session.request(purpose, None);
        let json = get_recommended_newsfeed(extra, limit, refresh);
        self.session.newsfeed.recommended.begin_with(extra);
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                let stale = self.session.newsfeed.recommended.take_data();
                self.session.newsfeed.recommended = stale.map_or(Fetch::Idle, Fetch::Ready);
                Err(err)
            }
        }
    }

    /// `searchRecommendedNewsfeed`: searches recommended messages for a
    /// non-empty query; an empty query clears the search to `Inactive`.
    pub fn search_recommended_newsfeed(
        &mut self,
        query: &str,
        limit: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.newsfeed_available() {
            return Ok(None);
        }
        let trimmed = query.trim();
        if trimmed.is_empty() {
            self.session.newsfeed.search = RecommendedSearch::Inactive;
            return Ok(None);
        }
        let limit = limit.clamp(1, RECOMMENDED_NEWSFEED_MAX);
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::SearchRecommended);
        let extra = self.session.request(purpose, None);
        let json = search_recommended_newsfeed(extra, trimmed, limit);
        let prev = std::mem::replace(
            &mut self.session.newsfeed.search,
            RecommendedSearch::Loading {
                query: trimmed.to_string(),
                request: extra,
            },
        );
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                self.session.newsfeed.search = prev;
                Err(err)
            }
        }
    }

    /// `getNewsfeedInterestCategories`: loads the available interest
    /// categories and the user's current selection.
    pub fn fetch_newsfeed_interest_categories(
        &mut self,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.newsfeed.interests.is_loading() {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::GetInterestCategories);
        let extra = self.session.request(purpose, None);
        let json = get_newsfeed_interest_categories(extra);
        self.session.newsfeed.interests.begin_with(extra);
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                let stale = self.session.newsfeed.interests.take_data();
                self.session.newsfeed.interests = stale.map_or(Fetch::Idle, Fetch::Ready);
                Err(err)
            }
        }
    }

    /// `setNewsfeedInterestCategories`: saves the chosen category ids.
    pub fn set_newsfeed_interest_categories(
        &mut self,
        category_ids: Vec<i32>,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::SetInterestCategories);
        let extra = self.session.request(purpose, None);
        let json = set_newsfeed_interest_categories(extra, &category_ids);
        let prev = std::mem::replace(
            &mut self.session.newsfeed.interest_save,
            InterestSave::Saving {
                request: extra,
                category_ids,
            },
        );
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                self.session.newsfeed.interest_save = prev;
                Err(err)
            }
        }
    }

    /// `setNewsfeedMessageInterest`: marks a recommended message as
    /// interesting or not interesting. One request per message at a time.
    pub fn set_newsfeed_message_interest(
        &mut self,
        chat_id: i64,
        message_id: i64,
        is_interesting: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .newsfeed
            .message_interest_in_flight(chat_id, message_id)
        {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::SetMessageInterest {
            chat_id,
            message_id,
            is_interesting,
        });
        let extra = self.session.request(purpose, None);
        let json = set_newsfeed_message_interest(extra, chat_id, message_id, is_interesting);
        let sent = self.send_json_request(extra, &json)?;
        self.session
            .newsfeed
            .message_interest
            .begin(sent, (chat_id, message_id, is_interesting));
        Ok(Some(sent))
    }

    /// `sendNewsfeedEvent`: reports a client-side action on a feed message
    /// or chat.
    pub fn send_newsfeed_event(
        &mut self,
        event: &NewsfeedEvent,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::SendEvent);
        let extra = self.session.request(purpose, None);
        let json = send_newsfeed_event(extra, event);
        let sent = self.send_json_request(extra, &json)?;
        Ok(Some(sent))
    }

    /// `getNewsfeedSponsoredMessages`: loads sponsored messages for either
    /// the chronological (`false`) or recommended (`true`) feed. Honors
    /// TDLib's empty-exhausted rule: once an empty answer arrives, no further
    /// fetch goes out until [`NewsfeedState::reopen`].
    pub fn fetch_newsfeed_sponsored_messages(
        &mut self,
        for_recommendations: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self
            .session
            .newsfeed
            .sponsored(for_recommendations)
            .may_fetch()
        {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::GetSponsored {
            for_recommendations,
        });
        let extra = self.session.request(purpose, None);
        let json = get_newsfeed_sponsored_messages(extra, for_recommendations);
        let prev = std::mem::replace(
            self.session.newsfeed.sponsored_mut(for_recommendations),
            NewsfeedSponsored::Loading { request: extra },
        );
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                *self.session.newsfeed.sponsored_mut(for_recommendations) = prev;
                Err(err)
            }
        }
    }

    /// `viewNewsfeedSponsoredMessage`: reports one sponsored message view
    /// once per Newsfeed session; a failed request unmarks it so the next
    /// display retries.
    pub fn view_newsfeed_sponsored_message(
        &mut self,
        message_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.newsfeed.viewed_ads.insert(message_id) {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::ViewSponsored { message_id });
        let extra = self.session.request(purpose, None);
        let json = view_newsfeed_sponsored_message(extra, message_id);
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                self.session.newsfeed.viewed_ads.remove(&message_id);
                Err(err)
            }
        }
    }

    /// `clickNewsfeedSponsoredMessage`: reports a click on a sponsored
    /// message in the Newsfeed.
    pub fn click_newsfeed_sponsored_message(
        &mut self,
        message_id: i64,
        is_media_click: bool,
        from_fullscreen: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::ClickSponsored { message_id });
        let extra = self.session.request(purpose, None);
        let json =
            click_newsfeed_sponsored_message(extra, message_id, is_media_click, from_fullscreen);
        let sent = self.send_json_request(extra, &json)?;
        Ok(Some(sent))
    }

    /// `reportNewsfeedSponsoredMessage`: reports a sponsored message to
    /// moderators (`option_id` empty for the initial request, or a base64
    /// option id from `ReportSponsoredResult::OptionRequired`).
    pub fn report_newsfeed_sponsored_message(
        &mut self,
        message_id: i64,
        option_id: &str,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .newsfeed
            .reports
            .get(&message_id)
            .is_some_and(Fetch::is_loading)
        {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::ReportSponsored { message_id });
        let extra = self.session.request(purpose, None);
        let json = report_newsfeed_sponsored_message(extra, message_id, option_id);
        self.session
            .newsfeed
            .reports
            .entry(message_id)
            .or_default()
            .begin_with(extra);
        match self.send_json_request(extra, &json) {
            Ok(extra) => Ok(Some(extra)),
            Err(err) => {
                if let Some(report) = self.session.newsfeed.reports.get_mut(&message_id) {
                    let stale = report.take_data();
                    *report = stale.map_or(Fetch::Idle, Fetch::Ready);
                }
                Err(err)
            }
        }
    }

    /// `toggleChatIsHiddenFromChatLists`: hides a channel from chat lists
    /// (showing its messages only in the Newsfeed) or shows it again.
    /// Requires `is_newsfeed_available` (and Premium when
    /// `need_premium_for_newsfeed`).
    pub fn toggle_chat_is_hidden_from_chat_lists(
        &mut self,
        chat_id: i64,
        is_hidden_from_chat_lists: bool,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.newsfeed_available() {
            return Ok(None);
        }
        if self.session.newsfeed.hidden_toggle_in_flight(chat_id) {
            return Ok(None);
        }
        let purpose = RequestPurpose::Newsfeed(NewsfeedPurpose::ToggleHiddenFromChatLists {
            chat_id,
            is_hidden: is_hidden_from_chat_lists,
        });
        let extra = self.session.request(purpose, None);
        let json = toggle_chat_is_hidden_from_chat_lists(extra, chat_id, is_hidden_from_chat_lists);
        let sent = self.send_json_request(extra, &json)?;
        self.session
            .newsfeed
            .hidden_toggles
            .begin(sent, (chat_id, is_hidden_from_chat_lists));
        Ok(Some(sent))
    }
}
