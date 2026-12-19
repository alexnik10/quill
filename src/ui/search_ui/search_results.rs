//! Methods moved out of `search_ui.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::chat_list_keys::SearchRow;
use crate::ui::menu_states::ChatMenuState;
use quill::lang::{keys, tr, tr_with};
use std::collections::HashSet;

impl QuillApp {
    pub(in crate::ui) fn search_results(
        &mut self,
        focus_visible: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // The keys walk the results in the order this frame draws them.
        self.chat_list.keys.begin_search_rows();
        let session = self.session();
        let status = session
            .map(|s| s.search.search.status())
            .unwrap_or(SearchStateView::Closed);
        let recents = session.is_some_and(|s| s.search.search.is_recents());
        let query = session
            .map(|s| s.search.search.query.clone())
            .unwrap_or_default();
        let chat_ids: Vec<ChatId> = session
            .map(|s| s.search.search.merged_chat_ids())
            .unwrap_or_default();
        let tab = session.map_or(SearchTab::Chats, |s| {
            SearchTab::of(&s.search.search.filters)
        });
        let public_scope = session.is_some_and(|s| {
            s.search.search.filters.scope() == SearchScope::PublicPosts && !recents
        });
        let apps_scope = tab == SearchTab::Apps;
        // The Channels tab lists its channels until a query is typed; the
        // media tabs list their kind of message from every chat.
        let channels_idle = tab == SearchTab::Channels && query.trim().is_empty();
        // Photos, Videos and Voice list everything whatever is typed.
        let browsing_media = tab.is_media() && (query.trim().is_empty() || !tab.takes_query());
        let show_chats = matches!(tab, SearchTab::Chats | SearchTab::Channels) && !channels_idle;
        let show_messages = !matches!(tab, SearchTab::Apps | SearchTab::Downloads)
            && !channels_idle
            && !(tab == SearchTab::Posts && query.trim().is_empty());
        let limits_exceeded = session.is_some_and(|s| s.search.search.public_limits_exceeded());
        let mut seen: HashSet<SearchRow> = HashSet::new();
        let messages: Vec<(ChatId, MessageId, String, String, i32, bool)> = session
            .map(|s| {
                s.search
                    .search
                    .messages
                    .iter()
                    .filter(|hit| {
                        tab.media_tab().is_some()
                            || seen.insert(SearchRow::Message(hit.chat_id, hit.message_id))
                    })
                    .map(|hit| {
                        let title = s.chat_title_for_id(hit.chat_id);
                        let saved = s.is_saved_messages(hit.chat_id);
                        (
                            hit.chat_id,
                            hit.message_id,
                            title,
                            hit.preview.clone(),
                            hit.date,
                            saved,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let chats: Vec<(ChatId, String, String, bool)> = session
            .map(|s| {
                chat_ids
                    .into_iter()
                    .map(|id| {
                        let title = s.chat_title_for_id(id);
                        let preview = s
                            .chats
                            .get(&id.0)
                            .map(|chat| chat.sidebar_preview())
                            .unwrap_or_default();
                        (id, title, preview, s.is_saved_messages(id))
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Phase 7.2: `searchPublicChats` hits (public username/title lookup).
        // TDLib excludes known chats from these results, so they are shown
        // as their own section rather than merged into `Chats`.
        let public_chats: Vec<(ChatId, String, String, bool)> = session
            .map(|s| {
                s.search
                    .search
                    .public_only_chat_ids()
                    .iter()
                    .map(|id| {
                        let title = s.chat_title_for_id(*id);
                        let preview = s
                            .chats
                            .get(&id.0)
                            .map(|chat| chat.sidebar_preview())
                            .unwrap_or_default();
                        (*id, title, preview, s.is_saved_messages(*id))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let only_channels =
            |rows: Vec<(ChatId, String, String, bool)>| -> Vec<(ChatId, String, String, bool)> {
                if tab != SearchTab::Channels {
                    return rows;
                }
                rows.into_iter()
                    .filter(|(id, ..)| {
                        session
                            .and_then(|s| s.chats.get(&id.0))
                            .is_some_and(|chat| chat.is_channel())
                    })
                    .collect()
            };
        let chats: Vec<_> = only_channels(chats)
            .into_iter()
            .filter(|(id, ..)| seen.insert(SearchRow::Chat(*id)))
            .collect();
        let public_chats: Vec<_> = only_channels(public_chats)
            .into_iter()
            .filter(|(id, ..)| seen.insert(SearchRow::PublicChat(*id)))
            .collect();
        let first_row = if recents && tab == SearchTab::Chats {
            session
                .and_then(|s| {
                    quill::top_people::top_people(s)
                        .first()
                        .map(|person| SearchRow::Top(person.chat_id))
                })
                .or_else(|| chats.first().map(|(id, ..)| SearchRow::Chat(*id)))
        } else if channels_idle {
            session.and_then(|s| {
                let mut joined: Vec<_> = s
                    .chats
                    .values()
                    .filter(|chat| chat.is_channel() && chat.in_main_list())
                    .collect();
                joined.sort_by_key(|chat| std::cmp::Reverse(chat.order()));
                joined
                    .first()
                    .map(|chat| SearchRow::Chat(chat.id))
                    .or_else(|| {
                        s.search
                            .search
                            .tabs
                            .recommended
                            .data()
                            .into_iter()
                            .flatten()
                            .find(|id| s.chats.contains_key(&id.0))
                            .copied()
                            .map(SearchRow::Chat)
                    })
            })
        } else if show_chats && !chats.is_empty() {
            chats.first().map(|(id, ..)| SearchRow::Chat(*id))
        } else if show_chats && !public_chats.is_empty() {
            public_chats
                .first()
                .map(|(id, ..)| SearchRow::PublicChat(*id))
        } else if show_messages && !messages.is_empty() {
            if let Some(media) = tab.media_tab() {
                session.and_then(|s| {
                    s.search
                        .search
                        .media_rows(media)
                        .first()
                        .map(|row| SearchRow::Message(row.chat_id, row.message_id))
                })
            } else {
                messages
                    .first()
                    .map(|(chat_id, message_id, ..)| SearchRow::Message(*chat_id, *message_id))
            }
        } else {
            None
        };
        let has_results = !chats.is_empty() || !public_chats.is_empty() || !messages.is_empty();
        // Only states the results don't already show: still loading with
        // nothing yet, nothing found, failure.
        let hint = match status {
            _ if apps_scope || channels_idle || tab == SearchTab::Downloads => String::new(),
            _ if tab == SearchTab::Posts && query.trim().is_empty() => tab.idle_hint().to_string(),
            SearchStateView::Idle if tab != SearchTab::Chats => tab.idle_hint().to_string(),
            SearchStateView::Idle if recents && has_results => String::new(),
            SearchStateView::Idle if query.trim().is_empty() => tab.idle_hint().to_string(),
            // Typed, waiting for the debounce: the search is on its way.
            SearchStateView::Idle if has_results => String::new(),
            SearchStateView::Idle => {
                tr_with(keys::Q_CHAT_SEARCHING_3, &[("query", &query.to_string())])
            }
            SearchStateView::Searching if has_results => String::new(),
            SearchStateView::Searching if recents => {
                tr(keys::Q_CHAT_LOADING_RECENT_CHATS).to_string()
            }
            SearchStateView::Searching if browsing_media => tr(keys::Q_CHAT_LOADING_2).to_string(),
            SearchStateView::Searching => {
                tr_with(keys::Q_CHAT_SEARCHING_3, &[("query", &query.to_string())])
            }
            SearchStateView::Empty if browsing_media => tab.idle_hint().to_string(),
            SearchStateView::Empty if tab == SearchTab::Channels => tr_with(
                keys::Q_CHAT_NO_CHANNELS_MATCH,
                &[("query", &query.to_string())],
            ),
            SearchStateView::Empty if tab.is_media() => tr_with(
                keys::Q_CHAT_NOTHING_MATCHES,
                &[("query", &query.to_string())],
            ),
            SearchStateView::Ready => String::new(),
            SearchStateView::Empty if public_scope && limits_exceeded => {
                tr(keys::Q_CHAT_THE_FREE_DAILY_LIMIT_FOR).to_string()
            }
            SearchStateView::Empty if public_scope => tr_with(
                keys::Q_CHAT_NO_PUBLIC_POSTS_MATCH,
                &[("query", &query.to_string())],
            ),
            SearchStateView::Empty => tr_with(
                keys::Q_CHAT_NO_CHATS_OR_MESSAGES_MATCH,
                &[("query", &query.to_string())],
            ),
            SearchStateView::Failed => tr(keys::Q_CHAT_SEARCH_FAILED).to_string(),
            SearchStateView::Closed => String::new(),
        };
        let chat_heading = if recents {
            tr(keys::Q_CHAT_RECENT)
        } else {
            tr(keys::RECENT_CHATS)
        };
        let message_heading = if public_scope {
            tr(keys::SEARCH_TAB_PUBLIC_POSTS)
        } else {
            tr(keys::Q_CHAT_MESSAGES)
        };
        let confirm = session.and_then(|s| s.search.search.confirm.clone());
        let messages_empty = messages.is_empty();
        // A new query, tab or filter starts the list from its top.
        if let Some(search) = session.map(|s| &s.search.search) {
            if self.search_ui.seen_epoch.get() != search.epoch {
                self.search_ui.seen_epoch.set(search.epoch);
                self.search_ui
                    .results_scroll
                    .set_offset(point(px(0.), px(0.)));
            }
            // Infinite scroll: look again once this frame is laid out, so a
            // page that left the list short of the viewport asks for more.
            let tabs = &search.tabs;
            if tabs.has_more() && !tabs.loading_more() && !tabs.more_failed() {
                self.defer_screen(cx, move |this, cx| {
                    this.maybe_load_more_search(cx);
                });
            }
        }
        // Resolve deferred `Down`-on-closed-field row-0 highlight before any
        // row emits `aria_active_descendant_for`.
        self.reconcile_search_initial_focus(first_row, window, cx);
        let search_gap = self.density().search_gap;
        let sidebar_gap = self.density().sidebar_gap;
        let bar = self.search_filter_bar(cx);
        let body = div()
            .id("search-results-body")
            .flex()
            .flex_col()
            .gap(px(sidebar_gap))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.search_ui.results_scroll)
            .on_scroll(cx.listener(|this, _, _, cx| {
                if this
                    .session()
                    .is_some_and(|s| s.search.search.tabs.has_more())
                {
                    this.notify_sidebar(cx);
                }
            }))
            .when(tab == SearchTab::Posts, |this| {
                this.children(self.posts_quota_line(cx))
                    .children(self.posts_paid_block(cx))
            })
            .when(tab == SearchTab::Downloads, |this| {
                this.child(self.search_downloads_block(&query, window.can_preview_files(), cx))
            })
            .when(channels_idle, |this| {
                this.children(self.channels_tab_block(&mut seen, window, cx))
            })
            .when(apps_scope, |this| {
                this.child(self.apps_tab_block(&query, cx))
            })
            .when_some(
                (recents && tab == SearchTab::Chats)
                    .then(|| self.frequent_contacts(&mut seen, window, cx))
                    .flatten(),
                |this, strip| this.child(strip),
            )
            .when_some(confirm, |this, confirm| {
                this.child(self.search_confirm_row(confirm, cx))
            })
            .when_some(self.search_community_filter_chips(cx), |this, chips| {
                this.child(chips)
            })
            .when(!hint.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(hint),
                )
            })
            .when(!chats.is_empty() && show_chats, |this| {
                let keys: Vec<SearchRow> =
                    chats.iter().map(|(id, ..)| SearchRow::Chat(*id)).collect();
                let first_key = keys.first().copied();
                let count = chats.len();
                let mut list = div()
                    .on_children_prepainted(self.chat_list.keys.tiles_bounds_recorder(keys))
                    .id("search-chats-list")
                    .role(gpui_kit::Role::ListBox)
                    .aria_label(chat_heading)
                    .aria_size_of_set(count)
                    .flex()
                    .flex_col()
                    .gap(px(search_gap));
                let m = self.density();
                for (index, (id, title, preview, saved)) in chats.into_iter().enumerate() {
                    let photo = self.chat_photo_for_row(id);
                    let a11y_label = self.search_chat_a11y_label(id, &title, &preview, saved);
                    let row = search_result_row(
                        ("search-chat", id.0 as u64),
                        title,
                        preview,
                        None,
                        &query,
                        photo,
                        saved,
                        self.list_row_corners(cx),
                        m,
                        cx,
                        move |this, window, cx| {
                            this.select_search_chat(id, window, cx);
                            this.focus_clicked_chat(id, window, cx);
                        },
                    )
                    .aria_label(a11y_label)
                    .a11y_tag(quill::agent::ui_driver::redact::chat_tag(id.0))
                    .when(recents, |row| {
                        row.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.message_ui
                                    .menu
                                    .open_row(ChatMenuState::recent_search(id, event.position));
                                cx.notify();
                            }),
                        )
                    });
                    let row =
                        self.chat_search_nav_row(row, SearchRow::Chat(id), index + 1, window, cx);
                    list = list.child(if recents {
                        // tdesktop: mouse-only "Remove from Recent" on each
                        // entry (excluded from AccessKit and Tab; keyboard
                        // users use Shift+F10 / Cmd+\ on the row).
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().child(row))
                            .child(
                                Button::new(("search-recent-remove", id.0 as u64))
                                    .icon(gpui_kit::assets::IconName::X)
                                    .ghost()
                                    .xsmall()
                                    .role(None)
                                    .tab_stop(false)
                                    .tooltip(tr(keys::Q_CHAT_REMOVE_FROM_RECENT_2))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.remove_recent_search(id, cx);
                                    })),
                            )
                            .into_any_element()
                    } else {
                        row.into_any_element()
                    });
                }
                let block = div()
                    .when_some(first_key, |block, first| {
                        block.on_children_prepainted(
                            self.chat_list.keys.heading_bounds_recorder(first),
                        )
                    })
                    .id("search-chats")
                    .flex()
                    .flex_col()
                    .gap(px(search_gap))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .id("search-chats-heading")
                                    .role(gpui_kit::Role::Heading)
                                    .aria_label(chat_heading)
                                    .text_xs()
                                    .font_semibold()
                                    .child(chat_heading),
                            )
                            // Slice CL2: "Clear" on the Recent heading —
                            // `clearRecentlyFoundChats` (TGX
                            // `SearchManager.clearRecentlyFoundChats`).
                            .when(recents, |this| {
                                this.child(
                                    Button::new("clear-search-recents")
                                        .label(tr(keys::Q_CHAT_CLEAR))
                                        .ghost()
                                        .with_size(self.control_size())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_search_prompt(
                                                Some(SearchConfirm::ClearRecents),
                                                cx,
                                            );
                                        })),
                                )
                            }),
                    )
                    .child(list);
                this.child(block)
            })
            .when_some(self.story_search_section(&query, cx), |this, section| {
                this.child(section)
            })
            .when(!public_chats.is_empty() && show_chats, |this| {
                let keys: Vec<SearchRow> = public_chats
                    .iter()
                    .map(|(id, ..)| SearchRow::PublicChat(*id))
                    .collect();
                let first_key = keys.first().copied();
                let count = public_chats.len();
                let mut list = div()
                    .on_children_prepainted(self.chat_list.keys.tiles_bounds_recorder(keys))
                    .id("search-public-chats-list")
                    .role(gpui_kit::Role::ListBox)
                    .aria_label(tr(keys::Q_CHAT_PUBLIC_CHATS))
                    .aria_size_of_set(count)
                    .flex()
                    .flex_col()
                    .gap(px(search_gap));
                let m = self.density();
                for (index, (id, title, preview, saved)) in public_chats.into_iter().enumerate() {
                    let photo = self.chat_photo_for_row(id);
                    let a11y_label = self.search_chat_a11y_label(id, &title, &preview, saved);
                    let row = search_result_row(
                        ("search-public-chat", id.0 as u64),
                        title,
                        preview,
                        None,
                        &query,
                        photo,
                        saved,
                        self.list_row_corners(cx),
                        m,
                        cx,
                        move |this, window, cx| {
                            this.select_search_chat(id, window, cx);
                            this.focus_clicked_chat(id, window, cx);
                        },
                    )
                    .aria_label(a11y_label)
                    .a11y_tag(quill::agent::ui_driver::redact::chat_tag(id.0));
                    list = list.child(self.chat_search_nav_row(
                        row,
                        SearchRow::PublicChat(id),
                        index + 1,
                        window,
                        cx,
                    ));
                }
                let block = div()
                    .when_some(first_key, |block, first| {
                        block.on_children_prepainted(
                            self.chat_list.keys.heading_bounds_recorder(first),
                        )
                    })
                    .id("search-public-chats")
                    .flex()
                    .flex_col()
                    .gap(px(search_gap))
                    .child(
                        div()
                            .id("search-public-chats-heading")
                            .role(gpui_kit::Role::Heading)
                            .aria_label(tr(keys::Q_CHAT_PUBLIC_CHATS))
                            .text_xs()
                            .font_semibold()
                            .child(tr(keys::Q_CHAT_PUBLIC_CHATS)),
                    )
                    .child(list);
                this.child(block)
            })
            .when(!messages.is_empty() && show_messages, |this| {
                if let Some(media) = tab.media_tab() {
                    return this.children(self.search_media_block(
                        media,
                        tab.label(),
                        &mut seen,
                        window,
                        cx,
                    ));
                }
                let keys: Vec<SearchRow> = messages
                    .iter()
                    .map(|(chat_id, message_id, ..)| SearchRow::Message(*chat_id, *message_id))
                    .collect();
                let first_key = keys.first().copied();
                let count = messages.len();
                let mut list = div()
                    .on_children_prepainted(self.chat_list.keys.tiles_bounds_recorder(keys))
                    .id("search-messages-list")
                    .role(gpui_kit::Role::ListBox)
                    .aria_label(message_heading)
                    .aria_size_of_set(count)
                    .flex()
                    .flex_col()
                    .gap(px(search_gap));
                let m = self.density();
                for (index, (chat_id, message_id, title, preview, date, saved)) in
                    messages.into_iter().enumerate()
                {
                    let photo = self.chat_photo_for_row(chat_id);
                    let a11y_label = self.search_message_a11y_label(&title, &preview, date, saved);
                    let row = search_result_row(
                        super::search_hit_id("search-msg", chat_id, message_id),
                        title,
                        preview,
                        Some(date),
                        &query,
                        photo,
                        saved,
                        self.list_row_corners(cx),
                        m,
                        cx,
                        move |this, window, cx| {
                            this.select_search_message(chat_id, message_id, window, cx);
                            this.focus_clicked_chat(chat_id, window, cx);
                        },
                    )
                    .aria_label(a11y_label)
                    .a11y_tag(quill::agent::ui_driver::redact::chat_tag(chat_id.0));
                    list = list.child(self.chat_search_nav_row(
                        row,
                        SearchRow::Message(chat_id, message_id),
                        index + 1,
                        window,
                        cx,
                    ));
                }
                let block = div()
                    .when_some(first_key, |block, first| {
                        block.on_children_prepainted(
                            self.chat_list.keys.heading_bounds_recorder(first),
                        )
                    })
                    .id("search-messages")
                    .flex()
                    .flex_col()
                    .gap(px(search_gap))
                    .child(
                        div()
                            .id("search-messages-heading")
                            .role(gpui_kit::Role::Heading)
                            .aria_label(message_heading)
                            .text_xs()
                            .font_semibold()
                            .child(message_heading),
                    )
                    .child(list);
                this.child(block)
            })
            .when(!messages_empty && show_messages, |this| {
                this.children(self.search_load_more_row(cx))
            });
        div()
            .id("search-results")
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::PART_RESULTS)
            .relative()
            .flex()
            .flex_col()
            .gap(px(sidebar_gap))
            .flex_1()
            .min_h_0()
            .rounded_md()
            .when(focus_visible, |this| this.focus_ring_style(window, cx))
            .on_mouse_move(cx.listener(|this, _, _, cx| this.chat_list_mouse_moved(cx)))
            .children(bar)
            .child(body)
    }
}
