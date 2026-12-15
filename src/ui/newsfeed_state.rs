//! Account-scoped UI state for the TDLib 1.8.72 Newsfeed screen, mounted as
//! one field on [`crate::ui::on_screen::OnScreen`].
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::on_screen::Farewell;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use quill::ids::FileId;
use quill::lang::{keys, tr};
use quill::telegram::envelope::NewsfeedRecommendation;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// Which tab is active inside the Newsfeed view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NewsfeedTab {
    #[default]
    ForYou,
    Channels {
        /// Chat folder id (`0` = all joined channels).
        folder_id: i32,
    },
}

/// Whether the Newsfeed view is currently shown in the main pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NewsfeedScreen {
    #[default]
    Closed,
    Open {
        tab: NewsfeedTab,
    },
}

/// Whether the first-run inline interests card was dismissed in this session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum InlineInterestsCard {
    #[default]
    Visible,
    Dismissed,
}

/// Whether the narrow-window compact Interests panel is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CompactInterestsDrawer {
    #[default]
    Closed,
    Open,
}

/// A channel hidden from the Newsfeed in this session, rendered as an inline
/// Undo card matching tdesktop's `NewsHiddenCard`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HiddenChannelEntry {
    pub chat_id: i64,
    pub title: String,
    pub message_id: i64,
    pub recommendation: Option<NewsfeedRecommendation>,
}

/// Inline report picker for a Newsfeed sponsored message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NewsfeedReportSheet {
    #[default]
    Closed,
    Open {
        message_id: i64,
    },
}

/// Per-account Newsfeed UI state.
pub(crate) struct NewsfeedUi {
    pub screen: NewsfeedScreen,
    pub inline_interests: InlineInterestsCard,
    pub compact_interests: CompactInterestsDrawer,
    /// Local toggle edits before Save is pressed; `None` mirrors TDLib's
    /// current `selected_category_ids`.
    pub draft_interests: Option<HashSet<i32>>,
    /// Channels hidden during this Newsfeed session (keyed by chat id).
    pub hidden_channels: HashMap<i64, HiddenChannelEntry>,
    /// Per-message interest feedback chosen during this session.
    pub message_feedback: HashMap<(i64, i64), bool>,
    /// Long posts whose "Show more" cutoff was expanded in Expanded view
    /// (keyed by `(chat_id, message_id)`), cleared on `Farewell` / close.
    pub expanded_posts: HashSet<(i64, i64)>,
    /// Media file IDs already requested via `download_file` in this session
    /// so visible Newsfeed items do not spam duplicate download calls.
    pub requested_media_downloads: HashSet<FileId>,
    /// Sponsored report option sheet when reporting a Newsfeed ad.
    pub report_sheet: NewsfeedReportSheet,
    /// Inline search field for `searchRecommendedNewsfeed`.
    pub search_input: Entity<InputState>,
    /// Scroll handle for the Newsfeed list.
    pub scroll: ScrollHandle,
    /// Scroll handle for the Newsfeed Navigator sidebar.
    pub sidebar_scroll: ScrollHandle,
    /// Monotonic origin for deterministic view-metrics timestamps.
    pub clock_origin: Instant,
}

impl NewsfeedUi {
    pub(super) fn new(window: &mut Window, cx: &mut Context<QuillApp>) -> Self {
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(keys::Q_NEWSFEED_SEARCH_PLACEHOLDER))
        });
        cx.subscribe_in(
            &search_input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                let text = state.read(cx).value().to_string();
                match event {
                    InputEvent::Change => {
                        if text.trim().is_empty() {
                            this.clear_newsfeed_search(cx);
                        } else {
                            cx.notify();
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        this.submit_newsfeed_search(&text, cx);
                    }
                    _ => {}
                }
            },
        )
        .detach();
        Self {
            screen: NewsfeedScreen::Closed,
            inline_interests: InlineInterestsCard::Visible,
            compact_interests: CompactInterestsDrawer::Closed,
            draft_interests: None,
            hidden_channels: HashMap::new(),
            message_feedback: HashMap::new(),
            expanded_posts: HashSet::new(),
            requested_media_downloads: HashSet::new(),
            report_sheet: NewsfeedReportSheet::Closed,
            search_input,
            scroll: ScrollHandle::new(),
            sidebar_scroll: ScrollHandle::new(),
            clock_origin: Instant::now(),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        matches!(self.screen, NewsfeedScreen::Open { .. })
    }

    pub(crate) fn active_tab(&self) -> NewsfeedTab {
        match self.screen {
            NewsfeedScreen::Open { tab } => tab,
            NewsfeedScreen::Closed => NewsfeedTab::ForYou,
        }
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.clock_origin
            .elapsed()
            .as_millis()
            .min(u64::MAX as u128) as u64
    }

    pub(crate) fn reset_transient(&mut self) {
        self.inline_interests = InlineInterestsCard::Visible;
        self.compact_interests = CompactInterestsDrawer::Closed;
        self.draft_interests = None;
        self.hidden_channels.clear();
        self.message_feedback.clear();
        self.expanded_posts.clear();
        self.requested_media_downloads.clear();
        self.report_sheet = NewsfeedReportSheet::Closed;
    }
}

impl Farewell for NewsfeedUi {
    fn farewell(app: &mut QuillApp, _window: &mut Window, _cx: &mut Context<QuillApp>) {
        app.flush_newsfeed_view_metrics();
        app.newsfeed.reset_transient();
        if let Some(live) = app.live.as_mut() {
            live.driver.session.newsfeed.reopen();
        }
    }
}
