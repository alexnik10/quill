//! Methods moved out of `search_ui.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::chrome::bars::BarLine;
use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr, tr_with};

/// The close button's slot beside the search field: the 8 px gap and the
/// kit's Small icon button (24 px, `size_6`).
const CLOSE_SLOT: f32 = 8. + 24.;

impl QuillApp {
    pub(in crate::ui) fn chat_search_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session();
        let status = session
            .map(|s| s.search.chat_search.status())
            .unwrap_or(SearchStateView::Closed);
        let query = session
            .map(|s| s.search.chat_search.query().to_owned())
            .unwrap_or_default();
        let position = session
            .map(|s| s.search.chat_search.position_label())
            .unwrap_or_default();
        let jump_note = session.map(chat_search_jump_note).unwrap_or_default();
        let list_shown = session.is_some_and(|s| s.search.chat_search.list_shown());
        let can_pick = session.is_some_and(|s| s.chat_search_can_pick_sender());
        let sender_label = session.and_then(|s| {
            s.search
                .chat_search
                .sender()
                .map(|sender| s.sender_label(sender))
        });
        let media = session
            .map(|s| s.search.chat_search.media())
            .unwrap_or_default();
        let picker = session.and_then(|s| s.search.chat_search.from_picker().cloned());
        let more_failed = session.is_some_and(|s| s.search.chat_search.more_failed());
        let hits: Vec<(MessageId, String, i32, bool)> = session
            .map(|s| {
                s.search
                    .chat_search
                    .hits()
                    .iter()
                    .enumerate()
                    .map(|(i, hit)| {
                        (
                            hit.message_id,
                            hit.preview.clone(),
                            hit.date,
                            s.search.chat_search.selected() == Some(i),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let subject = if !query.is_empty() {
            tr_with(keys::Q_CHAT_QUERY, &[("query", &query)])
        } else if let Some(name) = &sender_label {
            tr_with(keys::Q_CHAT_MESSAGES_FROM, &[("name", &name.to_string())])
        } else {
            media.label().to_lowercase()
        };
        let caption = match status {
            SearchStateView::Idle if query.is_empty() => {
                tr(keys::Q_CHAT_TYPE_TO_SEARCH_THIS_CHAT).to_string()
            }
            // Typed, waiting for the debounce: the search is on its way, so
            // say so instead of asking for typing that already happened.
            SearchStateView::Idle | SearchStateView::Searching => {
                tr_with(keys::Q_CHAT_SEARCHING, &[("subject", &subject.to_string())])
            }
            SearchStateView::Ready => {
                if jump_note.is_empty() {
                    tr_with(
                        keys::Q_CHAT_RESULTS_FOR,
                        &[("subject", &subject.to_string())],
                    )
                } else {
                    tr_with(
                        keys::Q_CHAT_RESULTS_FOR_2,
                        &[
                            ("subject", &subject.to_string()),
                            ("jump_note", jump_note.text()),
                        ],
                    )
                }
            }
            SearchStateView::Empty => tr_with(
                keys::Q_CHAT_NO_MESSAGES_MATCH,
                &[("subject", &subject.to_string())],
            ),
            SearchStateView::Failed => tr(keys::Q_CHAT_SEARCH_IN_CHAT_FAILED).to_string(),
            SearchStateView::Closed => String::new(),
        };
        let picker_open = picker.is_some();
        // A hashtag or cashtag: tdesktop's This chat / My messages / Public
        // posts tabs. "This chat" is where we are.
        let mut tag_chips = Vec::new();
        if let Some(tag) = tag_query(&query).filter(|_| !picker_open) {
            let tag = tag.to_string();
            tag_chips.push(
                self.filter_chip(
                    "chat-search-scope-chat",
                    tr(keys::SEARCH_TAB_THIS_CHAT),
                    true,
                    |_, _, _| {},
                    cx,
                )
                .into_any_element(),
            );
            for scope in SearchScope::ALL {
                let tag = tag.clone();
                tag_chips.push(
                    self.filter_chip(
                        ("chat-search-scope", scope as u64),
                        scope.label(),
                        false,
                        move |this, window, cx| this.search_tag_in_scope(&tag, scope, window, cx),
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        let mut media_chips = Vec::new();
        for kind in SearchMediaKind::ALL {
            media_chips.push(
                self.filter_chip(
                    ("chat-search-media", kind as u64),
                    kind.label(),
                    media == kind,
                    move |this, _, cx| this.chat_search_pick_media(kind, cx),
                    cx,
                )
                .into_any_element(),
            );
        }
        div()
            .id("chat-search")
            .px_3()
            .py_2()
            .map(|this| self.bar_frame(this, BarLine::Under, cx))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                // One row: field, position, older/newer, calendar, close.
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div().id("chat-search-field").flex_1().child(
                            crate::ui::chrome::list_parts::search_field(
                                Textarea::new(if picker_open {
                                    &self.search_ui.member_input
                                } else {
                                    &self.search_ui.chat_input
                                })
                                .aria_label(if picker_open {
                                    tr(keys::Q_CHAT_SEARCH_MEMBERS)
                                } else {
                                    tr(keys::Q_CHAT_SEARCH_THIS_CONVERSATION)
                                })
                                .h(px(36.))
                                .center_line(true),
                                self.chrome_metrics(),
                            ),
                        ),
                    )
                    .when(!position.is_empty() && !picker_open, |this| {
                        // tdesktop's counter is the list toggle
                        // (`BottomBar::_showList`).
                        let toggle = if list_shown {
                            tr(keys::Q_CHAT_HIDE_SEARCH_RESULTS)
                        } else {
                            tr(keys::Q_CHAT_SHOW_SEARCH_RESULTS)
                        };
                        this.child(
                            Button::new("chat-search-position")
                                .label(position)
                                .ghost()
                                .xsmall()
                                .selected(list_shown)
                                .tooltip(toggle)
                                .accessibility_label(toggle)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_chat_search_list(cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("chat-search-older")
                            .icon(gpui_kit::assets::IconName::ChevronUp)
                            .ghost()
                            .tooltip(tr(keys::Q_CHAT_OLDER_MATCH))
                            .accessibility_label(tr(keys::Q_CHAT_OLDER_MATCH))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat_search_older(cx);
                            })),
                    )
                    .child(
                        Button::new("chat-search-newer")
                            .icon(gpui_kit::assets::IconName::ChevronDown)
                            .ghost()
                            .tooltip(tr(keys::Q_CHAT_NEWER_MATCH))
                            .accessibility_label(tr(keys::Q_CHAT_NEWER_MATCH))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat_search_newer(cx);
                            })),
                    )
                    .child(
                        Button::new("chat-search-calendar")
                            .icon(gpui_kit::assets::IconName::Calendar)
                            .ghost()
                            .tooltip(tr(keys::Q_CHAT_JUMP_TO_DATE))
                            .accessibility_label(tr(keys::Q_CHAT_JUMP_TO_DATE))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_jump_date_ui(cx);
                            })),
                    )
                    .child(
                        Button::new("chat-search-close")
                            .icon(gpui_kit::assets::IconName::X)
                            .tooltip(tr(keys::Q_CHAT_CLOSE_SEARCH))
                            .accessibility_label(tr(keys::Q_CHAT_CLOSE_SEARCH))
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_chat_search_ui(window, cx);
                            })),
                    ),
            )
            .child(
                // Filters: who wrote it, what kind of message.
                div()
                    .id("chat-search-filters")
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .when(can_pick, |this| {
                        let label = sender_label.as_ref().map_or_else(
                            || tr(keys::Q_CHAT_FROM).to_string(),
                            |name| tr_with(keys::DLG_SEARCH_FROM, &[("user", &name.to_string())]),
                        );
                        this.child(self.filter_chip(
                            "chat-search-from",
                            &label,
                            sender_label.is_some() || picker_open,
                            |this, window, cx| {
                                if this
                                    .session()
                                    .is_some_and(|s| s.search.chat_search.sender().is_some())
                                {
                                    this.chat_search_pick_sender(None, window, cx);
                                } else {
                                    this.toggle_chat_search_picker(window, cx);
                                }
                            },
                            cx,
                        ))
                    })
                    .children(tag_chips)
                    .children(media_chips),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if picker_open { String::new() } else { caption }),
            )
            .when_some(picker, |this, picker| {
                this.child(self.chat_search_picker(&picker, cx))
            })
            .when(list_shown && !picker_open, |this| {
                let mut list = div().id("chat-search-hits").flex().flex_col().gap_1();
                for (message_id, preview, date, selected) in hits {
                    list = list.child(chat_search_hit_row(
                        message_id, preview, date, &query, selected, cx,
                    ));
                }
                this.child(list)
            })
            .when(more_failed && list_shown && !picker_open, |this| {
                this.child(
                    div()
                        .id("chat-search-more-failed")
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_CHAT_COULDN_T_LOAD_MESSAGES)),
                        )
                        .child(
                            Button::new("chat-search-more-retry")
                                .label(tr(keys::Q_CHAT_RETRY))
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.chat_search_retry_more(cx);
                                })),
                        ),
                )
            })
    }

    pub(in crate::ui) fn sync_search_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.pane_mode() != PaneMode::Ready {
            return;
        }
        if !self.search_is_open() && query.trim().is_empty() {
            return;
        }
        self.chat_list.keys.set_search_keyboard(None);
        if !self.search_is_open() {
            self.chat_list.leave_rows();
        }
        if let Some(live) = self.live.as_mut() {
            match live.driver.set_search_query(query) {
                Ok(SearchQueryOutcome::Sent(_)) => {
                    self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCHING_2)))
                }
                Ok(SearchQueryOutcome::Debounced { token }) => {
                    self.schedule_search_commit(token, cx);
                }
                Ok(SearchQueryOutcome::Unchanged) if query.trim().is_empty() => {
                    self.set_note(StatusNote::silent(tr(
                        keys::Q_CHAT_SEARCH_CHATS_AND_MESSAGES,
                    )));
                }
                Ok(SearchQueryOutcome::Unchanged) => {}
                Err(_) => self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH))),
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            let trimmed = query.trim();
            if session.search.search.is_open()
                && session.search.search.query == trimmed
                && !matches!(session.search.search.status(), SearchStateView::Closed)
            {
                cx.notify();
                return;
            }
            session.apply_local_search_filter(query);
        }
        cx.notify();
    }

    pub(in crate::ui) fn schedule_search_commit(&mut self, token: u64, cx: &mut Context<Self>) {
        self.search_ui.debounce.global = self.spawn_screen(cx, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                if let Some(live) = this.live.as_mut() {
                    match live.driver.commit_debounced_search(token) {
                        Ok(Some(_)) => {
                            this.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCHING_2)))
                        }
                        Ok(None) => {}
                        Err(_) => {
                            this.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH)))
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    /// Enter in the search field: open the selected result, else the
    /// first one (tdesktop `Widget::submit`). The chat list and its search
    /// are the main window's, so the result opens there.
    pub(in crate::ui) fn activate_first_search_result(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.in_window_scope(None, cx, |this, cx| {
            this.activate_first_search_result_in_main(window, cx)
        });
    }

    fn activate_first_search_result_in_main(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.search_is_open() {
            self.open_search_ui(window, cx);
            return;
        }
        if let Some(row) = self
            .chat_list
            .keys
            .search_selection()
            .or_else(|| self.chat_list.keys.search_order().into_iter().next())
        {
            self.open_search_row(row, window, cx);
            return;
        }
        let chat = self
            .session()
            .and_then(|session| session.search.search.merged_chat_ids().first().copied());
        let message = self.session().and_then(|session| {
            session
                .search
                .search
                .messages
                .first()
                .map(|hit| (hit.chat_id, hit.message_id))
        });
        if let Some(chat_id) = chat {
            self.select_search_chat(chat_id, window, cx);
        } else if let Some((chat_id, message_id)) = message {
            self.select_search_message(chat_id, message_id, window, cx);
        }
    }

    pub(in crate::ui) fn select_search_chat(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.agent_may_open(chat_id) {
            return;
        }
        if self
            .session()
            .is_some_and(|s| s.is_saved_messages(chat_id) && !s.chats.contains_key(&chat_id.0))
        {
            self.chat_list.keys.clear_search();
            if let Some(live) = self.live.as_mut() {
                live.driver.close_search();
            } else if let Some(session) = self.demo_session.as_mut() {
                session.close_search();
            }
            self.search_ui
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.open_saved_messages(window, cx);
            return;
        }
        if self.hold_move(MoveTo::Chat(chat_id), cx, move |this, window, cx| {
            this.select_search_chat(chat_id, window, cx)
        }) {
            return;
        }
        // A chat with a window of its own shows there; one asked for inside
        // a chat window shows in the main window.
        if self
            .route_chat_open(crate::ui::chat_window::ChatOpen::new(chat_id), cx)
            .is_none()
        {
            return;
        }
        let (text, reply, now_ms) = self.leaving_draft_parts(cx);
        let open = self.chat_open_at(chat_id, None);
        if let Some(live) = self.live.as_mut() {
            let opened = live
                .driver
                .select_search_chat_open(chat_id, open, text, reply, now_ms);
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match &opened {
                    Ok(_) => StatusNote::silent(tr(keys::Q_CHAT_CHAT_SELECTED)),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_OPEN_CHAT)),
                },
            );
            // The driver refused: the chat is not open, so the chat UI is
            // not entered and the search field keeps its text.
            if opened.is_err() {
                cx.notify();
                return;
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(prev) = session.open_chat_id()
                && prev != chat_id
            {
                let topic = session.open_draft_topic(prev);
                session.store_composer_draft(
                    prev,
                    topic,
                    crate::ui::drafts::demo_draft(text, reply),
                );
            }
            session.close_search();
            session.open_chat(chat_id);
            self.set_note(StatusNote::silent(tr(keys::Q_CHAT_CHAT_SELECTED)));
        }
        self.chat_list.keys.clear_search();
        self.enter_chat_ui(chat_id, cx);
        self.restore_open_draft(window, cx);
        self.search_ui
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub(in crate::ui) fn select_search_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.agent_may_open(chat_id) {
            return;
        }
        if self.hold_move(MoveTo::Chat(chat_id), cx, move |this, window, cx| {
            this.select_search_message(chat_id, message_id, window, cx)
        }) {
            return;
        }
        let open = crate::ui::chat_window::ChatOpen::new(chat_id).at(message_id);
        if self.route_chat_open(open, cx).is_none() {
            return;
        }
        let (text, reply, now_ms) = self.leaving_draft_parts(cx);
        // The found message wins over the chat's saved scroll position.
        let _ = self.chat_open_at(chat_id, Some(message_id));
        if let Some(live) = self.live.as_mut() {
            let opened = live
                .driver
                .select_search_message(chat_id, message_id, text, reply, now_ms);
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match &opened {
                    Ok(_) => StatusNote::silent(tr(keys::Q_CHAT_OPENED_CHAT)),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_OPEN_CHAT)),
                },
            );
            if opened.is_err() {
                cx.notify();
                return;
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(prev) = session.open_chat_id()
                && prev != chat_id
            {
                let topic = session.open_draft_topic(prev);
                session.store_composer_draft(
                    prev,
                    topic,
                    crate::ui::drafts::demo_draft(text, reply),
                );
            }
            session.promote_search_message(chat_id, message_id);
            session.close_search();
            session.open_chat(chat_id);
            self.set_note(StatusNote::silent(tr(keys::Q_CHAT_OPENED_CHAT)));
        }
        self.chat_list.keys.clear_search();
        self.enter_chat_ui(chat_id, cx);
        self.restore_open_draft(window, cx);
        self.search_ui
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Where the chat-list search field's motion stands this frame; asks
    /// the frame clock for the next one while it moves.
    pub(in crate::ui) fn search_field_frame(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> crate::ui::search_state::FieldFrame {
        let focused = self
            .search_ui
            .input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let frame = self.search_ui.field_motion.frame(
            focused,
            self.search_is_open(),
            self.frame.window_active.get() && crate::ui::surface_reveal::animate(cx),
            cx.background_executor().now(),
        );
        if frame.moving {
            self.request_animation_tick(60, cx);
        }
        frame
    }

    /// The folder strip above the search field, folding away as search
    /// opens (`motion.open`) and back as it closes, from the height it last
    /// had in full. Before it has been drawn once it shows or goes at once.
    pub(in crate::ui) fn folding_folder_strip(
        &self,
        strip: Div,
        motion: crate::ui::search_state::FieldFrame,
    ) -> Option<AnyElement> {
        let heights = self.search_ui.field_motion.strip_height.clone();
        let measured = div().relative().flex_none().child(strip).child(
            canvas(
                move |bounds, _, _| heights.set(Some(bounds.size.height)),
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        );
        if motion.open <= 0. {
            return Some(measured.into_any_element());
        }
        let full = self.search_ui.field_motion.strip_height.get()?;
        if motion.open >= 1. {
            return None;
        }
        let shown = 1. - motion.open;
        // The column's gap under the strip folds with it.
        let gap = px(self.density().sidebar_gap);
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .h(full * shown)
                .mb(-gap * motion.open)
                .opacity(shown)
                .child(measured)
                .into_any_element(),
        )
    }

    /// The chat list's search field, the story stack beside it and, while
    /// searching, the close button. The field's focus look and the close
    /// button glide in and out (`FieldMotion`).
    pub(in crate::ui) fn sidebar_search_field(
        &self,
        story_stack: Option<AnyElement>,
        motion: crate::ui::search_state::FieldFrame,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("sidebar-search")
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::PART_SEARCH)
            .flex()
            .items_center()
            .child(
                div()
                    .id("sidebar-search-field")
                    .key_context(crate::ui::chat_list_keys::CHAT_SEARCH_CONTEXT)
                    .flex_1()
                    .on_action(cx.listener(
                        |this, _: &gpui_kit::component::menu::ShowContextMenu, window, cx| {
                            if !this.open_highlighted_search_context_menu(window, cx) {
                                cx.propagate();
                            }
                        },
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            if !this.search_is_open() {
                                this.open_search_ui(window, cx);
                            }
                        }),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        if !this.search_is_open() {
                            this.open_search_ui(window, cx);
                        }
                    }))
                    .child(crate::ui::chrome::list_parts::search_field(
                        Textarea::new(&self.search_ui.input)
                            .role(gpui_kit::Role::SearchInput)
                            .aria_label(tr(keys::Q_CHAT_SEARCH_CHATS_AND_MESSAGES))
                            .with_size(self.control_size())
                            .h(px(self.row_density().search_field))
                            .center_line(true)
                            .focus_shown(motion.focus),
                        self.chrome_metrics(),
                    )),
            )
            .children(story_stack.map(|stack| div().ml_2().child(stack)))
            .when(motion.open > 0., |this| {
                // The slot opens as the button fades in, so the field
                // narrows with it instead of jumping.
                this.child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_end()
                        .overflow_hidden()
                        .w(px(CLOSE_SLOT * motion.open))
                        .opacity(motion.open)
                        .child(
                            Button::new("search-clear")
                                .icon(gpui_kit::assets::IconName::X)
                                .ghost()
                                .small()
                                .tooltip(tr(keys::Q_CHAT_CLOSE_SEARCH))
                                .accessibility_label(tr(keys::Q_CHAT_CLOSE_SEARCH))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.search_is_open() {
                                        this.cancel_search(window, cx);
                                    }
                                })),
                        ),
                )
            })
    }

    /// Slice (communities-search-filter): community filter chips at the top of
    /// the typed-search panel — "All chats" (null filter) plus one chip per
    /// accessible community from `SessionState.groups.communities` (fed by
    /// `updateCommunity`; TDLib 1.8.67 has no list-communities method, and
    /// `searchMessagesChatTypeFilterCommunity` requires a `community_id`,
    /// schema line 6344). Omitted when there is nothing to filter by.
    /// Same kit-Button chip pattern as the event-log filters.
    pub(in crate::ui) fn search_community_filter_chips(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let selected = session.search.search.community_filter;
        let mut communities: Vec<(i64, String)> = session
            .groups
            .communities
            .iter()
            .filter(|(_, community)| community.have_access)
            .map(|(id, community)| (*id, community.name.clone()))
            .collect();
        if communities.is_empty() {
            return None;
        }
        communities.sort_by_key(|a| a.1.to_lowercase());
        let mut chips = div()
            .id("search-community-filter")
            .flex()
            .flex_wrap()
            .items_center()
            .w_full()
            .gap_1();
        let all_label = if selected.is_none() {
            tr(keys::Q_CHAT_ALL_CHATS)
        } else {
            tr(keys::SEARCH_FILTER_ALL)
        };
        let size = self.control_size();
        chips = chips.child(
            Button::new("search-community-filter-all")
                .label(all_label)
                .accessibility_label(tr(keys::SEARCH_FILTER_ALL))
                .toggled(selected.is_none())
                .ghost()
                .with_size(size)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_search_community_filter(None, cx);
                })),
        );
        for (id, name) in communities {
            let label = if selected == Some(id) {
                format!("✓ {name}")
            } else {
                name.clone()
            };
            chips = chips.child(
                Button::new(("search-community-filter", id as u64))
                    .label(label)
                    .accessibility_label(name)
                    .toggled(selected == Some(id))
                    .ghost()
                    .with_size(size)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_search_community_filter(Some(id), cx);
                    })),
            );
        }
        Some(chips.into_any_element())
    }

    /// The strip of tabs under the field and, once there is a query, the
    /// narrowing of the tab: chat type (tdesktop `lng_search_filter_*`),
    /// archive and date window.
    pub(in crate::ui) fn search_filter_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let filters = session.search.search.filters;
        let tab = SearchTab::of(&filters);
        let query = session.search.search.query.trim().to_string();
        let has_chat = session.open_chat_id().is_some();
        let strip = self.search_tab_strip(tab, cx);
        // The strip and the chips name no chat: the UI driver keeps them
        // inside the results list (`redact::CONTROLS`).
        let controls = |id: &'static str| {
            div()
                .id(id)
                .role(gpui_kit::Role::Group)
                .a11y_tag(quill::agent::ui_driver::redact::CONTROLS)
        };
        if query.is_empty() {
            return Some(controls("search-strip").child(strip).into_any_element());
        }
        let mut scopes = Vec::new();
        if has_chat {
            let query = query.clone();
            scopes.push(
                self.filter_chip(
                    "search-scope-this-chat",
                    tr(keys::SEARCH_TAB_THIS_CHAT),
                    false,
                    move |this, window, cx| this.search_query_in_this_chat(&query, window, cx),
                    cx,
                )
                .into_any_element(),
            );
        }
        // Apps and Posts have no chat-type, archive or date narrowing.
        let narrowing = tab.searches_messages();
        Some(
            controls("search-filters")
                .flex()
                .flex_col()
                .gap_1()
                .child(strip)
                .when(!scopes.is_empty() || narrowing, |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .children(scopes)
                            .when(narrowing, |row| {
                                row.child(Self::search_type_menu(filters, tab, cx))
                                    .child(Self::search_date_menu(filters, cx))
                            }),
                    )
                })
                .into_any_element(),
        )
    }

    /// The inline "are you sure" of the search panel (tdesktop
    /// `lng_recent_clear_sure` / `lng_recent_hide_sure`).
    pub(super) fn search_confirm_row(
        &self,
        confirm: SearchConfirm,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (text, action): (String, String) = match confirm {
            SearchConfirm::PaidPostSearch {
                price: paid_price, ..
            } => (
                tr_with(
                    keys::Q_CHAT_SEARCH_PUBLIC_POSTS_FOR_THE,
                    &[("paid_price", &paid_price.to_string())],
                ),
                tr_with(
                    keys::Q_CHAT_SEARCH_FOR,
                    &[("paid_price", &paid_price.to_string())],
                ),
            ),
            SearchConfirm::ClearRecents => (
                tr(keys::RECENT_CLEAR_SURE).into(),
                tr(keys::Q_CHAT_CLEAR_ALL).into(),
            ),
            SearchConfirm::DisableTopChats => (
                tr(keys::Q_CHAT_CLEAR_AND_DISABLE_THE_FREQUENT).into(),
                tr(keys::Q_CHAT_HIDE).into(),
            ),
        };
        div()
            .id("search-confirm")
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .child(div().text_sm().child(text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("search-confirm-accept")
                            .label(action)
                            .small()
                            .custom(super::super::security::quiet_danger(cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.accept_search_confirm(cx);
                            })),
                    )
                    .child(
                        Button::new("search-confirm-cancel")
                            .label(tr(keys::CANCEL))
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_search_prompt(None, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl QuillApp {
    /// The members list that replaces the hits while a "From:" is chosen.
    pub(super) fn chat_search_picker(
        &self,
        picker: &FromPicker,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let session = self.session();
        let mut list = div()
            .id("chat-search-from-list")
            .flex()
            .flex_col()
            .gap_0p5();
        let rows: Vec<(MessageSender, String)> = picker
            .members()
            .iter()
            .map(|m| {
                (
                    *m,
                    session.map_or_else(|| "member".into(), |s| s.sender_label(*m)),
                )
            })
            .collect();
        if rows.is_empty() {
            let text = if picker.loading() {
                tr(keys::Q_CHAT_LOADING_MEMBERS)
            } else {
                tr(keys::Q_CHAT_NO_MEMBERS_FOUND)
            };
            list = list.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            );
        }
        for (sender, name) in rows {
            let photo = match sender {
                MessageSender::User { user_id } => self.chat_photo_for_row(ChatId(user_id)),
                MessageSender::Chat { chat_id } => self.chat_photo_for_row(ChatId(chat_id)),
            };
            let key = match sender {
                MessageSender::User { user_id } => user_id as u64,
                MessageSender::Chat { chat_id } => chat_id as u64 ^ (1 << 62),
            };
            list = list.child(
                div()
                    .id(("chat-search-from", key))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .role(gpui_kit::Role::Button)
                    .aria_label(tr_with(
                        keys::Q_CHAT_SEARCH_MESSAGES_FROM,
                        &[("name", &name.to_string())],
                    ))
                    .tab_index(0)
                    .cursor_pointer()
                    .pressable(cx.theme())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.chat_search_pick_sender(Some(sender), window, cx);
                    }))
                    .child(crate::ui::chat_row::chat_avatar(
                        &name,
                        photo.as_deref(),
                        28.,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(crate::ui::bidi_line::name_line(name)),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .child(tr(keys::Q_CHAT_SEARCH_MESSAGES_FROM_2)),
            )
            .child(list.max_h(px(240.)).overflow_y_scroll())
    }
}
