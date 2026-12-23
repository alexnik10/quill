//! Statistics beyond the chat overview: async and zoomed graphs
//! (`getStatisticalGraph`), message statistics with their public
//! forwards, previews of recent posts, and which page the statistics
//! panel shows (tdesktop `info/statistics/`).
use super::*;
use crate::state::paged::{Page, Paged};
use crate::state::session_reply::{story_thumb_candidates, thumb_candidates};
use crate::telegram::envelope::{
    MessageStatisticsView, ParsedMessage, PublicForwardsView, StatisticalGraph,
};

/// Which page the statistics panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatsPage {
    /// The chat's statistics.
    #[default]
    Overview,
    /// "Message Statistic" for a post of the chat.
    Message(i64),
    /// "Story Statistic" for a story of the chat.
    Story(i32),
}

/// One `getStatisticalGraph` call: the chat, the graph's token and the
/// zoom point (0 for an async graph).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GraphKey {
    pub chat_id: i64,
    pub token: String,
    pub x: i64,
}

/// Fetch state of one `getStatisticalGraph` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphFetch {
    /// `request` is out; only its answer or error moves the graph.
    Loading {
        request: RequestId,
    },
    Loaded(StatisticalGraph),
    Failed(String),
}

/// Fetch state of a `getMessageStatistics` answer. Only the answer or the
/// error of the request it waits for moves it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum MessageStatsFetch {
    /// No request is out: the page was just opened and the driver sends one
    /// (or adopts the one in flight) in the same call.
    #[default]
    Idle,
    /// The request waited for.
    Loading {
        request: RequestId,
    },
    Loaded(MessageStatisticsView),
    Failed(String),
}

impl MessageStatsFetch {
    /// Whether `request` is the one this fetch waits for.
    pub(crate) fn waits_for(&self, request: Option<RequestId>) -> bool {
        matches!((self, request), (Self::Loading { request: waiting }, Some(id)) if *waiting == id)
    }
}

/// The public forwards received so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicForwardsPage {
    pub forwards: Vec<crate::telegram::envelope::PublicForwardView>,
    pub total: i32,
    pub next_offset: String,
}

impl Page for PublicForwardsPage {
    fn next_offset(&self) -> &str {
        &self.next_offset
    }

    fn append(&mut self, later: Self) {
        self.forwards.extend(later.forwards);
        self.total = later.total;
        self.next_offset = later.next_offset;
    }
}

/// Pages of public forwards of one post. The page on its way names its
/// request: only its answer lands here, so a page asked for a post shown
/// before cannot join this post's list, and an empty answer is an answer
/// (not "never asked").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicForwardsList {
    pub list: Paged<PublicForwardsPage>,
}

impl PublicForwardsList {
    pub fn items(&self) -> &[crate::telegram::envelope::PublicForwardView] {
        self.list.data().map_or(&[], |p| p.forwards.as_slice())
    }

    pub fn total(&self) -> i32 {
        self.list.data().map_or(0, |p| p.total)
    }

    pub fn next_offset(&self) -> &str {
        self.list.next_offset()
    }

    /// A page is on its way.
    pub fn loading(&self) -> bool {
        self.list.loading()
    }

    /// The list answered at least once (also with no forwards).
    pub fn loaded(&self) -> bool {
        self.list.data().is_some()
    }

    pub fn error(&self) -> Option<&str> {
        self.list.error()
    }

    /// Whether `request` is the page this list is waiting for.
    pub(crate) fn asked(&self, request: RequestId) -> bool {
        self.list.waits_for(Some(request))
    }

    /// Show `forwards` as the answered list (a fixture, or a test).
    pub fn set(&mut self, forwards: Vec<crate::telegram::envelope::PublicForwardView>, total: i32) {
        self.list = Paged::Ready(PublicForwardsPage {
            forwards,
            total,
            next_offset: String::new(),
        });
    }
}

/// Statistics and public forwards of one channel post.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageStatsState {
    pub chat_id: i64,
    pub message_id: i64,
    pub statistics: MessageStatsFetch,
    pub forwards: PublicForwardsList,
}

/// What a recent-post row shows of a post that is not in the loaded
/// history: its one-line preview and date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsPostPreview {
    pub text: String,
    pub date: i32,
    pub views: i32,
    pub forwards: i32,
    /// Files to show as the row's thumbnail, best first.
    pub thumbs: Vec<FileId>,
    /// A poll: its message statistics add the votes chart.
    pub is_poll: bool,
}

fn preview(
    content: &crate::telegram::envelope::MessageContent,
    date: i32,
    info: Option<&crate::telegram::envelope::MessageInteractionInfo>,
) -> StatsPostPreview {
    StatsPostPreview {
        text: content.preview(),
        date,
        views: info.map_or(0, |i| i.view_count),
        forwards: info.map_or(0, |i| i.forward_count),
        thumbs: thumb_candidates(content),
        is_poll: matches!(content, crate::telegram::envelope::MessageContent::Poll(_)),
    }
}

