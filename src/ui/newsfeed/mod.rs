//! TDLib 1.8.72 Newsfeed UI: "For You" recommended feed, chronological
//! "Channels" feed with chat-folder filter pills, inline search, interest
//! categories picker, sponsored message interleaving, and view metrics.
#![deny(clippy::indexing_slicing)]

mod card;
#[cfg(feature = "demo-capture")]
mod demo;
mod events;
mod interests;
mod media;
mod return_nav;
mod sidebar;
mod sponsored;
mod transition;
mod view;

mod rtl_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod ux_polish_tests;

use super::app::QuillApp;
use super::newsfeed_state::{
    CompactInterestsDrawer, InlineInterestsCard, NewsfeedReportSheet, NewsfeedScreen, NewsfeedTab,
    PendingNewsfeedScroll, ViewModeTransition,
};
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::{ChatId, FileId};
use quill::lang::{keys, tr};
use quill::settings::NewsfeedViewMode;
use quill::state::{FeedPage, NewsfeedOutcome, RecommendedSearch};
use quill::telegram::envelope::ChatKind;
use transition::newsfeed_animations_enabled;

const DEFAULT_RECOMMENDED_LIMIT: i32 = 30;
const DEFAULT_CHANNEL_PAGE_LIMIT: i32 = 30;
const NEWSFEED_MEDIA_DOWNLOAD_PRIORITY: i32 = 8;

impl QuillApp {
    /// Opens the Newsfeed pane on the last/default tab and ensures initial data
    /// (feed, sponsored messages, interest categories) is fetched when usable.
    pub(in crate::ui) fn open_newsfeed(&mut self, cx: &mut Context<Self>) {
        if !self.newsfeed_tab_visible() {
            return;
        }
        let tab = match self.newsfeed.screen {
            NewsfeedScreen::Open { tab } => tab,
            NewsfeedScreen::Closed => {
                if let Some(live) = self.live.as_mut() {
                    live.driver.session.newsfeed.reopen();
                } else if let Some(session) = self.demo_session.as_mut() {
                    session.newsfeed.reopen();
                }
                NewsfeedTab::ForYou
            }
        };
        self.chat_ui.newsfeed_return = None;
        self.newsfeed.screen = NewsfeedScreen::Open { tab };
        self.ensure_newsfeed_loaded(tab);
        self.notify_sidebar(cx);
        cx.notify();
    }

    /// Leaves the Newsfeed view cleanly, flushing view metrics and resetting
    /// transient UI state.
    pub(in crate::ui) fn close_newsfeed_view(&mut self, cx: &mut Context<Self>) {
        if !self.newsfeed.is_open() {
            return;
        }
        self.flush_newsfeed_view_metrics();
        self.newsfeed.screen = NewsfeedScreen::Closed;
        self.newsfeed.reset_transient();
        if let Some(live) = self.live.as_mut() {
            live.driver.session.newsfeed.reopen();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.newsfeed.reopen();
        }
        self.notify_sidebar(cx);
        cx.notify();
    }

    /// Returns the persisted Newsfeed display density (`Collapsed` or `Expanded`).
    pub(super) fn newsfeed_view_mode(&self) -> NewsfeedViewMode {
        self.chat_prefs.newsfeed_view_mode
    }

    /// Toggles the persisted Newsfeed display density between `Collapsed` and
    /// `Expanded`, smoothly animating when motion is allowed and preserving
    /// the top visible post anchor across height changes.
    pub(super) fn toggle_newsfeed_view_mode(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let current = self.chat_prefs.newsfeed_view_mode;
        let next = current.toggled();
        let animate = newsfeed_animations_enabled(cx);
        let from_heights = self.newsfeed.card_metrics.snapshot_outer_heights();
        let (anchor, fallback_offset_y) = self.capture_newsfeed_top_anchor();

        self.set_chat_prefs(cx, |prefs| {
            prefs.newsfeed_view_mode = next;
        });

        if animate {
            self.newsfeed.view_transition = ViewModeTransition::begin(
                current,
                next,
                true,
                now,
                from_heights,
                anchor,
                &self.newsfeed.view_transition,
            );
            self.newsfeed.pending_scroll_restore = None;
            self.request_animation_tick(60, cx);
        } else {
            self.newsfeed.view_transition = ViewModeTransition::Idle;
            self.newsfeed.card_metrics.clear_outer();
            self.newsfeed.pending_scroll_restore = (anchor.is_some() || fallback_offset_y < 0.0)
                .then_some(PendingNewsfeedScroll {
                    anchor,
                    fallback_offset_y: Some(fallback_offset_y),
                    remaining_frames: 2,
                });
            if self.newsfeed.pending_scroll_restore.is_some() {
                self.request_animation_tick(60, cx);
            }
        }
        self.record_newsfeed_activity();
        cx.notify();
    }

