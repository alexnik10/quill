//! Account-scoped UI state for the TDLib 1.8.72 Newsfeed screen, mounted as
//! one field on [`crate::ui::on_screen::OnScreen`].
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::on_screen::Farewell;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::FileId;
use quill::lang::{keys, tr};
use quill::settings::NewsfeedViewMode;
use quill::telegram::envelope::{NewsfeedRecommendation, NewsfeedRecommendations};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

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

/// Stable identifier for a Newsfeed feed card (regular post, album, or ad).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum NewsfeedItemKey {
    Post { chat_id: i64, message_id: i64 },
    Sponsored { message_id: i64 },
}

/// Reading-position anchor captured relative to the visible reading top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NewsfeedScrollAnchor {
    pub key: NewsfeedItemKey,
    /// Card visual top minus reading-area top (`bounds.origin.y - reading_top`).
    pub viewport_offset_y: f32,
}

/// Picks the first card whose bottom extends past `reading_top + 1.0`,
/// preserving its pixel offset relative to `reading_top`. Falls back to the
/// last rendered card if everything sits above `reading_top`.
pub(crate) fn pick_top_visible_anchor(
    cards: &[(NewsfeedItemKey, Bounds<Pixels>)],
    reading_top: f32,
) -> Option<NewsfeedScrollAnchor> {
    if cards.is_empty() {
        return None;
    }
    let chosen = cards
        .iter()
        .find(|(_, bounds)| f32::from(bounds.bottom()) > reading_top + 1.0)
        .or_else(|| cards.last())?;
    Some(NewsfeedScrollAnchor {
        key: chosen.0,
        viewport_offset_y: f32::from(chosen.1.origin.y) - reading_top,
    })
}

/// Explicit stage of the `Collapsed <-> Expanded` Newsfeed density transition.
#[derive(Debug, Clone, Default)]
pub(crate) enum ViewModeTransition {
    #[default]
    Idle,
    Animating {
        from: f32,
        to: f32,
        started: Instant,
        duration: Duration,
        from_heights: HashMap<NewsfeedItemKey, f32>,
        anchor: Option<NewsfeedScrollAnchor>,
    },
}

/// Post-layout scroll-anchor reconciliation stage used when returning from a
/// chat or completing an instant reduced-motion density toggle.
#[derive(Debug, Clone)]
pub(crate) struct PendingNewsfeedScroll {
    pub anchor: Option<NewsfeedScrollAnchor>,
    pub fallback_offset_y: Option<f32>,
    pub remaining_frames: u8,
}

#[derive(Debug, Default)]
struct NewsfeedCardMetricsState {
    viewport_width: f32,
    outer_order: Vec<(NewsfeedItemKey, Bounds<Pixels>)>,
    outer_by_key: HashMap<NewsfeedItemKey, Bounds<Pixels>>,
    natural_heights: HashMap<(NewsfeedItemKey, NewsfeedViewMode), f32>,
}

/// Shared layout measurements for rendered Newsfeed cards across frames.
/// Always accessed with `try_borrow` / `try_borrow_mut` to uphold panic safety.
#[derive(Clone, Debug, Default)]
pub(crate) struct NewsfeedCardMetrics(Rc<RefCell<NewsfeedCardMetricsState>>);

impl NewsfeedCardMetrics {
    pub(crate) fn begin_frame(&self, viewport_width: f32) {
        let Ok(mut state) = self.0.try_borrow_mut() else {
            return;
        };
        if viewport_width > 0.0 && (state.viewport_width - viewport_width).abs() > 1.0 {
            state.natural_heights.clear();
            state.viewport_width = viewport_width;
        }
        state.outer_order.clear();
        state.outer_by_key.clear();
    }

    pub(crate) fn record_outer(&self, key: NewsfeedItemKey, bounds: Bounds<Pixels>) {
        let Ok(mut state) = self.0.try_borrow_mut() else {
            return;
        };
        if state.outer_by_key.insert(key, bounds).is_none() {
            state.outer_order.push((key, bounds));
        } else if let Some(slot) = state.outer_order.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = bounds;
        }
    }

    pub(crate) fn record_natural(&self, key: NewsfeedItemKey, mode: NewsfeedViewMode, height: f32) {
        if height <= 0.0 || !height.is_finite() {
            return;
        }
        let Ok(mut state) = self.0.try_borrow_mut() else {
            return;
        };
        state.natural_heights.insert((key, mode), height);
    }

    pub(crate) fn snapshot_outer_heights(&self) -> HashMap<NewsfeedItemKey, f32> {
        let Ok(state) = self.0.try_borrow() else {
            return HashMap::new();
        };
        state
            .outer_by_key
            .iter()
            .map(|(k, b)| (*k, f32::from(b.size.height)))
            .collect()
    }

    pub(crate) fn natural_height(
        &self,
        key: NewsfeedItemKey,
        mode: NewsfeedViewMode,
    ) -> Option<f32> {
        let state = self.0.try_borrow().ok()?;
        state.natural_heights.get(&(key, mode)).copied()
    }

    pub(crate) fn outer_bounds(&self, key: NewsfeedItemKey) -> Option<Bounds<Pixels>> {
        let state = self.0.try_borrow().ok()?;
        state.outer_by_key.get(&key).copied()
    }

    pub(crate) fn outer_order_snapshot(&self) -> Vec<(NewsfeedItemKey, Bounds<Pixels>)> {
        let Ok(state) = self.0.try_borrow() else {
            return Vec::new();
        };
        state.outer_order.clone()
    }

    pub(crate) fn top_visible_anchor(&self, reading_top: f32) -> Option<NewsfeedScrollAnchor> {
        let state = self.0.try_borrow().ok()?;
        pick_top_visible_anchor(&state.outer_order, reading_top)
    }

    pub(crate) fn clear_outer(&self) {
        let Ok(mut state) = self.0.try_borrow_mut() else {
            return;
        };
        state.outer_order.clear();
        state.outer_by_key.clear();
    }

    pub(crate) fn clear(&self) {
        let Ok(mut state) = self.0.try_borrow_mut() else {
            return;
        };
        state.viewport_width = 0.0;
        state.outer_order.clear();
        state.outer_by_key.clear();
        state.natural_heights.clear();
    }
}