/// One recent post's `getMessage`: asked once, answered by its request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostFetch {
    Loading {
        request: RequestId,
    },
    Ready(StatsPostPreview),
    /// Fetched and gone (TDLib's not-found): the row is skipped for good.
    Missing,
    /// The send was refused, or the fetch failed for another reason: the
    /// row is skipped until `StatsState::reset` (the panel opens) lets it
    /// ask again.
    Failed,
}

/// tdesktop shows ten recent posts first and thirty more per "Show more".
pub const RECENT_POSTS_FIRST: usize = 10;
pub const RECENT_POSTS_PAGE: usize = 30;

/// The statistics panel's state beyond `GroupsState::chat_statistics`.
#[derive(Debug, Default)]
pub struct StatsState {
    /// The page the panel shows, keyed by chat.
    pages: HashMap<i64, StatsPage>,
    pub graphs: HashMap<GraphKey, GraphFetch>,
    /// Graphs zoomed into one day: graph token → the zoom point.
    pub zoomed: HashMap<String, i64>,
    /// The post whose statistics are open (one at a time).
    pub message: Option<MessageStatsState>,
    /// Fetched previews of recent posts, keyed by (chat id, message id).
    pub posts: HashMap<(i64, i64), PostFetch>,
    /// How many recent posts are listed, keyed by chat.
    pub recent_shown: HashMap<i64, usize>,
}

impl StatsState {
    pub fn page(&self, chat_id: i64) -> StatsPage {
        self.pages.get(&chat_id).copied().unwrap_or_default()
    }

    pub fn set_page(&mut self, chat_id: i64, page: StatsPage) {
        if page == StatsPage::Overview {
            self.pages.remove(&chat_id);
        } else {
            self.pages.insert(chat_id, page);
        }
    }

    /// The panel was opened afresh: it starts on the overview with the
    /// first page of recent posts and no zoomed graph.
    pub fn reset(&mut self, chat_id: i64) {
        self.pages.remove(&chat_id);
        self.recent_shown.remove(&chat_id);
        self.zoomed.clear();
        // A failed post fetch is asked again when the panel opens.
        self.posts
            .retain(|(chat, _), post| *chat != chat_id || *post != PostFetch::Failed);
    }

    /// How many recent posts the overview lists.
    pub fn recent_posts_shown(&self, chat_id: i64, total: usize) -> usize {
        self.recent_shown
            .get(&chat_id)
            .copied()
            .unwrap_or(RECENT_POSTS_FIRST)
            .min(total)
    }

    /// "Show more": thirty more recent posts.
    pub fn show_more_recent_posts(&mut self, chat_id: i64, total: usize) {
        let shown = self.recent_posts_shown(chat_id, total);
        self.recent_shown
            .insert(chat_id, (shown + RECENT_POSTS_PAGE).min(total));
    }

    pub fn graph(&self, chat_id: i64, token: &str, x: i64) -> Option<&GraphFetch> {
        self.graphs.get(&GraphKey {
            chat_id,
            token: token.to_string(),
            x,
        })
    }

    /// Record a sent `getStatisticalGraph`.
    pub(crate) fn graph_requested(&mut self, extra: RequestId, key: GraphKey) {
        self.graphs
            .insert(key, GraphFetch::Loading { request: extra });
    }

    /// The graph `request` is loading, if a later request has not replaced it.
    fn graph_loading(&mut self, request: RequestId) -> Option<&mut GraphFetch> {
        self.graphs.values_mut().find(
            |fetch| matches!(fetch, GraphFetch::Loading { request: asked } if *asked == request),
        )
    }

    /// A request that could not be sent: the graph shows the failure with
    /// Retry instead of being asked for again by the next render.
    pub(crate) fn graph_unsent(&mut self, extra: RequestId, message: String) {
        self.fail_graph(extra, message);
    }

    pub(crate) fn accept_graph(&mut self, extra: RequestId, graph: StatisticalGraph) {
        if let Some(fetch) = self.graph_loading(extra) {
            *fetch = GraphFetch::Loaded(graph);
        }
    }

    pub(crate) fn fail_graph(&mut self, extra: RequestId, message: String) {
        if let Some(fetch) = self.graph_loading(extra) {
            *fetch = GraphFetch::Failed(message);
        }
    }

    /// Start tracking a post's statistics; the same post keeps what it
    /// has.
    pub fn begin_message(&mut self, chat_id: i64, message_id: i64) {
        let same = self
            .message
            .as_ref()
            .is_some_and(|m| m.chat_id == chat_id && m.message_id == message_id);
        if !same {
            self.message = Some(MessageStatsState {
                chat_id,
                message_id,
                ..Default::default()
            });
        }
    }

