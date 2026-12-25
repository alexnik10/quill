//! Explicit "Back to Newsfeed" navigation state capture, restoration, and
//! chat-header control integrating cleanly across wide, narrow, Floating/Glass,
//! and Compact layouts.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::newsfeed_state::{
    NewsfeedReturnPoint, NewsfeedSavedSearch, NewsfeedScreen, PendingNewsfeedScroll,
    ViewModeTransition,
};
use crate::ui::recording_leave::MoveTo;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::density::ControlSize;
use quill::lang::{keys, tr};
use quill::state::RecommendedSearch;

impl QuillApp {
    /// Captures the exact active Newsfeed feed, folder, search query/results,
    /// view mode, expanded posts, and reading scroll anchor before navigating to
    /// a channel or post.
    pub(super) fn capture_newsfeed_return_point(&self, cx: &App) -> NewsfeedReturnPoint {
        let tab = self.newsfeed.active_tab();
        let view_mode = self.newsfeed_view_mode();
        let (anchor, scroll_offset_y) = self.capture_newsfeed_top_anchor();
        let expanded_posts = self.newsfeed.expanded_posts.clone();
        let input_text = self.newsfeed.search_input.read(cx).value().to_string();
        let search = match self.session().map(|s| &s.newsfeed.search) {
            Some(RecommendedSearch::Ready { query, results }) => NewsfeedSavedSearch::Active {
                query: query.clone(),
                cached: Some(results.clone()),
            },
            Some(
                RecommendedSearch::Loading { query, .. } | RecommendedSearch::Failed { query, .. },
            ) => NewsfeedSavedSearch::Active {
                query: query.clone(),
                cached: None,
            },
            Some(RecommendedSearch::Inactive) | None => {
                if !input_text.trim().is_empty() {
                    NewsfeedSavedSearch::Active {
                        query: input_text,
                        cached: None,
                    }
                } else {
                    NewsfeedSavedSearch::Inactive
                }
            }
        };

        NewsfeedReturnPoint {
            tab,
            search,
            view_mode,
            anchor,
            scroll_offset_y,
            expanded_posts,
        }
    }

    /// True when the main window's active chat carries a valid return point back
    /// to Newsfeed and is not inside a deeper sub-navigation view (thread,
    /// saved sublist, or channel direct messages).
    pub(in crate::ui) fn has_newsfeed_return(&self) -> bool {
        self.windows.scope.is_none()
            && !self.newsfeed.is_open()
            && self.newsfeed_tab_visible()
            && self.chat_ui.newsfeed_return.is_some()
            && !self.thread_active()
            && self.saved_header().is_none()
            && self.direct_messages_channel().is_none()
    }

    /// Returns from the open channel/chat to the exact Newsfeed feed, folder,
    /// search query, view mode, and preserved scroll anchor.
    pub(in crate::ui) fn return_to_newsfeed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_ui.newsfeed_return.is_some()
            && self.hold_move(MoveTo::Elsewhere, cx, Self::return_to_newsfeed)
        {
            return;
        }
        let Some(ret) = self.chat_ui.newsfeed_return.take() else {
            return;
        };
        if !self.newsfeed_tab_visible() {
            cx.notify();
            return;
        }
        self.leave_open_chat(window, cx);
        if self.chat_prefs.newsfeed_view_mode != ret.view_mode {
            self.set_chat_prefs(cx, |prefs| {
                prefs.newsfeed_view_mode = ret.view_mode;
            });
        }
        self.newsfeed.view_transition = ViewModeTransition::Idle;
        self.newsfeed.screen = NewsfeedScreen::Open { tab: ret.tab };
        self.newsfeed.expanded_posts = ret.expanded_posts;

        match ret.search {
            NewsfeedSavedSearch::Active { query, cached } => {
                self.newsfeed
                    .search_input
                    .update(cx, |input, cx| input.set_value(&query, window, cx));
                if let Some(results) = cached {
                    if let Some(live) = self.live.as_mut() {
                        live.driver.session.newsfeed.search =
                            RecommendedSearch::Ready { query, results };
                    } else if let Some(session) = self.demo_session.as_mut() {
                        session.newsfeed.search = RecommendedSearch::Ready { query, results };
                    }
                } else {
                    self.submit_newsfeed_search(&query, cx);
                }
            }
            NewsfeedSavedSearch::Inactive => {
                if !self.newsfeed.search_input.read(cx).value().is_empty() {
                    self.newsfeed
                        .search_input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                if let Some(live) = self.live.as_mut() {
                    live.driver.session.newsfeed.search = RecommendedSearch::Inactive;
                } else if let Some(session) = self.demo_session.as_mut() {
                    session.newsfeed.search = RecommendedSearch::Inactive;
                }
            }
        }

        self.ensure_newsfeed_loaded(ret.tab);
        let y = ret.scroll_offset_y.min(0.0);
        self.newsfeed.card_metrics.clear_outer();
        self.newsfeed.scroll.set_offset(point(px(0.), px(y)));
        self.newsfeed.pending_scroll_restore =
            (ret.anchor.is_some() || y < 0.0).then_some(PendingNewsfeedScroll {
                anchor: ret.anchor,
                fallback_offset_y: Some(y),
                remaining_frames: 2,
            });
        if self.newsfeed.pending_scroll_restore.is_some() {
            self.request_animation_tick(60, cx);
        }
        self.notify_sidebar(cx);
        cx.notify();
    }

    /// Explicitly dismisses an active Newsfeed return target without leaving
    /// the current chat.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::ui) fn dismiss_newsfeed_return(&mut self, cx: &mut Context<Self>) {
        if self.chat_ui.newsfeed_return.take().is_some() {
            cx.notify();
        }
    }

    /// Renders the chat-header "Back to Newsfeed" control when the open chat
    /// was navigated to from Newsfeed (wide multi-column and narrow one-column).
    pub(in crate::ui) fn newsfeed_return_button(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.has_newsfeed_return() {
            return None;
        }
        let one_column = self.shell_layout().one_column;
        let compact = self.density().control == ControlSize::Small;
        let label = if one_column {
            tr(keys::Q_NEWSFEED_TITLE)
        } else {
            tr(keys::Q_NEWSFEED_BACK_TO_NEWSFEED)
        };
        let a11y_label = tr(keys::Q_NEWSFEED_BACK_TO_NEWSFEED);
        let rounding = crate::ui::chrome::bars::action_rounding(self.chrome_metrics());
        let button = Button::new("chat-newsfeed-return-btn")
            .icon(IconName::ChevronLeft)
            .label(label)
            .ghost()
            .rounded(rounding)
            .tooltip(a11y_label)
            .accessibility_label(a11y_label)
            .on_click(cx.listener(|this, _, window, cx| {
                this.return_to_newsfeed(window, cx);
            }));
        let button = if compact {
            button.xsmall()
        } else {
            button.small()
        };
        let divider_h = px(if compact { 14. } else { 18. });

        Some(
            div()
                .id("chat-newsfeed-return")
                .debug_selector(|| "chat-newsfeed-return".into())
                .test_support()
                .flex()
                .flex_none()
                .items_center()
                .gap_1p5()
                .child(button)
                .child(
                    div()
                        .flex_none()
                        .w(px(1.))
                        .h(divider_h)
                        .bg(cx.theme().border.opacity(0.6)),
                )
                .into_any_element(),
        )
    }
}
