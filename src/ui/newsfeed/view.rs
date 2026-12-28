//! Main Newsfeed reading canvas: clean header with active feed title,
//! persisted Collapsed/Expanded view toggle, and Refresh button; centered
//! reading column (`max-w: 720px`) for post/album cards, interleaved sponsored
//! messages, search results, and pagination. Navigation, search input, folder
//! filtering, and interests live in `sidebar.rs`.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chrome::bars::BarLine;
use super::super::newsfeed_state::{
    CompactInterestsDrawer, InlineInterestsCard, NewsfeedTab, ViewModeTransition,
};
use super::media::collect_uncached_media_files;
use super::sponsored::{InterleavedSlot, MIN_POSTS_PER_TWO_SCREENS, interleave_sponsored};
use super::transition::{TransitionSample, lerp, newsfeed_animations_enabled};
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::settings::NewsfeedViewMode;
use quill::state::fetch::Fetch;
use quill::state::{FeedEdge, FeedPage, RecommendedSearch};
use quill::telegram::envelope::{
    NewsfeedItem, NewsfeedRecommendation, ParsedMessage, SponsoredMessage,
};

const READING_COLUMN_MAX_WIDTH: f32 = 720.0;

impl QuillApp {
    fn compact_interests_panel_slot(
        &self,
        sidebar_hidden: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open =
            sidebar_hidden && self.newsfeed.compact_interests == CompactInterestsDrawer::Open;
        let now = super::super::surface_reveal::now_in(cx);
        let animate = super::super::surface_reveal::animate(cx) && sidebar_hidden;
        let (drawn, moving) = {
            let Ok(mut presence) = self.newsfeed.compact_interests_reveal.try_borrow_mut() else {
                return None;
            };
            let drawn =
                presence.follow(open.then_some(()), u64::from(sidebar_hidden), animate, now);
            (drawn, presence.moving(now))
        };
        if moving {
            self.request_animation_tick(60, cx);
        }
        let drawn = drawn?;
        let card = div()
            .max_w(px(READING_COLUMN_MAX_WIDTH))
            .mx_auto()
            .w_full()
            .pb_3()
            .child(self.render_newsfeed_interests_card(
                "newsfeed-compact-interests-panel",
                true,
                cx,
            ))
            .into_any_element();
        Some(super::super::surface_reveal::slide_open(
            card,
            drawn.shown,
            self.newsfeed.compact_interests_size.height.clone(),
            px(160.),
            px(0.),
            super::super::surface_reveal::Attached::Top,
        ))
    }

    /// Renders the full Newsfeed reading canvas inside the main conversation slot.
    pub(in crate::ui) fn newsfeed_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let active_tab = self.newsfeed.active_tab();
        let layout = self.shell_layout();
        let sidebar_hidden = layout.list.is_none() || layout.list_column_hidden();
        let need_premium_gate = self
            .session()
            .is_some_and(|s| s.newsfeed.availability.need_premium && !s.my_is_premium());

        let header = self.render_newsfeed_header(active_tab, layout.chat_back(), cx);

