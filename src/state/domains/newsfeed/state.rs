//! The Newsfeed's share of `Session`: whether the account may use it, the
//! chronological feeds by chat folder, the recommended lists and their
//! search, the interest categories, the feed's sponsored messages and the
//! channels being hidden from or shown in the chat lists.
use crate::ids::RequestId;
use crate::state::fetch::Fetch;
use crate::state::held::Holds;
use crate::telegram::envelope::{
    ChatJoinResult, NewsfeedInterestCategories, NewsfeedPosition, NewsfeedRecommendation,
    NewsfeedRecommendations, OptionValue, ParsedMessage, ReportSponsoredResult, SponsoredMessage,
};
use std::collections::{HashMap, HashSet, VecDeque};

/// What TDLib says about the account and the Newsfeed: the options
/// `is_newsfeed_available` and `need_premium_for_newsfeed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NewsfeedAvailability {
    pub available: bool,
    pub need_premium: bool,
}

impl NewsfeedAvailability {
    /// Whether the Newsfeed methods may be called by an account that is
    /// (`is_premium`) or is not a Premium subscriber.
    pub fn usable(self, is_premium: bool) -> bool {
        self.available && (!self.need_premium || is_premium)
    }

    pub(crate) fn apply_option(&mut self, name: &str, value: &OptionValue) {
        // A removed option (`optionValueEmpty`) is false.
        let on = matches!(value, OptionValue::Boolean(true));
        match name {
            "is_newsfeed_available" => self.available = on,
            "need_premium_for_newsfeed" => self.need_premium = on,
            _ => {}
        }
    }
}

/// One end of a chronological feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeedEdge {
    /// More messages may lie past this end.
    #[default]
    More,
    /// The last page past this end came back with nothing new.
    End,
}

/// Where a chronological feed can still page to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FeedCursor {
    pub older: FeedEdge,
    pub newer: FeedEdge,
}

/// One chronological feed (`getNewsfeed`) of a chat folder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChannelFeed {
    /// Newest first, one entry per message.
    pub items: Vec<ParsedMessage>,
    /// The page in flight, the ends reached, or the last page's error.
    pub page: Fetch<FeedCursor>,
}

impl ChannelFeed {
    /// The newest message held.
    pub fn newest_position(&self) -> Option<NewsfeedPosition> {
        self.items.first().map(NewsfeedPosition::of_message)
    }

    /// The oldest message held.
    pub fn oldest_position(&self) -> Option<NewsfeedPosition> {
        self.items.last().map(NewsfeedPosition::of_message)
    }

    /// The ends this feed reached, from the last answer held.
    pub fn cursor(&self) -> FeedCursor {
        self.page.data().copied().unwrap_or_default()
    }

    /// Merges a page into the list (replacing it for a first page); the
    /// number of messages it added.
    pub(crate) fn merge(&mut self, replace: bool, messages: Vec<ParsedMessage>) -> usize {
        if replace {
            self.items.clear();
        }
        let before = self.items.len();
        for message in messages {
            let known = self
                .items
                .iter()
                .any(|held| held.chat_id == message.chat_id && held.id == message.id);
            if !known {
                self.items.push(message);
            }
        }
        self.items.sort_by(|a, b| {
            NewsfeedPosition::of_message(b)
                .order()
                .cmp(&NewsfeedPosition::of_message(a).order())
        });
        self.items.len().saturating_sub(before)
    }
}

/// The search of the recommended feed (`searchRecommendedNewsfeed`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RecommendedSearch {
    #[default]
    Inactive,
    Loading {
        query: String,
        request: RequestId,
    },
    Ready {
        query: String,
        results: NewsfeedRecommendations,
    },
    Failed {
        query: String,
        error: String,
    },
}

impl RecommendedSearch {
    /// The query searched or being searched.
    pub fn query(&self) -> Option<&str> {
        match self {
            Self::Inactive => None,
            Self::Loading { query, .. }
            | Self::Ready { query, .. }
            | Self::Failed { query, .. } => Some(query),
        }
    }
}