    /// Reveals the full text of a long post in Expanded mode until the
    /// Newsfeed closes or `Farewell` runs.
    pub(super) fn expand_newsfeed_post(
        &mut self,
        chat_id: i64,
        message_id: i64,
        cx: &mut Context<Self>,
    ) {
        self.record_newsfeed_activity();
        self.newsfeed.expanded_posts.insert((chat_id, message_id));
        cx.notify();
    }

    /// Dismisses the first-run inline interests discovery card for this session.
    pub(super) fn dismiss_inline_newsfeed_interests(&mut self, cx: &mut Context<Self>) {
        self.newsfeed.inline_interests = InlineInterestsCard::Dismissed;
        cx.notify();
    }

    /// Toggles the narrow-window compact Interests panel (used when the
    /// Navigator sidebar is hidden in one-column layouts).
    pub(super) fn toggle_compact_newsfeed_interests(&mut self, cx: &mut Context<Self>) {
        self.newsfeed.compact_interests = match self.newsfeed.compact_interests {
            CompactInterestsDrawer::Closed => {
                if let Some(live) = self.live.as_mut()
                    && live.driver.session.newsfeed.interests.is_idle()
                {
                    let _ = live.driver.fetch_newsfeed_interest_categories();
                }
                CompactInterestsDrawer::Open
            }
            CompactInterestsDrawer::Open => {
                self.newsfeed.draft_interests = None;
                CompactInterestsDrawer::Closed
            }
        };
        cx.notify();
    }

    /// Queues deduplicated `download_file` requests for visible uncached
    /// Newsfeed media (post photos, album tiles, video thumbnails, and
    /// sponsored media) at medium-low priority.
    pub(super) fn request_newsfeed_media_downloads(&mut self, wanted: &[FileId]) {
        let mut requested = std::mem::take(&mut self.newsfeed.requested_media_downloads);
        match self.live.as_mut() {
            Some(live) => {
                dispatch_newsfeed_downloads(&mut requested, wanted, |file_id| {
                    live.driver
                        .download_file(file_id, NEWSFEED_MEDIA_DOWNLOAD_PRIORITY)
                        .map(|_| ())
                        .map_err(|_| ())
                });
            }
            None => {
                dispatch_newsfeed_downloads(&mut requested, wanted, |_| Ok(()));
            }
        }
        self.newsfeed.requested_media_downloads = requested;
    }

    /// Switches between "For You" and "Channels" inside the Newsfeed view.
    pub(super) fn switch_newsfeed_tab(&mut self, tab: NewsfeedTab, cx: &mut Context<Self>) {
        if self.newsfeed.screen == (NewsfeedScreen::Open { tab }) {
            return;
        }
        self.flush_newsfeed_view_metrics();
        self.newsfeed.view_transition = ViewModeTransition::Idle;
        self.newsfeed.pending_scroll_restore = None;
        self.newsfeed.screen = NewsfeedScreen::Open { tab };
        self.newsfeed.report_sheet = NewsfeedReportSheet::Closed;
        self.newsfeed.scroll.set_offset(point(px(0.), px(0.)));
        self.ensure_newsfeed_loaded(tab);
        self.notify_sidebar(cx);
        cx.notify();
    }

    /// Picks a chat folder filter (`0` = all joined channels) on the Channels tab.
    pub(super) fn select_newsfeed_folder(&mut self, folder_id: i32, cx: &mut Context<Self>) {
        let tab = NewsfeedTab::Channels { folder_id };
        self.flush_newsfeed_view_metrics();
        self.newsfeed.view_transition = ViewModeTransition::Idle;
        self.newsfeed.pending_scroll_restore = None;
        self.newsfeed.screen = NewsfeedScreen::Open { tab };
        self.newsfeed.scroll.set_offset(point(px(0.), px(0.)));
        self.ensure_newsfeed_loaded(tab);
        self.notify_sidebar(cx);
        cx.notify();
    }

