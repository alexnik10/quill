//! Main Newsfeed reading canvas: clean header with active feed title,
//! persisted Collapsed/Expanded view toggle, and Refresh button; centered
//! reading column (`max-w: 720px`) for post/album cards, interleaved sponsored
//! messages, search results, and pagination. Navigation, search input, folder
//! filtering, and interests live in `sidebar.rs`.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::newsfeed_state::{InlineInterestsCard, NewsfeedTab};
use super::sponsored::{InterleavedSlot, MIN_POSTS_PER_TWO_SCREENS, interleave_sponsored};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::settings::NewsfeedViewMode;
use quill::state::fetch::Fetch;
use quill::state::{FeedEdge, FeedPage, RecommendedSearch};
use quill::telegram::envelope::{NewsfeedItem, NewsfeedRecommendation, ParsedMessage};

const READING_COLUMN_MAX_WIDTH: f32 = 720.0;

impl QuillApp {
    /// Renders the full Newsfeed reading canvas inside the main conversation slot.
    pub(in crate::ui) fn newsfeed_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let active_tab = self.newsfeed.active_tab();
        let need_premium_gate = self
            .session()
            .is_some_and(|s| s.newsfeed.availability.need_premium && !s.my_is_premium());

        let header = self.render_newsfeed_header(active_tab, cx);

        if need_premium_gate {
            return div()
                .id("newsfeed-pane")
                .debug_selector(|| "newsfeed-pane".into())
                .test_support()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .bg(theme.background)
                .child(header)
                .child(self.render_newsfeed_premium_gate(cx))
                .into_any_element();
        }

        // Collect visible messages for ViewMetricsTracker + sponsored views.
        let (body, visible_msgs, viewed_ad_ids, read_mark) = match active_tab {
            NewsfeedTab::ForYou => self.render_for_you_body(cx),
            NewsfeedTab::Channels { folder_id } => self.render_channels_body(folder_id, cx),
        };

        if !visible_msgs.is_empty() {
            let refs: Vec<&ParsedMessage> = visible_msgs.iter().collect();
            self.record_newsfeed_visible(&refs);
        }
        for ad_id in viewed_ad_ids {
            self.mark_newsfeed_sponsored_viewed(ad_id);
        }
        if let Some((folder_id, newest)) = read_mark {
            self.mark_newsfeed_read(folder_id, &newest);
        }

        div()
            .id("newsfeed-pane")
            .debug_selector(|| "newsfeed-pane".into())
            .test_support()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .child(header)
            .child(
                div()
                    .id("newsfeed-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.newsfeed.scroll)
                    .on_scroll(cx.listener(|this, _, _, _| {
                        this.record_newsfeed_activity();
                    }))
                    .px_6()
                    .py_4()
                    .child(body),
            )
            .into_any_element()
    }