/// Saving the chosen interest categories (`setNewsfeedInterestCategories`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum InterestSave {
    #[default]
    Idle,
    /// `category_ids` went out as `request`; they become the selection on
    /// its `ok`.
    Saving {
        request: RequestId,
        category_ids: Vec<i32>,
    },
    /// The last save was refused; the selection stays what it was.
    Failed(String),
}

/// The sponsored messages TDLib gave for one feed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewsfeedAds {
    pub messages: Vec<SponsoredMessage>,
    pub messages_before_first: i32,
    pub messages_between: i32,
}

/// The sponsored messages of one feed (`getNewsfeedSponsoredMessages`).
/// TDLib: once all were shown, ask again; after an empty answer, never ask
/// again until the Newsfeed is reopened ([`NewsfeedState::reopen`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NewsfeedSponsored {
    #[default]
    Idle,
    Loading {
        request: RequestId,
    },
    Ready(NewsfeedAds),
    /// The last answer was empty: no more asks until the feed reopens.
    Exhausted,
    Failed(String),
}

impl NewsfeedSponsored {
    /// Whether a `getNewsfeedSponsoredMessages` may go out.
    pub fn may_fetch(&self) -> bool {
        matches!(self, Self::Idle | Self::Ready(_) | Self::Failed(_))
    }

    /// The ads held.
    pub fn ads(&self) -> Option<&NewsfeedAds> {
        match self {
            Self::Ready(ads) => Some(ads),
            _ => None,
        }
    }
}

/// A finished request whose end the UI tells the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewsfeedOutcome {
    /// `toggleChatIsHiddenFromChatLists` answered.
    HiddenToggled {
        chat_id: i64,
        is_hidden: bool,
        result: ChatJoinResult,
    },
    HiddenToggleFailed {
        chat_id: i64,
        is_hidden: bool,
        reason: String,
    },
}

pub struct NewsfeedState {
    pub availability: NewsfeedAvailability,
    /// The chronological feeds by chat folder id; 0 is every joined
    /// channel.
    pub feeds: HashMap<i32, ChannelFeed>,
    /// `updateNewsfeedReadPosition` by chat folder id.
    pub read_positions: HashMap<i32, NewsfeedPosition>,
    /// `readNewsfeed` requests out, with the folder and position sent.
    pub reads: Holds<(i32, NewsfeedPosition)>,
    /// The recommended ("For You") lists, in the order they were fetched.
    pub recommended: Fetch<Vec<NewsfeedRecommendations>>,
    pub search: RecommendedSearch,
    pub interests: Fetch<NewsfeedInterestCategories>,
    pub interest_save: InterestSave,
    /// `setNewsfeedMessageInterest` requests out: chat, message, value.
    pub message_interest: Holds<(i64, i64, bool)>,
    /// For `getNewsfeed` (`for_recommendations: false`).
    pub sponsored_feed: NewsfeedSponsored,
    /// For `getRecommendedNewsfeed` (`for_recommendations: true`).
    pub sponsored_recommended: NewsfeedSponsored,
    /// Sponsored messages reported viewed since the Newsfeed opened.
    pub viewed_ads: HashSet<i64>,
    /// `reportNewsfeedSponsoredMessage` by sponsored message id.
    pub reports: HashMap<i64, Fetch<ReportSponsoredResult>>,
    /// `toggleChatIsHiddenFromChatLists` requests out: chat and asked value.
    pub hidden_toggles: Holds<(i64, bool)>,
    /// Finished requests the UI has not told about yet.
    pub outcomes: VecDeque<NewsfeedOutcome>,
}

impl Default for NewsfeedState {
    fn default() -> Self {
        Self::new()
    }
}