    /// Refreshes the currently active Newsfeed tab.
    pub(super) fn refresh_newsfeed(&mut self, cx: &mut Context<Self>) {
        let NewsfeedScreen::Open { tab } = self.newsfeed.screen else {
            return;
        };
        self.record_newsfeed_activity();
        let Some(live) = self.live.as_mut() else {
            cx.notify();
            return;
        };
        match tab {
            NewsfeedTab::ForYou => {
                let _ =
                    live.driver
                        .fetch_recommended_newsfeed(DEFAULT_RECOMMENDED_LIMIT, true, false);
                let _ = live.driver.fetch_newsfeed_sponsored_messages(true);
            }
            NewsfeedTab::Channels { folder_id } => {
                let _ = live.driver.fetch_newsfeed(
                    folder_id,
                    FeedPage::Newest,
                    DEFAULT_CHANNEL_PAGE_LIMIT,
                );
                let _ = live.driver.fetch_newsfeed_sponsored_messages(false);
            }
        }
        cx.notify();
    }

    /// Loads more items for the active Newsfeed tab (append for For You,
    /// older/newer page for Channels).
    pub(super) fn load_more_newsfeed(&mut self, page: FeedPage, cx: &mut Context<Self>) {
        let NewsfeedScreen::Open { tab } = self.newsfeed.screen else {
            return;
        };
        self.record_newsfeed_activity();
        let Some(live) = self.live.as_mut() else {
            cx.notify();
            return;
        };
        match tab {
            NewsfeedTab::ForYou => {
                let _ =
                    live.driver
                        .fetch_recommended_newsfeed(DEFAULT_RECOMMENDED_LIMIT, false, true);
            }
            NewsfeedTab::Channels { folder_id } => {
                let _ = live
                    .driver
                    .fetch_newsfeed(folder_id, page, DEFAULT_CHANNEL_PAGE_LIMIT);
            }
        }
        cx.notify();
    }

