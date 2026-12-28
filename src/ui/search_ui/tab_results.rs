//! What the tabs of the global search list below the strip: the Channels
//! tab's joined and similar channels, the media tabs' rows (the
//! shared-media list's anatomy, across every chat), the Posts tab's quota
//! and the "Load more" row of a paged list.

use super::*;
use crate::ui::chat_list_keys::SearchRow;
use crate::ui::chat_row::RowTextStyle;
use crate::ui::line_room::LineRoom;
use crate::ui::scroll_load::scrolled_near_end;
use crate::ui::status_note::StatusNote;
use quill::agent::ui_driver::redact;
use quill::lang::{keys, tr, tr_with, trn};
use quill::state::{SearchConfirm, SearchMediaRow, SharedMediaTab, media_month_starts};
use std::collections::HashSet;

/// tdesktop `kCollapsedChannelsCount`.
pub(super) const COLLAPSED_CHANNELS: usize = 5;

/// Joined main-list channels ordered like the Channels tab (`order` descending).
pub(super) fn joined_channel_ids(session: &Session) -> Vec<ChatId> {
    let mut joined: Vec<_> = session
        .chats
        .values()
        .filter(|chat| chat.is_channel() && chat.in_main_list())
        .collect();
    joined.sort_by_key(|chat| std::cmp::Reverse(chat.order()));
    joined.into_iter().map(|chat| chat.id).collect()
}

/// A row of controls inside the results list that names no chat ("Show
/// more", "Load more"): the UI driver's redaction keeps it, where an
/// untagged row in the list would go (`redact::CONTROLS`).
fn list_controls(
    id: &'static str,
    keys: &crate::ui::chat_list_keys::ChatListKeys,
    row: SearchRow,
) -> Stateful<Div> {
    div()
        .on_children_prepainted(keys.tiles_bounds_recorder(vec![row]))
        .id(id)
        .flex()
        .role(gpui_kit::Role::Group)
        .a11y_tag(redact::CONTROLS)
}