impl NewsfeedState {
    pub(crate) fn new() -> Self {
        Self {
            availability: NewsfeedAvailability::default(),
            feeds: HashMap::new(),
            read_positions: HashMap::new(),
            reads: Holds::default(),
            recommended: Fetch::Idle,
            search: RecommendedSearch::Inactive,
            interests: Fetch::Idle,
            interest_save: InterestSave::Idle,
            message_interest: Holds::default(),
            sponsored_feed: NewsfeedSponsored::Idle,
            sponsored_recommended: NewsfeedSponsored::Idle,
            viewed_ads: HashSet::new(),
            reports: HashMap::new(),
            hidden_toggles: Holds::default(),
            outcomes: VecDeque::new(),
        }
    }

    /// `request` came back or was lost: the held stages let it go.
    pub(crate) fn settle_held(&mut self, request: RequestId) {
        self.reads.settle(request);
        self.message_interest.settle(request);
        self.hidden_toggles.settle(request);
    }

    /// The account signed out: nothing of its Newsfeed stays.
    pub(crate) fn reset(&mut self) {
        *self = Self::new();
    }

    /// The Newsfeed opens again (or its screen went with an account
    /// switch): the sponsored messages are asked afresh, even after an
    /// empty answer, and the search starts over.
    pub fn reopen(&mut self) {
        self.sponsored_feed = NewsfeedSponsored::Idle;
        self.sponsored_recommended = NewsfeedSponsored::Idle;
        self.viewed_ads.clear();
        self.reports.clear();
        self.search = RecommendedSearch::Inactive;
    }

    /// The account comes back on screen: what finished for the screen it
    /// left is not reported on the new one, and the Newsfeed counts as
    /// reopened.
    pub fn forget_screen(&mut self) {
        self.outcomes.clear();
        self.reopen();
    }

    /// The next finished request for the UI to report.
    pub fn take_outcome(&mut self) -> Option<NewsfeedOutcome> {
        self.outcomes.pop_front()
    }

    pub fn feed(&self, chat_folder_id: i32) -> Option<&ChannelFeed> {
        self.feeds.get(&chat_folder_id)
    }

    pub fn sponsored(&self, for_recommendations: bool) -> &NewsfeedSponsored {
        if for_recommendations {
            &self.sponsored_recommended
        } else {
            &self.sponsored_feed
        }
    }

    pub(crate) fn sponsored_mut(&mut self, for_recommendations: bool) -> &mut NewsfeedSponsored {
        if for_recommendations {
            &mut self.sponsored_recommended
        } else {
            &mut self.sponsored_feed
        }
    }

    /// Whether `position` is past what is read in the folder or already
    /// sent to be read: a `readNewsfeed` for it would move the mark.
    pub fn read_moves(&self, chat_folder_id: i32, position: &NewsfeedPosition) -> bool {
        let read = self
            .read_positions
            .get(&chat_folder_id)
            .map(NewsfeedPosition::order);
        let sent = self
            .reads
            .iter()
            .filter(|(_, (folder, _))| *folder == chat_folder_id)
            .map(|(_, (_, sent))| sent.order())
            .max();
        read.max(sent).is_none_or(|mark| position.order() > mark)
    }

    /// Whether `toggleChatIsHiddenFromChatLists` for this chat is out.
    pub fn hidden_toggle_in_flight(&self, chat_id: i64) -> bool {
        self.hidden_toggles.any(|(chat, _)| *chat == chat_id)
    }

    /// Whether `setNewsfeedMessageInterest` for this message is out.
    pub fn message_interest_in_flight(&self, chat_id: i64, message_id: i64) -> bool {
        self.message_interest
            .any(|(chat, message, _)| *chat == chat_id && *message == message_id)
    }

    /// The recommendation that led to a message in the recommended lists
    /// or the search results.
    pub fn recommendation_of(
        &self,
        chat_id: i64,
        message_id: i64,
    ) -> Option<NewsfeedRecommendation> {
        let lists = self.recommended.data().into_iter().flatten();
        let found = match &self.search {
            RecommendedSearch::Ready { results, .. } => Some(results),
            _ => None,
        };
        lists
            .chain(found)
            .find_map(|list| list.recommendation_of(chat_id, message_id))
    }
}