        if need_premium_gate {
            let gate = self.render_newsfeed_premium_gate(cx);
            return self.chrome_pane_with_header(
                "newsfeed-pane",
                "newsfeed-floating-header",
                header,
                None,
                move |top_inset| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .pt(top_inset)
                        .child(gate)
                        .into_any_element()
                },
                cx,
            );
        }

        // Reconcile anchor / transition scroll and measure card bounds for this frame.
        let view_mode = self.newsfeed_view_mode();
        let now = cx.background_executor().now();
        let animate = newsfeed_animations_enabled(cx);
        let (sample, finished_anchor) = self
            .newsfeed
            .view_transition
            .sample(view_mode, animate, now);
        let m = self.shape();
        let collapsed_gap = (m.message_gap + 2.).max(4.);
        let expanded_gap = (m.message_run_gap + 4.).max(8.);
        let list_gap = lerp(collapsed_gap, expanded_gap, sample.expansion);
        self.reconcile_newsfeed_scroll(&sample, list_gap, finished_anchor, cx);
        self.newsfeed
            .card_metrics
            .begin_frame(f32::from(self.newsfeed.scroll.bounds().size.width));
        self.newsfeed.last_list_gap.set(list_gap);
        if sample.active {
            self.request_animation_tick(60, cx);
        }
        let list_gap_px = px(list_gap);

        // Collect visible messages for ViewMetricsTracker, media downloads, and sponsored views.
        let (body, visible_msgs, viewed_ads, read_mark) = match active_tab {
            NewsfeedTab::ForYou => self.render_for_you_body(&sample, list_gap_px, cx),
            NewsfeedTab::Channels { folder_id } => {
                self.render_channels_body(folder_id, &sample, list_gap_px, cx)
            }
        };

        if !visible_msgs.is_empty() {
            let refs: Vec<&ParsedMessage> = visible_msgs.iter().collect();
            self.record_newsfeed_visible(&refs);
        }
        if let Some(session) = self.session() {
            let media_roots = self.media_display_roots();
            let prefer_large = self.newsfeed_view_mode() == NewsfeedViewMode::Expanded;
            let wanted = collect_uncached_media_files(
                &visible_msgs,
                &viewed_ads,
                session,
                &media_roots,
                prefer_large,
            );
            self.request_newsfeed_media_downloads(&wanted);
        }
        for ad in &viewed_ads {
            self.mark_newsfeed_sponsored_viewed(ad.message_id);
        }
        if let Some((folder_id, newest)) = read_mark {
            self.mark_newsfeed_read(folder_id, &newest);
        }

        let compact_bar =
            sidebar_hidden.then(|| self.render_compact_narrow_controls(active_tab, cx));
        let compact_interests_panel = self.compact_interests_panel_slot(sidebar_hidden, cx);
        let m = self.shape();
        let pad_x = px((m.header_side_padding + 4.).max(12.));
        let pad_y = px((m.header_vertical_padding + 4.).max(8.));
        let scroll_handle = self.newsfeed.scroll.clone();
        let last_top_inset = self.newsfeed.last_top_inset.clone();
        let on_scroll = cx.listener(|this, _, _, _| {
            this.record_newsfeed_activity();
            this.newsfeed.pending_scroll_restore = None;
            if this.newsfeed.view_transition.is_animating() {
                let reading_top = this.newsfeed_reading_top();
                let new_anchor = this.newsfeed.card_metrics.top_visible_anchor(reading_top);
                if let ViewModeTransition::Animating { anchor, .. } =
                    &mut this.newsfeed.view_transition
                {
                    *anchor = new_anchor;
                }
            }
        });

        self.chrome_pane_with_header(
            "newsfeed-pane",
            "newsfeed-floating-header",
            header,
            compact_bar,
            move |top_inset| {
                last_top_inset.set(top_inset);
                div()
                    .id("newsfeed-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .scrollbar_for(&scroll_handle)
                    .on_scroll(on_scroll)
                    .px(pad_x)
                    .pt(top_inset + pad_y)
                    .pb(pad_y)
                    .children(compact_interests_panel)
                    .child(body)
                    .into_any_element()
            },
            cx,
        )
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
        show_back: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let feed_title = self.active_feed_title(active_tab);
        let view_mode = self.newsfeed_view_mode();
        let (toggle_icon, toggle_tooltip) = match view_mode {
            NewsfeedViewMode::Collapsed => (IconName::Maximize, tr(keys::Q_NEWSFEED_EXPAND_VIEW)),
            NewsfeedViewMode::Expanded => (IconName::Minimize, tr(keys::Q_NEWSFEED_COLLAPSE_VIEW)),
        };

        let mut left = div().flex().items_center().gap_2().min_w_0();
        if show_back {
            left = left.child(
                div()
                    .id("newsfeed-back")
                    .debug_selector(|| "newsfeed-back".into())
                    .test_support()
                    .child(
                        Button::new("newsfeed-back-btn")
                            .icon(IconName::ChevronLeft)
                            .small()
                            .ghost()
                            .tooltip(tr(keys::Q_CHAT_BACK))
                            .accessibility_label(tr(keys::Q_CHAT_BACK))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.step_back(window, cx);
                            })),
                    ),
            );
        } else if let Some(sidebar_toggle) = self.sidebar_toggle_button(cx) {
            left = left.child(sidebar_toggle);
        }
        left = left.child(
            div()
                .id("newsfeed-header-title")
                .debug_selector(|| "newsfeed-header-title".into())
                .test_support()
                .text_base()
                .font_semibold()
                .truncate()
                .text_color(theme.foreground)
                .child(super::super::bidi_line::name_line(feed_title)),
        );

        let m = self.shape();
        let header = crate::ui::chrome::bars::header_height(div(), &m.header_sizes())
            .id("newsfeed-header")
            .flex()
            .items_center()
            .justify_between()
            .flex_none()
            .gap(px(m.chat_row_gap))
            .px(px(m.header_side_padding))
            .bg(theme.sidebar)
            .child(left)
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
            );
        self.bar_frame(header, BarLine::Under, cx)
            .into_any_element()
    }

    /// Compact feed controls rendered below the header whenever the left
    /// sidebar (Newsfeed Navigator) is hidden (narrow one-column windows or
    /// user-hidden sidebar).
    fn render_compact_narrow_controls(
        &self,
        active_tab: NewsfeedTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let for_you_active = active_tab == NewsfeedTab::ForYou;
        let channels_active = active_tab == (NewsfeedTab::Channels { folder_id: 0 });
        let interests_open = self.newsfeed.compact_interests == CompactInterestsDrawer::Open;
        let folders: Vec<(i32, String)> = self
            .session()
            .map(|s| {
                s.chat_list
                    .chat_folders
                    .iter()
                    .map(|f| (f.id, f.name.clone()))
                    .collect()
            })
            .unwrap_or_default();

        let for_you_btn = {
            let b = Button::new("newsfeed-compact-for-you-btn")
                .label(tr(keys::Q_NEWSFEED_TAB_FOR_YOU))
                .xsmall()
                .rounded_full();
            if for_you_active {
                b.primary()
            } else {
                b.outline()
            }
            .on_click(cx.listener(|this, _, _, cx| {
                this.switch_newsfeed_tab(NewsfeedTab::ForYou, cx);
            }))
        };
        let channels_btn = {
            let b = Button::new("newsfeed-compact-channels-btn")
                .label(tr(keys::FILTERS_TYPE_CHANNELS))
                .xsmall()
                .rounded_full();
            if channels_active {
                b.primary()
            } else {
                b.outline()
            }
            .on_click(cx.listener(|this, _, _, cx| {
                this.switch_newsfeed_tab(NewsfeedTab::Channels { folder_id: 0 }, cx);
            }))
        };
        let interests_btn = {
            let b = Button::new("newsfeed-compact-interests-btn")
                .label(tr(keys::Q_NEWSFEED_INTERESTS))
                .xsmall()
                .rounded_full();
            if interests_open {
                b.primary()
            } else {
                b.outline()
            }
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_compact_newsfeed_interests(cx);
            }))
        };

        let mut pills = div()
            .id("newsfeed-compact-pills")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .overflow_x_scroll()
            .child(
                div()
                    .id("newsfeed-compact-for-you")
                    .debug_selector(|| "newsfeed-compact-for-you".into())
                    .test_support()
                    .flex_none()
                    .child(for_you_btn),
            )
            .child(
                div()
                    .id("newsfeed-compact-channels")
                    .debug_selector(|| "newsfeed-compact-channels".into())
                    .test_support()
                    .flex_none()
                    .child(channels_btn),
            );
        for (fid, name) in folders {
            let active = active_tab == (NewsfeedTab::Channels { folder_id: fid });
            let b = Button::new(format!("newsfeed-compact-folder-btn-{fid}"))
                .label(name)
                .xsmall()
                .rounded_full();
            let b = if active { b.primary() } else { b.outline() };
            pills = pills.child(div().flex_none().child(b.on_click(cx.listener(
                move |this, _, _, cx| {
                    this.select_newsfeed_folder(fid, cx);
                },
            ))));
        }
        let pills_row = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(pills)
            .child(
                div()
                    .id("newsfeed-compact-interests")
                    .debug_selector(|| "newsfeed-compact-interests".into())
                    .test_support()
                    .flex_none()
                    .child(interests_btn),
            );

        let search_value = self.newsfeed.search_input.read(cx).value().to_string();
        let search_has_text = !search_value.trim().is_empty();
        let submit_text = search_value.clone();
        let search_row = div()
            .id("newsfeed-compact-search")
            .debug_selector(|| "newsfeed-compact-search".into())
            .test_support()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.newsfeed.search_input).cleanable(true)),
            )
            .child(
                Button::new("newsfeed-compact-search-submit")
                    .icon(IconName::Search)
                    .small()
                    .ghost()
                    .disabled(!search_has_text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.submit_newsfeed_search(&submit_text, cx);
                    })),
            );

        let m = self.shape();
        let bar = div()
            .id("newsfeed-compact-controls")
            .debug_selector(|| "newsfeed-compact-controls".into())
            .test_support()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(m.sidebar_gap))
            .px(px(m.header_side_padding))
            .py(px(m.header_vertical_padding))
            .bg(theme.sidebar)
            .child(pills_row)
            .child(search_row);

        self.bar_frame(bar, BarLine::Under, cx).into_any_element()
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
        sample: &TransitionSample,
        list_gap: Pixels,
        cx: &mut Context<Self>,
    ) -> (
        AnyElement,
        Vec<ParsedMessage>,
        Vec<SponsoredMessage>,
        Option<(i32, ParsedMessage)>,
    ) {
        let theme = cx.theme();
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
                            sample,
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
                                        sample,
                                        &mut visible_msgs,
                                        cx,
                                    )
                                {
                                    col = col.child(el);
                                }
                            }
                            InterleavedSlot::Sponsored(ad_ix) => {
                                if let Some(ad) = ads.as_ref().and_then(|a| a.messages.get(ad_ix)) {
                                    viewed_ads.push(ad.clone());
                                    col = col
                                        .child(self.render_newsfeed_sponsored_card(ad, sample, cx));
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
        sample: &TransitionSample,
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
                self.render_newsfeed_post_card(
                    std::slice::from_ref(message.as_ref()),
                    rec,
                    sample,
                    cx,
                )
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
                self.render_newsfeed_post_card(messages, rec, sample, cx)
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
        sample: &TransitionSample,
        list_gap: Pixels,
        cx: &mut Context<Self>,
    ) -> (
        AnyElement,
        Vec<ParsedMessage>,
        Vec<SponsoredMessage>,
        Option<(i32, ParsedMessage)>,
    ) {
        let theme = cx.theme();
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
                            if let Some(el) = self.render_newsfeed_post_card(
                                std::slice::from_ref(msg),
                                None,
                                sample,
                                cx,
                            ) {
                                col = col.child(el);
                            }
                        }
                    }
                    InterleavedSlot::Sponsored(ad_ix) => {
                        if let Some(ad) = ads.as_ref().and_then(|a| a.messages.get(ad_ix)) {
                            viewed_ads.push(ad.clone());
                            col = col.child(self.render_newsfeed_sponsored_card(ad, sample, cx));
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