    pub fn message_for(&self, chat_id: i64, message_id: i64) -> Option<&MessageStatsState> {
        self.message
            .as_ref()
            .filter(|m| m.chat_id == chat_id && m.message_id == message_id)
    }

    fn message_mut(&mut self, chat_id: i64, message_id: i64) -> Option<&mut MessageStatsState> {
        self.message
            .as_mut()
            .filter(|m| m.chat_id == chat_id && m.message_id == message_id)
    }

    pub(crate) fn forwards_requested(
        &mut self,
        chat_id: i64,
        message_id: i64,
        request: RequestId,
        append: bool,
    ) {
        if let Some(state) = self.message_mut(chat_id, message_id) {
            state.forwards.list.begin(request, append);
        }
    }

    /// The page's send was refused: the list ends in the error the page
    /// draws with a Retry, not in a blank section.
    pub(crate) fn forwards_send_failed(&mut self, chat_id: i64, message_id: i64, error: String) {
        if let Some(state) = self.message_mut(chat_id, message_id) {
            state.forwards.list.send_failed(error);
        }
    }

    /// A `messageStatistics` answer of `pending`, when it is one of ours.
    pub(crate) fn accept_message_statistics_for(
        &mut self,
        pending: Option<&PendingRequest>,
        statistics: MessageStatisticsView,
    ) {
        if let Some(RequestPurpose::Groups(GroupsPurpose::GetMessageStatistics {
            chat_id,
            message_id,
        })) = pending.map(|p| p.purpose)
        {
            self.accept_message_statistics(chat_id, message_id, pending.map(|p| p.id), statistics);
        }
    }

    pub(crate) fn accept_message_statistics(
        &mut self,
        chat_id: i64,
        message_id: i64,
        request: Option<RequestId>,
        statistics: MessageStatisticsView,
    ) {
        if let Some(state) = self.message_mut(chat_id, message_id)
            && state.statistics.waits_for(request)
        {
            state.statistics = MessageStatsFetch::Loaded(statistics);
        }
    }

    pub(crate) fn accept_message_forwards(
        &mut self,
        chat_id: i64,
        message_id: i64,
        request: RequestId,
        view: PublicForwardsView,
    ) {
        if let Some(state) = self.message_mut(chat_id, message_id)
            && state.forwards.asked(request)
        {
            state.forwards.list.answer(
                request,
                PublicForwardsPage {
                    forwards: view.forwards,
                    total: view.total_count,
                    next_offset: view.next_offset,
                },
            );
        }
    }

    pub(crate) fn fail_message_statistics(
        &mut self,
        chat_id: i64,
        message_id: i64,
        request: Option<RequestId>,
        error: String,
    ) {
        if let Some(state) = self.message_mut(chat_id, message_id)
            && state.statistics.waits_for(request)
        {
            state.statistics = MessageStatsFetch::Failed(error);
        }
    }

    /// The statistics request went out under `request`.
    pub(crate) fn message_statistics_requested(
        &mut self,
        chat_id: i64,
        message_id: i64,
        request: RequestId,
    ) {
        if let Some(state) = self.message_mut(chat_id, message_id) {
            state.statistics = MessageStatsFetch::Loading { request };
        }
    }

    pub(crate) fn fail_message_forwards(
        &mut self,
        chat_id: i64,
        message_id: i64,
        request: RequestId,
        error: String,
    ) {
        if let Some(state) = self.message_mut(chat_id, message_id)
            && state.forwards.asked(request)
        {
            state.forwards.list.fail(Some(request), error);
        }
    }

    /// Record a sent `getMessage` for a recent post's row.
    pub(crate) fn post_requested(&mut self, chat_id: i64, message_id: i64, request: RequestId) {
        self.posts
            .insert((chat_id, message_id), PostFetch::Loading { request });
    }

    /// Whether `request` is the one this post's row waits for.
    fn post_awaits(&self, chat_id: i64, message_id: i64, request: RequestId) -> bool {
        matches!(
            self.posts.get(&(chat_id, message_id)),
            Some(PostFetch::Loading { request: asked }) if *asked == request
        )
    }

    pub(crate) fn accept_post(
        &mut self,
        chat_id: i64,
        message_id: i64,
        request: RequestId,
        message: &ParsedMessage,
    ) {
        if self.post_awaits(chat_id, message_id, request) {
            self.posts.insert(
                (chat_id, message_id),
                PostFetch::Ready(preview(
                    &message.content,
                    message.date,
                    message.interaction_info.as_ref(),
                )),
            );
        }
    }

    /// A post that could not be fetched (deleted): its row is skipped.
    pub(crate) fn post_missing(&mut self, chat_id: i64, message_id: i64, request: RequestId) {
        if self.post_awaits(chat_id, message_id, request) {
            self.posts.insert((chat_id, message_id), PostFetch::Missing);
        }
    }