impl QuillApp {
    /// Channels tab on an empty field: the channels you joined (five, then
    /// "Show more") and the recommended ones (`getRecommendedChats`).
    pub(super) fn channels_tab_block(
        &self,
        seen: &mut HashSet<SearchRow>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let joined = joined_channel_ids(session);
        let total = joined.len();
        let expanded = self.search_ui.channels_expanded;
        let shown = if expanded {
            total
        } else {
            total.min(COLLAPSED_CHANNELS)
        };
        let joined_rows: Vec<(ChatId, String, String)> = joined
            .iter()
            .take(shown)
            .filter_map(|id| session.chats.get(&id.0))
            .filter(|chat| seen.insert(SearchRow::Chat(chat.id)))
            .map(|chat| (chat.id, chat.title.clone(), chat.sidebar_preview()))
            .collect();
        let tabs = &session.search.search.tabs;
        let recommended: Vec<(ChatId, String, String)> = tabs
            .recommended
            .data()
            .into_iter()
            .flatten()
            .filter(|id| !joined.contains(*id))
            .filter_map(|id| session.chats.get(&id.0))
            .filter(|chat| seen.insert(SearchRow::Chat(chat.id)))
            .map(|chat| (chat.id, chat.title.clone(), chat.sidebar_preview()))
            .collect();
        let loading = tabs.recommended.is_loading();
        let muted = cx.theme().muted_foreground;
        let section = |id: &'static str,
                       heading_id: &'static str,
                       list_id: &'static str,
                       prefix: &'static str,
                       heading: &'static str,
                       rows: Vec<(ChatId, String, String)>,
                       cx: &mut Context<Self>| {
            let keys: Vec<SearchRow> = rows.iter().map(|(id, ..)| SearchRow::Chat(*id)).collect();
            let first_key = keys.first().copied();
            let count = rows.len();
            let shape = self.shape();
            let gap = px(shape.search_result_gap);
            let mut list = div()
                .on_children_prepainted(self.chat_list.keys.tiles_bounds_recorder(keys))
                .id(list_id)
                .role(gpui_kit::Role::ListBox)
                .aria_label(heading)
                .aria_size_of_set(count)
                .flex()
                .flex_col()
                .gap(gap);
            for (index, (chat_id, title, preview)) in rows.into_iter().enumerate() {
                let photo = self.chat_photo_for_row(chat_id);
                let a11y_label = self.search_chat_a11y_label(chat_id, &title, &preview, false);
                let row = search_result_row(
                    (prefix, chat_id.0 as u64),
                    title,
                    preview,
                    None,
                    "",
                    photo,
                    false,
                    self.list_row_corners(cx),
                    &shape,
                    cx,
                    move |this, window, cx| {
                        this.select_search_chat(chat_id, window, cx);
                        this.focus_clicked_chat(chat_id, window, cx);
                    },
                )
                .aria_label(a11y_label)
                .a11y_tag(redact::chat_tag(chat_id.0));
                list = list.child(self.chat_search_nav_row(
                    row,
                    SearchRow::Chat(chat_id),
                    index + 1,
                    window,
                    cx,
                ));
            }
            div()
                .when_some(first_key, |block, first| {
                    block.on_children_prepainted(self.chat_list.keys.heading_bounds_recorder(first))
                })
                .id(id)
                .flex()
                .flex_col()
                .gap(gap)
                .child(
                    div()
                        .id(heading_id)
                        .role(gpui_kit::Role::Heading)
                        .aria_label(heading)
                        .text_xs()
                        .font_semibold()
                        .child(heading),
                )
                .child(list)
        };
        let mut tab = div()
            .id("search-channels")
            .flex()
            .flex_col()
            .gap(px(self.shape().sidebar_gap));
        if !joined_rows.is_empty() {
            let mut block = section(
                "search-channels-joined",
                "search-channels-joined-heading",
                "search-channels-joined-list",
                "search-channel",
                tr(keys::Q_CHAT_CHANNELS_YOU_JOINED),
                joined_rows,
                cx,
            );
            if total > COLLAPSED_CHANNELS && seen.insert(SearchRow::ChannelsToggle) {
                let label = if expanded {
                    tr(keys::Q_CHAT_SHOW_LESS)
                } else {
                    tr(keys::Q_CHAT_SHOW_MORE)
                };
                let toggle = self.chat_search_nav_button(
                    SearchNavButton::new("search-channels-more", label, SearchRow::ChannelsToggle)
                        .with_size(self.control_size().smaller()),
                    |this, _, _, cx| {
                        this.search_ui.channels_expanded = !this.search_ui.channels_expanded;
                        this.notify_sidebar(cx);
                    },
                    window,
                    cx,
                );
                block = block.child(
                    list_controls(
                        "search-channels-controls",
                        &self.chat_list.keys,
                        SearchRow::ChannelsToggle,
                    )
                    .child(toggle),
                );
            }
            tab = tab.child(block);
        }
        if !recommended.is_empty() {
            tab = tab.child(section(
                "search-channels-similar",
                "search-channels-similar-heading",
                "search-channels-similar-list",
                "search-channel-similar",
                tr(keys::Q_CHAT_SIMILAR_CHANNELS),
                recommended,
                cx,
            ));
        } else if loading {
            tab = tab.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::Q_CHAT_LOADING_SIMILAR_CHANNELS)),
            );
        } else if total == 0 {
            tab = tab.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::Q_CHAT_TYPE_TO_SEARCH_CHANNELS)),
            );
        }
        Some(tab.into_any_element())
    }

    /// The hits of a media tab as rows under month headers, like the
    /// shared-media list; a row opens the message in its chat.
    pub(super) fn search_media_block(
        &self,
        tab: SharedMediaTab,
        tab_label: &str,
        seen: &mut HashSet<SearchRow>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let rows: Vec<SearchMediaRow> = session
            .search
            .search
            .media_rows(tab)
            .into_iter()
            .filter(|row| seen.insert(SearchRow::Message(row.chat_id, row.message_id)))
            .collect();
        if rows.is_empty() {
            return None;
        }
        let starts = media_month_starts(&rows);
        let muted = cx.theme().muted_foreground;
        let mut block = div().id("search-media").flex().flex_col();
        let first_month_start = starts.first().map_or(rows.len(), |(start, _)| *start);
        if first_month_start > 0
            && let Some(undated) = rows.get(..first_month_start)
        {
            let keys: Vec<SearchRow> = undated
                .iter()
                .map(|row| SearchRow::Message(row.chat_id, row.message_id))
                .collect();
            let mut list = div()
                .on_children_prepainted(self.chat_list.keys.tiles_bounds_recorder(keys))
                .id("search-media-undated-list")
                .role(gpui_kit::Role::ListBox)
                .aria_label(tab_label.to_string())
                .aria_size_of_set(undated.len())
                .flex()
                .flex_col();
            for (offset, row) in undated.iter().enumerate() {
                let chat_title = session.chat_title_for_id(row.chat_id);
                list = list.child(self.search_media_row(
                    row.clone(),
                    chat_title,
                    offset + 1,
                    window,
                    cx,
                ));
            }
            block = block.child(list);
        }
        for (bucket_ix, (start, month)) in starts.iter().enumerate() {
            let end = starts.get(bucket_ix + 1).map_or(rows.len(), |(s, _)| *s);
            let Some(slice) = rows.get(*start..end) else {
                continue;
            };
            if slice.is_empty() {
                continue;
            }
            let keys: Vec<SearchRow> = slice
                .iter()
                .map(|row| SearchRow::Message(row.chat_id, row.message_id))
                .collect();
            let first_key = keys.first().copied();
            let month_title = month.title();
            let mut list = div()
                .on_children_prepainted(self.chat_list.keys.tiles_bounds_recorder(keys))
                .id(("search-media-month-list", *start as u64))
                .role(gpui_kit::Role::ListBox)
                .aria_label(month_title.clone())
                .aria_size_of_set(slice.len())
                .flex()
                .flex_col();
            for (offset, row) in slice.iter().enumerate() {
                let chat_title = session.chat_title_for_id(row.chat_id);
                list = list.child(self.search_media_row(
                    row.clone(),
                    chat_title,
                    offset + 1,
                    window,
                    cx,
                ));
            }
            block = block.child(
                div()
                    .when_some(first_key, |section, first| {
                        section.on_children_prepainted(
                            self.chat_list.keys.heading_bounds_recorder(first),
                        )
                    })
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(("search-media-month", *start as u64))
                            .role(gpui_kit::Role::Heading)
                            .aria_label(month_title.clone())
                            .px_2()
                            .pt_2()
                            .pb_1()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(month_title),
                    )
                    .child(list),
            );
        }
        Some(block.into_any_element())
    }

    fn search_media_row(
        &self,
        row: SearchMediaRow,
        chat_title: String,
        pos_in_set: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let SearchMediaRow {
            chat_id,
            message_id,
            kind,
            glyph,
            label,
            date,
        } = row;
        let stamp = (date > 0).then(|| {
            let now = quill::local_time::civil_local(quill::local_time::now_unix());
            quill::local_time::chat_list_stamp(
                &quill::local_time::civil_local(i64::from(date)),
                &now,
            )
        });
        let subtitle = match stamp {
            Some(stamp) => format!("{chat_title} · {stamp}"),
            None => chat_title.clone(),
        };
        let label = one_line_preview(&label);
        let a11y_label = self.search_media_a11y_label(chat_id, kind, &label, &chat_title, date);
        let m = self.shape();
        let sizes = m.result_sizes();
        let item = div()
            .id(super::search_hit_id(
                "search-media-item",
                chat_id,
                message_id,
            ))
            .flex()
            .items_center()
            .gap(px(m.chat_row_gap))
            .px(px(m.chat_row_side_padding))
            .py(px(m.search_result_vertical_padding))
            .rounded(self.list_row_corners(cx))
            .a11y_tag(redact::chat_tag(chat_id.0))
            .aria_label(a11y_label)
            .cursor_pointer()
            .pressable(cx.theme())
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.sidebar_overlay_blocked(window, cx) {
                    return;
                }
                this.select_search_message(chat_id, message_id, window, cx);
                this.focus_clicked_chat(chat_id, window, cx);
            }))
            .child(
                div()
                    .w(px(m.search_result_photo))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .text_lg()
                    .child(glyph),
            )
            .child(
                crate::ui::chat_row::text_column(&sizes)
                    .child(
                        div()
                            .truncate()
                            .row_text(sizes.name)
                            .line_room(sizes.name.size, sizes.line)
                            .child(label),
                    )
                    .child(
                        div()
                            .row_text(sizes.preview)
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(crate::ui::bidi_line::one_line_plain(subtitle)),
                    ),
            );
        self.chat_search_nav_row(
            item,
            SearchRow::Message(chat_id, message_id),
            pos_in_set,
            window,
            cx,
        )
    }

    /// The Posts tab's "N free searches left today".
    pub(super) fn posts_quota_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let limits = self.session()?.search.search.tabs.limits()?;
        Some(
            div()
                .id("search-posts-quota")
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(limits.quota_line())
                .into_any_element(),
        )
    }

    /// The foot of a paged list. Pages load as the list scrolls to its end
    /// ([`Self::maybe_load_more_search`]); this row only says a page is on
    /// its way, or offers a retry after a failed one.
    pub(super) fn search_load_more_row(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tabs = &self.session()?.search.search.tabs;
        if !tabs.has_more() {
            return None;
        }
        if tabs.more_failed() {
            let retry = self.chat_search_nav_button(
                SearchNavButton::new(
                    "search-load-more",
                    tr(keys::Q_CHAT_COULD_NOT_LOAD_MORE_TRY),
                    SearchRow::LoadMore,
                )
                .a11y_label(tr(keys::Q_CHAT_TRY_LOADING_MORE_SEARCH_RESULTS)),
                |this, _, _, cx| this.load_more_search_ui(cx),
                window,
                cx,
            );
            return Some(
                list_controls(
                    "search-load-more-controls",
                    &self.chat_list.keys,
                    SearchRow::LoadMore,
                )
                .justify_center()
                .py_1()
                .child(retry)
                .into_any_element(),
            );
        }
        if tabs.loading_more() {
            return Some(
                div()
                    .id("search-loading-more")
                    .flex()
                    .justify_center()
                    .py_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_CHAT_LOADING_2))
                    .into_any_element(),
            );
        }
        None
    }

    pub(super) fn load_more_search_ui(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && live.driver.load_more_search_results().is_err()
        {
            self.set_note(StatusNote::error(tr(
                keys::Q_CHAT_COULD_NOT_LOAD_MORE_RESULTS,
            )));
        }
        cx.notify();
    }

    /// Infinite scroll (tdesktop `updatePostsSearchVisibleRange` and the
    /// media lists): ask for the next page when the end of the results is
    /// within a screenful, or when a page left the list short of the
    /// viewport.
    pub(super) fn maybe_load_more_search(&mut self, cx: &mut Context<Self>) {
        let Some(tabs) = self.session().map(|s| &s.search.search.tabs) else {
            return;
        };
        if !tabs.has_more() || tabs.loading_more() || tabs.more_failed() {
            return;
        }
        // Not laid out yet: nothing to measure.
        if scrolled_near_end(&self.search_ui.results_scroll) {
            self.load_more_search_ui(cx);
        }
    }

    /// The Downloads tab: the download list (shared with the downloads
    /// panel), rows narrowed by the typed text.
    pub(super) fn search_downloads_block(
        &self,
        query: &str,
        can_preview: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = self.download_sections(query, can_preview, cx);
        let block = div().id("search-downloads").flex().flex_col();
        if rows.is_empty() {
            let text = if query.trim().is_empty() {
                tr(keys::Q_CHAT_NO_DOWNLOADS_YET).to_string()
            } else {
                tr_with(keys::Q_CHAT_NO_DOWNLOADS_MATCH, &[("trim", (query.trim()))])
            };
            return block
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(text),
                )
                .into_any_element();
        }
        block.children(rows).into_any_element()
    }

    /// Posts tab after the free searches: tdesktop's "Search for N Stars"
    /// button. It only opens the confirmation; Stars are spent when the
    /// user accepts it.
    pub(super) fn posts_paid_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let search = &session.search.search;
        if !search.public_limits_exceeded() || search.query.trim().is_empty() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        if !session.my_is_premium() {
            return Some(
                div()
                    .id("search-posts-premium")
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::Q_CHAT_SEARCHING_PUBLIC_POSTS_PAST_THE))
                    .into_any_element(),
            );
        }
        let limits = search.tabs.limits()?;
        if limits.star_count <= 0 {
            return None;
        }
        let unlock = limits.unlock_line();
        let price = limits.star_count;
        Some(
            div()
                .id("search-posts-paid")
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    Button::new("search-posts-paid-button")
                        .label(tr_with(
                            keys::Q_CHAT_SEARCH_FOR_2,
                            &[("star_count", &limits.star_count.to_string())],
                        ))
                        .small()
                        .accessibility_label(trn(keys::Q_SEARCH_A11Y_POSTS_PAID, limits.star_count))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.sidebar_overlay_blocked(window, cx) {
                                return;
                            }
                            let query = this
                                .session()
                                .map(|s| s.search.search.query.trim().to_string())
                                .unwrap_or_default();
                            this.set_search_prompt(
                                Some(SearchConfirm::PaidPostSearch { query, price }),
                                cx,
                            );
                        })),
                )
                .children(unlock.map(|line| div().text_xs().text_color(muted).child(line)))
                .into_any_element(),
        )
    }

    /// The confirmed paid search: the only request that spends Stars. Never
    /// for an agent driving the window (the sender refuses the request
    /// too, by its `star_count`).
    pub(super) fn search_public_posts_paid_ui(
        &mut self,
        query: &str,
        price: i64,
        cx: &mut Context<Self>,
    ) {
        if quill::agent::ui_driver::guard::refuse_if_injecting("pay for a public post search") {
            return;
        }
        if let Some(live) = self.live.as_mut()
            && live.driver.search_public_posts_paid(query, price).is_err()
        {
            self.set_note(StatusNote::error(tr(
                keys::Q_CHAT_COULD_NOT_SEARCH_PUBLIC_POSTS,
            )));
        }
        cx.notify();
    }
}