/// Search state captured when opening a chat/channel from Newsfeed.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum NewsfeedSavedSearch {
    #[default]
    Inactive,
    Active {
        query: String,
        cached: Option<NewsfeedRecommendations>,
    },
}

/// Explicit return target recorded when navigating from Newsfeed into a channel
/// or post so "Back to Newsfeed" restores the exact feed, filter/search,
/// view mode, and reading position.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NewsfeedReturnPoint {
    pub tab: NewsfeedTab,
    pub search: NewsfeedSavedSearch,
    pub view_mode: NewsfeedViewMode,
    pub anchor: Option<NewsfeedScrollAnchor>,
    pub scroll_offset_y: f32,
    pub expanded_posts: HashSet<(i64, i64)>,
}

/// Per-account Newsfeed UI state.
pub(crate) struct NewsfeedUi {
    pub screen: NewsfeedScreen,
    pub inline_interests: InlineInterestsCard,
    pub compact_interests: CompactInterestsDrawer,
    /// Smooth slide/fade reveal state for `compact_interests`.
    pub compact_interests_reveal: RefCell<super::surface_reveal::Presence<()>>,
    /// Measured height of the compact interests drawer for smooth closing.
    pub compact_interests_size: super::surface_reveal::Measured,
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
    /// Smooth Collapsed <-> Expanded transition state.
    pub view_transition: ViewModeTransition,
    /// Pending post-layout anchor reconciliation (e.g. after returning from a chat).
    pub pending_scroll_restore: Option<PendingNewsfeedScroll>,
    /// Shared per-card bounds & per-mode natural height cache.
    pub card_metrics: NewsfeedCardMetrics,
    /// Last Floating header top inset applied inside `newsfeed-scroll`.
    pub last_top_inset: Rc<Cell<Pixels>>,
    /// Vertical gap between cards on the last rendered frame.
    pub last_list_gap: Cell<f32>,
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
        let now = cx.background_executor().now();
        Self {
            screen: NewsfeedScreen::Closed,
            inline_interests: InlineInterestsCard::Visible,
            compact_interests: CompactInterestsDrawer::Closed,
            compact_interests_reveal: RefCell::new(super::surface_reveal::Presence::new(
                super::surface_reveal::SLIDE,
                super::surface_reveal::EXIT,
                super::motion::ease_out_cubic,
                now,
            )),
            compact_interests_size: super::surface_reveal::Measured::default(),
            draft_interests: None,
            hidden_channels: HashMap::new(),
            message_feedback: HashMap::new(),
            expanded_posts: HashSet::new(),
            requested_media_downloads: HashSet::new(),
            report_sheet: NewsfeedReportSheet::Closed,
            view_transition: ViewModeTransition::Idle,
            pending_scroll_restore: None,
            card_metrics: NewsfeedCardMetrics::default(),
            last_top_inset: Rc::new(Cell::new(px(0.))),
            last_list_gap: Cell::new(0.0),
            search_input,
            scroll: ScrollHandle::new(),
            sidebar_scroll: ScrollHandle::new(),
            clock_origin: now,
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
        *self.compact_interests_reveal.get_mut() = super::surface_reveal::Presence::new(
            super::surface_reveal::SLIDE,
            super::surface_reveal::EXIT,
            super::motion::ease_out_cubic,
            self.clock_origin,
        );
        self.compact_interests_size.height.set(px(0.));
        self.draft_interests = None;
        self.hidden_channels.clear();
        self.message_feedback.clear();
        self.expanded_posts.clear();
        self.requested_media_downloads.clear();
        self.report_sheet = NewsfeedReportSheet::Closed;
        self.view_transition = ViewModeTransition::Idle;
        self.pending_scroll_restore = None;
        self.card_metrics.clear();
        self.last_top_inset.set(px(0.));
        self.last_list_gap.set(0.0);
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