    /// Submits a search query on the recommended Newsfeed.
    pub(in crate::ui) fn submit_newsfeed_search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.record_newsfeed_activity();
        self.newsfeed.view_transition = ViewModeTransition::Idle;
        self.newsfeed.pending_scroll_restore = None;
        let trimmed = query.trim();
        if trimmed.is_empty() {
            self.clear_newsfeed_search(cx);
            return;
        }
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .search_recommended_newsfeed(trimmed, DEFAULT_RECOMMENDED_LIMIT);
        } else if let Some(session) = self.demo_session.as_mut() {
            let needle = trimmed.to_lowercase();
            let items = session
                .newsfeed
                .recommended
                .data()
                .into_iter()
                .flatten()
                .flat_map(|list| list.items.iter())
                .filter(|item| {
                    item.messages().iter().any(|msg| {
                        let text = msg.content.preview().to_lowercase();
                        let title = session
                            .chats
                            .get(&msg.chat_id.0)
                            .map(|c| c.title.to_lowercase())
                            .unwrap_or_default();
                        text.contains(&needle) || title.contains(&needle)
                    })
                })
                .cloned()
                .collect();
            session.newsfeed.search = RecommendedSearch::Ready {
                query: trimmed.to_string(),
                results: quill::telegram::envelope::NewsfeedRecommendations {
                    recommendation_id: 0,
                    items,
                },
            };
        }
        cx.notify();
    }

    /// Clears the inline Newsfeed search back to `Inactive`.
    pub(in crate::ui) fn clear_newsfeed_search(&mut self, cx: &mut Context<Self>) {
        self.newsfeed.view_transition = ViewModeTransition::Idle;
        self.newsfeed.pending_scroll_restore = None;
        if let Some(live) = self.live.as_mut() {
            live.driver.session.newsfeed.search = RecommendedSearch::Inactive;
        } else if let Some(session) = self.demo_session.as_mut() {
            session.newsfeed.search = RecommendedSearch::Inactive;
        }
        cx.notify();
    }

    /// Toggles `toggleChatIsHiddenFromChatLists` for a channel ("Add to News" /
    /// "Hide from Chats" / "Add to Chats").
    pub(in crate::ui) fn toggle_channel_hidden_from_chats(
        &mut self,
        chat_id: ChatId,
        is_hidden: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.newsfeed_tab_visible() {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            if live
                .driver
                .toggle_chat_is_hidden_from_chat_lists(chat_id.0, is_hidden)
                .is_err()
            {
                self.set_note(StatusNote::error(tr(keys::Q_NEWSFEED_FAILED_TOGGLE_HIDDEN)));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(ChatKind::Supergroup { supergroup_id, .. }) =
                session.chats.get(&chat_id.0).map(|c| c.kind.clone())
            {
                let json = format!(
                    r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{supergroup_id},"is_channel":true,"is_hidden_from_chat_lists":{is_hidden}}}}}"#
                );
                let dyn_sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
                    self.demo_ui.sink.clone();
                if let Some(owned) =
                    quill::telegram::client::copy_and_parse(&json, &self.demo_ui.seq, &dyn_sink)
                {
                    session.apply(owned);
                }
            }
            self.set_note(StatusNote::info(tr(if is_hidden {
                keys::Q_NEWSFEED_ADDED_TO_NEWS
            } else {
                keys::Q_NEWSFEED_ADDED_TO_CHATS
            })));
        }
        cx.notify();
    }

    /// Poll drain: surfaces `NewsfeedOutcome` toasts and advances the
    /// deterministic `ViewMetricsTracker` clock.
    pub(in crate::ui) fn drain_newsfeed(&mut self, _cx: &mut Context<Self>) -> bool {
        let mut progressed = false;
        let now_ms = self.newsfeed.now_ms();
        if let Some(live) = self.live.as_mut()
            && live.driver.view_metrics_tick(now_ms)
        {
            progressed = true;
        }
        loop {
            let outcome = if let Some(live) = self.live.as_mut() {
                live.driver.session.newsfeed.take_outcome()
            } else if let Some(session) = self.demo_session.as_mut() {
                session.newsfeed.take_outcome()
            } else {
                None
            };
            let Some(outcome) = outcome else {
                break;
            };
            progressed = true;
            match outcome {
                NewsfeedOutcome::HiddenToggled { is_hidden, .. } => {
                    self.set_note(StatusNote::info(tr(if is_hidden {
                        keys::Q_NEWSFEED_ADDED_TO_NEWS
                    } else {
                        keys::Q_NEWSFEED_ADDED_TO_CHATS
                    })));
                }
                NewsfeedOutcome::HiddenToggleFailed { reason, .. } => {
                    let text = if reason.is_empty() {
                        tr(keys::Q_NEWSFEED_FAILED_TOGGLE_HIDDEN).to_string()
                    } else {
                        reason
                    };
                    self.set_note(StatusNote::error(text));
                }
            }
        }
        progressed
    }

    fn ensure_newsfeed_loaded(&mut self, tab: NewsfeedTab) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if !live.driver.session.newsfeed_available() {
            return;
        }
        match tab {
            NewsfeedTab::ForYou => {
                if live.driver.session.newsfeed.recommended.is_idle() {
                    let _ = live.driver.fetch_recommended_newsfeed(
                        DEFAULT_RECOMMENDED_LIMIT,
                        false,
                        false,
                    );
                }
                if live.driver.session.newsfeed.interests.is_idle() {
                    let _ = live.driver.fetch_newsfeed_interest_categories();
                }
                if live
                    .driver
                    .session
                    .newsfeed
                    .sponsored_recommended
                    .may_fetch()
                {
                    let _ = live.driver.fetch_newsfeed_sponsored_messages(true);
                }
            }
            NewsfeedTab::Channels { folder_id } => {
                let needs_fetch = live
                    .driver
                    .session
                    .newsfeed
                    .feed(folder_id)
                    .is_none_or(|f| f.page.is_idle());
                if needs_fetch {
                    let _ = live.driver.fetch_newsfeed(
                        folder_id,
                        FeedPage::FromRead,
                        DEFAULT_CHANNEL_PAGE_LIMIT,
                    );
                }
                if live.driver.session.newsfeed.sponsored_feed.may_fetch() {
                    let _ = live.driver.fetch_newsfeed_sponsored_messages(false);
                }
            }
        }
    }
}

/// Dispatches deduplicated media downloads, recording each `FileId` in
/// `requested` only after `send` succeeds so an early error leaves all
/// remaining unsent IDs eligible for retry.
pub(super) fn dispatch_newsfeed_downloads(
    requested: &mut std::collections::HashSet<FileId>,
    wanted: &[FileId],
    mut send: impl FnMut(FileId) -> Result<(), ()>,
) {
    for &file_id in wanted {
        if file_id.0 == 0 || requested.contains(&file_id) {
            continue;
        }
        if send(file_id).is_ok() {
            requested.insert(file_id);
        } else {
            break;
        }
    }
}