    fn active_feed_title(&self, active_tab: NewsfeedTab) -> String {
        match active_tab {
            NewsfeedTab::ForYou => tr(keys::Q_NEWSFEED_TAB_FOR_YOU).to_string(),
            NewsfeedTab::Channels { folder_id: 0 } => tr(keys::FILTERS_TYPE_CHANNELS).to_string(),
            NewsfeedTab::Channels { folder_id } => self
                .session()
                .and_then(|s| {
                    s.chat_list
                        .chat_folders
                        .iter()
                        .find(|f| f.id == folder_id)
                        .map(|f| f.name.clone())
                })
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| tr(keys::FILTERS_TYPE_CHANNELS).to_string()),
        }
    }

    fn render_newsfeed_header(
        &self,
        active_tab: NewsfeedTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let feed_title = self.active_feed_title(active_tab);
        let view_mode = self.newsfeed_view_mode();
        let (toggle_icon, toggle_tooltip) = match view_mode {
            NewsfeedViewMode::Collapsed => (IconName::Maximize, tr(keys::Q_NEWSFEED_EXPAND_VIEW)),
            NewsfeedViewMode::Expanded => (IconName::Minimize, tr(keys::Q_NEWSFEED_COLLAPSE_VIEW)),
        };

        div()
            .id("newsfeed-header")
            .flex()
            .items_center()
            .justify_between()
            .flex_none()
            .gap_3()
            .px_6()
            .py_3()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(
                div()
                    .id("newsfeed-header-title")
                    .debug_selector(|| "newsfeed-header-title".into())
                    .test_support()
                    .text_base()
                    .font_semibold()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(feed_title),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("newsfeed-view-mode-toggle")
                            .debug_selector(|| "newsfeed-view-mode-toggle".into())
                            .test_support()
                            .child(
                                Button::new("newsfeed-view-mode-btn")
                                    .icon(toggle_icon)
                                    .small()
                                    .ghost()
                                    .tooltip(toggle_tooltip)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_newsfeed_view_mode(cx);
                                    })),
                            ),
                    )
                    .child(
                        Button::new("newsfeed-refresh-btn")
                            .icon(IconName::RefreshCw)
                            .small()
                            .ghost()
                            .tooltip(tr(keys::Q_OPS_REFRESH))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_newsfeed(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_newsfeed_premium_gate(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("newsfeed-premium-gate")
            .debug_selector(|| "newsfeed-premium-gate".into())
            .test_support()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(
                Icon::new(IconName::Sparkles)
                    .size(px(36.))
                    .text_color(theme.accent),
            )
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(theme.foreground)
                    .child(tr(keys::Q_NEWSFEED_PREMIUM_TITLE)),
            )
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .max_w(px(360.))
                    .text_color(theme.muted_foreground)
                    .child(tr(keys::Q_NEWSFEED_PREMIUM_BODY)),
            )
            .child(
                Button::new("newsfeed-get-premium")
                    .label(tr(keys::Q_CHATLIST_GET_PREMIUM))
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_premium_from("newsfeed", cx);
                    })),
            )
            .into_any_element()
    }

    fn render_for_you_body(
        &self,
        cx: &mut Context<Self>,
    ) -> (
        AnyElement,
        Vec<ParsedMessage>,
        Vec<i64>,
        Option<(i32, ParsedMessage)>,
    ) {
        let theme = cx.theme();
        let view_mode = self.newsfeed_view_mode();
        let list_gap = match view_mode {
            NewsfeedViewMode::Collapsed => px(8.),
            NewsfeedViewMode::Expanded => px(14.),
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(list_gap)
            .max_w(px(READING_COLUMN_MAX_WIDTH))
            .mx_auto()
            .w_full();

        let mut visible_msgs = Vec::new();
        let mut viewed_ads = Vec::new();

        // If a search is active (driven from the Navigator sidebar), show search results.
        let search_state = self
            .session()
            .map(|s| s.newsfeed.search.clone())
            .unwrap_or_default();
        match search_state {
            RecommendedSearch::Loading { .. } => {
                col = col.child(
                    div()
                        .id("newsfeed-search-loading")
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr(keys::Q_NEWSFEED_LOADING)),
                );
                return (col.into_any_element(), visible_msgs, viewed_ads, None);
            }
            RecommendedSearch::Failed { error, .. } => {
                col = col.child(
                    div()
                        .id("newsfeed-search-error")
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error),
                );
                return (col.into_any_element(), visible_msgs, viewed_ads, None);
            }
            RecommendedSearch::Ready { results, .. } => {
                if results.items.is_empty() {
                    col = col.child(
                        div()
                            .id("newsfeed-search-empty")
                            .debug_selector(|| "newsfeed-search-empty".into())
                            .test_support()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(tr(keys::Q_NEWSFEED_SEARCH_EMPTY)),
                    );
                } else {
                    for item in &results.items {
                        if let Some(el) = self.render_recommended_item(
                            item,
                            results.recommendation_id,
                            &mut visible_msgs,
                            cx,
                        ) {
                            col = col.child(el);
                        }
                    }
                }
                return (col.into_any_element(), visible_msgs, viewed_ads, None);
            }
            RecommendedSearch::Inactive => {}
        }

        // Main "For You" recommended lists + interleaved sponsored messages.
        let recommended = self.session().map(|s| &s.newsfeed.recommended);
        let ads = self
            .session()
            .and_then(|s| s.newsfeed.sponsored(true).ads())
            .cloned();

        match recommended {
            Some(Fetch::Loading { stale: None, .. }) => {
                col = col.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr(keys::Q_NEWSFEED_LOADING)),
                );
            }
            Some(Fetch::Failed { error, stale: None }) => {
                col = col.child(
                    div()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error.clone()),
                );
            }
            Some(Fetch::Ready(lists))
            | Some(Fetch::Loading {
                stale: Some(lists), ..
            })
            | Some(Fetch::Failed {
                stale: Some(lists), ..
            }) => {
                let flat: Vec<(i64, NewsfeedItem)> = lists
                    .iter()
                    .flat_map(|list| {
                        list.items
                            .iter()
                            .cloned()
                            .map(move |item| (list.recommendation_id, item))
                    })
                    .collect();
                if flat.is_empty() {
                    col = col.child(
                        div()
                            .id("newsfeed-empty-for-you")
                            .test_support()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(tr(keys::Q_NEWSFEED_EMPTY_FOR_YOU)),
                    );
                } else {
                    let plan =
                        interleave_sponsored(flat.len(), ads.as_ref(), MIN_POSTS_PER_TWO_SCREENS);
                    for slot in plan {
                        match slot {
                            InterleavedSlot::FeedItem(ix) => {
                                if let Some((rec_id, item)) = flat.get(ix)
                                    && let Some(el) = self.render_recommended_item(
                                        item,
                                        *rec_id,
                                        &mut visible_msgs,
                                        cx,
                                    )
                                {
                                    col = col.child(el);
                                }
                            }
                            InterleavedSlot::Sponsored(ad_ix) => {
                                if let Some(ad) = ads.as_ref().and_then(|a| a.messages.get(ad_ix)) {
                                    viewed_ads.push(ad.message_id);
                                    col = col.child(self.render_newsfeed_sponsored_card(ad, cx));
                                }
                            }
                        }
                    }
                    col = col.child(
                        div().flex().justify_center().pt_2().child(
                            Button::new("newsfeed-for-you-more")
                                .label(tr(keys::Q_OPS_LOAD_MORE))
                                .small()
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.load_more_newsfeed(FeedPage::Older, cx);
                                })),
                        ),
                    );
                }
            }
            _ => {
                col = col.child(
                    div()
                        .id("newsfeed-empty-for-you")
                        .test_support()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(tr(keys::Q_NEWSFEED_EMPTY_FOR_YOU)),
                );
            }
        }

        (col.into_any_element(), visible_msgs, viewed_ads, None)
    }

    fn render_recommended_item(
        &self,
        item: &NewsfeedItem,
        recommendation_id: i64,
        visible_msgs: &mut Vec<ParsedMessage>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match item {
            NewsfeedItem::Message {
                message,
                recommendation_rank,
            } => {
                visible_msgs.push(message.as_ref().clone());
                let rec = Some(NewsfeedRecommendation {
                    recommendation_id,
                    rank: *recommendation_rank,
                });
                self.render_newsfeed_post_card(std::slice::from_ref(message.as_ref()), rec, cx)
            }
            NewsfeedItem::MessageAlbum {
                messages,
                first_recommendation_rank,
            } => {
                visible_msgs.extend(messages.iter().cloned());
                let rec = Some(NewsfeedRecommendation {
                    recommendation_id,
                    rank: *first_recommendation_rank,
                });
                self.render_newsfeed_post_card(messages, rec, cx)
            }
            NewsfeedItem::InterestCategories => {
                // Keep inline interests only as a clean dismissible first-run
                // discovery card when the user has not chosen any interests yet.
                let has_selected = self
                    .session()
                    .and_then(|s| s.newsfeed.interests.data())
                    .is_some_and(|cats| !cats.selected_category_ids.is_empty());
                if has_selected || self.newsfeed.inline_interests == InlineInterestsCard::Dismissed
                {
                    return None;
                }
                Some(self.render_newsfeed_interests_card("newsfeed-interests-inline", true, cx))
            }
        }
    }

    fn render_channels_body(
        &self,
        folder_id: i32,
        cx: &mut Context<Self>,
    ) -> (
        AnyElement,
        Vec<ParsedMessage>,
        Vec<i64>,
        Option<(i32, ParsedMessage)>,
    ) {
        let theme = cx.theme();
        let view_mode = self.newsfeed_view_mode();
        let list_gap = match view_mode {
            NewsfeedViewMode::Collapsed => px(8.),
            NewsfeedViewMode::Expanded => px(14.),
        };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(list_gap)
            .max_w(px(READING_COLUMN_MAX_WIDTH))
            .mx_auto()
            .w_full();

        let feed = self
            .session()
            .and_then(|s| s.newsfeed.feed(folder_id))
            .cloned();
        let ads = self
            .session()
            .and_then(|s| s.newsfeed.sponsored(false).ads())
            .cloned();

        let mut visible_msgs = Vec::new();
        let mut viewed_ads = Vec::new();
        let mut read_mark = None;

        let Some(feed) = feed else {
            col = col.child(
                div()
                    .id("newsfeed-empty-channels")
                    .test_support()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(tr(keys::Q_NEWSFEED_EMPTY_CHANNELS)),
            );
            return (col.into_any_element(), visible_msgs, viewed_ads, None);
        };

        let cursor = feed.cursor();
        if !feed.items.is_empty() && cursor.newer == FeedEdge::More {
            col = col.child(
                div().flex().justify_center().child(
                    Button::new("newsfeed-channels-newer")
                        .label(tr(keys::Q_NEWSFEED_LOAD_NEWER))
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_more_newsfeed(FeedPage::Newer, cx);
                        })),
                ),
            );
        }

        if feed.items.is_empty() {
            let msg = match &feed.page {
                Fetch::Loading { .. } => tr(keys::Q_NEWSFEED_LOADING).to_string(),
                Fetch::Failed { error, .. } => error.clone(),
                _ => tr(keys::Q_NEWSFEED_EMPTY_CHANNELS).to_string(),
            };
            col = col.child(
                div()
                    .id("newsfeed-empty-channels")
                    .test_support()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(msg),
            );
        } else {
            if let Some(newest) = feed.items.first() {
                read_mark = Some((folder_id, newest.clone()));
            }
            let plan =
                interleave_sponsored(feed.items.len(), ads.as_ref(), MIN_POSTS_PER_TWO_SCREENS);
            for slot in plan {
                match slot {
                    InterleavedSlot::FeedItem(ix) => {
                        if let Some(msg) = feed.items.get(ix) {
                            visible_msgs.push(msg.clone());
                            if let Some(el) =
                                self.render_newsfeed_post_card(std::slice::from_ref(msg), None, cx)
                            {
                                col = col.child(el);
                            }
                        }
                    }
                    InterleavedSlot::Sponsored(ad_ix) => {
                        if let Some(ad) = ads.as_ref().and_then(|a| a.messages.get(ad_ix)) {
                            viewed_ads.push(ad.message_id);
                            col = col.child(self.render_newsfeed_sponsored_card(ad, cx));
                        }
                    }
                }
            }
            if cursor.older == FeedEdge::More {
                col = col.child(
                    div().flex().justify_center().pt_2().child(
                        Button::new("newsfeed-channels-older")
                            .label(tr(keys::Q_NEWSFEED_LOAD_OLDER))
                            .small()
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_more_newsfeed(FeedPage::Older, cx);
                            })),
                    ),
                );
            }
        }

        (col.into_any_element(), visible_msgs, viewed_ads, read_mark)
    }
}