    /// A `getMessage` that could not be sent, or that failed for a reason
    /// other than not-found: the row is skipped until the panel opens again.
    pub(crate) fn post_unsent(&mut self, chat_id: i64, message_id: i64, request: RequestId) {
        if self.post_awaits(chat_id, message_id, request) {
            self.posts.insert((chat_id, message_id), PostFetch::Failed);
        }
    }
}

/// What is known about a post a statistics row shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostLookup {
    Ready(StatsPostPreview),
    /// Fetched and gone (deleted): the row is skipped.
    Missing,
    /// Asked, no answer yet: the row waits for this request.
    Loading(RequestId),
    /// Never asked: fetch it.
    Unknown,
}

impl Session {
    /// A post's preview: from the loaded history when it is there, else
    /// from a `getMessage` fetched for the statistics.
    pub fn stats_post(&self, chat_id: i64, message_id: i64) -> PostLookup {
        if let Some(message) = self
            .histories
            .get(&chat_id)
            .and_then(|history| history.messages.get(&message_id))
        {
            return PostLookup::Ready(preview(
                &message.content,
                message.date,
                message.interaction_info.as_ref(),
            ));
        }
        match self.groups.stats.posts.get(&(chat_id, message_id)) {
            Some(PostFetch::Ready(preview)) => PostLookup::Ready(preview.clone()),
            Some(PostFetch::Missing | PostFetch::Failed) => PostLookup::Missing,
            Some(PostFetch::Loading { request }) => PostLookup::Loading(*request),
            None => PostLookup::Unknown,
        }
    }

    /// Open (or close) the info panel. The statistics panel opens on the
    /// chat overview.
    pub fn set_open_info_panel(&mut self, target: Option<InfoPanelTarget>) {
        if let Some(InfoPanelTarget::Statistics(chat_id)) = target {
            self.groups.stats.reset(chat_id);
        }
        // A join box parked for the recipients came from that bot's
        // profile: once the profile is gone it must not open, unasked.
        let earn = &mut self.payments.earn;
        if self.users_state.open_info_panel != target {
            // A program being resolved belongs to the page it was asked on.
            earn.resolve = crate::earn::Resolve::Idle;
        }
        if earn
            .recipients
            .parked()
            .is_some_and(|join| target != Some(InfoPanelTarget::User(join.bot_user_id)))
        {
            earn.recipients.drop_parked();
        }
        // A panel opened again starts with the view's topic.
        self.users_state.panel_scope = Default::default();
        self.users_state.panel_subject = None;
        self.users_state.open_info_panel = target;
    }

    /// Thumbnails the open statistics panel shows: its recent posts and
    /// stories, and the post whose page is open.
    pub(crate) fn stats_thumb_file_ids(&self) -> Vec<FileId> {
        use crate::telegram::envelope::{ChatStatistics, ChatStatisticsObject};
        let Some(InfoPanelTarget::Statistics(chat_id)) = self.users_state.open_info_panel else {
            return Vec::new();
        };
        let post = |message_id: i64| match self.stats_post(chat_id, message_id) {
            PostLookup::Ready(post) => post.thumbs,
            _ => Vec::new(),
        };
        let mut ids = Vec::new();
        match self.groups.stats.page(chat_id) {
            StatsPage::Message(message_id) => ids.extend(post(message_id)),
            StatsPage::Story(story_id) => {
                if let Some(story) = self.stories.stories.get(&(chat_id, story_id)) {
                    ids.extend(story_thumb_candidates(story));
                }
            }
            StatsPage::Overview => {
                if let Some(ChatStatisticsFetch::Loaded { stats, .. }) =
                    self.groups.chat_statistics.get(&chat_id)
                    && let ChatStatistics::Channel(channel) = stats.as_ref()
                {
                    let total = channel.recent_interactions.len();
                    let shown = self.groups.stats.recent_posts_shown(chat_id, total);
                    for info in channel.recent_interactions.iter().take(shown) {
                        match info.object {
                            ChatStatisticsObject::Message { message_id } => {
                                // The first file is enough for a 40 px tile.
                                ids.extend(post(message_id).into_iter().take(1));
                            }
                            ChatStatisticsObject::Story { story_id } => {
                                if let Some(story) = self.stories.stories.get(&(chat_id, story_id))
                                {
                                    ids.extend(story_thumb_candidates(story).into_iter().take(1));
                                }
                            }
                        }
                    }
                }
            }
        }
        ids
    }

    /// Open the statistics of `message_id` in `chat_id`'s panel.
    pub fn open_message_stats_page(&mut self, chat_id: i64, message_id: i64) {
        self.groups
            .stats
            .set_page(chat_id, StatsPage::Message(message_id));
        self.groups.stats.begin_message(chat_id, message_id);
    }
}
