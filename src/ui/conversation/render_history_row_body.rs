//! Methods moved out of `conversation.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::status_note::StatusNote;
use quill::connect::ConnectSendError;
use quill::lang::{keys, tr};
use quill::style::SmallCorners;

impl QuillApp {
    pub(in crate::ui) fn history_row_seek_bar(
        &self,
        message: &HistoryMessage,
    ) -> Option<crate::ui::playback::SeekBarView> {
        let duration = match &message.content {
            MessageContent::VoiceNote(note) => note.duration,
            MessageContent::Audio(audio) => audio.duration,
            _ => return None,
        };
        Some(self.seek_bar_view(message.chat_id, message.id, f64::from(duration)))
    }

    pub(in crate::ui) fn render_history_row_body(
        &self,
        row: &HistoryRow,
        joins: crate::ui::history_row::Joins,
        corner: crate::ui::history::CornerActions,
        can_preview: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shared = &self.history.shared;
        // File state is read from the session at row-render time rather
        // than copied into a per-render snapshot.
        let no_files = quill::state::FileMap::default();
        let no_ids = quill::state::DownloadIntents::default();
        let session = self.session();
        let files = session.map_or(&no_files, |s| &s.media.files);
        let downloading = session.map_or(&no_ids, |s| &s.media.downloads);
        // Settings → Appearance: font size + bubble/plain style.
        let look = BubbleLook {
            joined_below: joins.below,
            ..self.bubble_look(cx)
        };
        // Where the lower corner is always small, the upper one keeps the rule
        // it had there: `base`.
        let joined_above = |base: bool| match look.sizes.small_corners {
            SmallCorners::AlwaysBelow => base,
            SmallCorners::WhereJoined => joins.above,
        };
        match row {
            HistoryRow::Album {
                album_id,
                messages,
                chrome,
                ..
            } => {
                let look = BubbleLook {
                    joined_above: joined_above(false),
                    ..look
                };
                let drawn = chrome.drawn(messages);
                let messages: &[HistoryMessage] = &drawn;
                for message in messages {
                    self.tick_media_spoiler(message, cx);
                }
                let refs: Vec<&HistoryMessage> = messages.iter().collect();
                let saved = refs.first().and_then(|first| {
                    crate::ui::history::saved_sender::saved_chrome(
                        chrome,
                        first,
                        &look.sizes.forward,
                        session,
                        &shared.media_roots,
                    )
                });
                let chrome = saved.as_ref().map_or(&**chrome, |(chrome, _)| chrome);
                let sender_status = refs.first().and_then(|first| {
                    self.sender_status_element(
                        chrome.sender.as_ref(),
                        quill::ids::ChatMessage::new(first.chat_id, first.id),
                        cx,
                    )
                });
                let avatar = self.history_sender_avatar(
                    chrome,
                    match &saved {
                        Some((_, sender)) => *sender,
                        None => refs.first().and_then(|first| first.sender),
                    },
                    cx,
                );
                // The first item's headers open the album, as its
                // sender and time do.
                let header = refs.first().and_then(|first| {
                    crate::ui::history::row_header(
                        first,
                        chrome.reply_header.clone(),
                        chrome.forward_header.clone(),
                        chrome.via_bot.clone(),
                        &look,
                        session,
                        files,
                        &shared.media_roots,
                        cx,
                    )
                });
                let kind = refs
                    .first()
                    .and_then(|first| quill::album::album_kind(&first.content));
                let ids: Vec<quill::ids::MessageId> = refs.iter().map(|m| m.id).collect();
                let select = crate::ui::history::AlbumSelect {
                    hits: self.history.tile_hits.clone(),
                    marks: refs
                        .iter()
                        .map(|m| (m.id, self.tile_mark(m.chat_id, m.id, cx)))
                        .collect(),
                };
                let frame = refs
                    .first()
                    .map(|first| super::album_row_frame::AlbumFrame {
                        chat: first.chat_id,
                        ids: ids.clone(),
                        right: quill::chat_wide::has_right_layout(first.is_outgoing, look.wide),
                        wide_right: look
                            .wide
                            .then(|| self.selection_check_right(first, &look, cx)),
                    });
                let row = if kind != Some(quill::album::AlbumKind::Media) {
                    let seek_bars = refs
                        .iter()
                        .map(|message| self.history_row_seek_bar(message))
                        .collect();
                    crate::ui::history::file_album_history_row(
                        crate::ui::history::FileAlbum {
                            album_id: *album_id,
                            messages: &refs,
                            seek_bars,
                            sender: chrome.sender.clone(),
                            sender_status,
                            receipt: chrome.receipt,
                            sender_avatar: avatar,
                            header,
                            look,
                            select,
                            reaction_art: self.album_reaction_chip_art(&refs, cx),
                        },
                        files,
                        downloading,
                        &shared.media_roots,
                        session,
                        &self.message_ui.revealed,
                        corner,
                        can_preview,
                        cx,
                    )
                } else {
                    album_history_row(
                        *album_id,
                        &refs,
                        files,
                        downloading,
                        &shared.media_roots,
                        chrome.sender.clone(),
                        sender_status,
                        chrome.receipt,
                        avatar,
                        header,
                        // Settings → Appearance: font size + bubble/plain style.
                        look,
                        session,
                        &self.message_ui.revealed,
                        corner,
                        &select,
                        &self.album_reaction_chip_art(&refs, cx),
                        cx,
                    )
                };
                match frame {
                    Some(frame) => self.album_row_frame(frame, row, cx),
                    None => row,
                }
            }
            HistoryRow::Single(inputs) => {
                let message = &inputs.message;
                let saved = crate::ui::history::saved_sender::saved_chrome(
                    &inputs.chrome,
                    message,
                    &look.sizes.forward,
                    self.session(),
                    &shared.media_roots,
                );
                let chrome = saved.as_ref().map_or(&inputs.chrome, |(chrome, _)| chrome);
                let inline = self
                    .inline_frame(message, Some(chrome), cx)
                    .map(|frame| self.with_speed_pill(frame, cx));
                let drawn = inputs.chrome.drawn(std::slice::from_ref(message));
                let message = drawn.first().unwrap_or(message);
                let animation_playing = self.gif_playing(message.chat_id, message.id);
                let animation = animation_playing
                    .then(|| self.playback.gif_play())
                    .flatten();
                // A looping GIF outside an animation layer is redrawn with
                // the history, at the GIF's own cadence.
                if let Some(gif) = animation.as_ref()
                    && super::anim_layer::current().is_none()
                    && gif.fps() > 0
                {
                    self.request_animation_tick(gif.fps(), cx);
                }
                self.tick_media_spoiler(message, cx);
                let sender_status = self.sender_status_element(
                    chrome.sender.as_ref(),
                    quill::ids::ChatMessage::new(message.chat_id, message.id),
                    cx,
                );
                let sender = match &saved {
                    Some((_, sender)) => *sender,
                    None => message.sender,
                };
                let avatar = self.history_sender_avatar(chrome, sender, cx);
                // A widget fills its bubble edge to edge, inside the
                // border, as wide as the bubble gets (Telegram Desktop
                // `HtmlWidget::countCurrentSize`).
                let room =
                    crate::ui::history::bubble_width::BubbleRoom::of(&look, avatar.is_some());
                let led = chrome.reply_header.is_none()
                    && chrome.forward_header.is_none()
                    && chrome.via_bot.is_none();
                let widget = self.widget_bubble(message, room.widget(led) as f32, cx);
                let reveal = self.stream_text_reveal(message, room, &look, cx);
                let row = session_history_row(
                    message,
                    files,
                    downloading,
                    &shared.media_roots,
                    chrome.sender.clone(),
                    sender_status,
                    chrome.receipt,
                    avatar,
                    chrome.reply_header.clone(),
                    chrome.forward_header.clone(),
                    chrome.via_bot.clone(),
                    self.history_row_seek_bar(message),
                    animation_playing,
                    animation,
                    match &message.content {
                        MessageContent::Sticker(sticker) => {
                            // tdesktop `Sticker::mirrorHorizontal`.
                            let mirror = crate::ui::sticker_player::mirrors(
                                sticker.premium_animation().is_some(),
                                quill::chat_wide::has_right_layout(message.is_outgoing, look.wide),
                            );
                            let (w, h) = crate::ui::message_media::sticker_box(
                                sticker.width,
                                sticker.height,
                            );
                            let side = f32::from(w.max(h));
                            self.history_sticker(message, sticker, mirror, side, cx)
                        }
                        MessageContent::Text(_) => self.lone_emoji_view(message, cx),
                        _ => None,
                    },
                    match &message.content {
                        MessageContent::Dice(dice) => dice
                            .animation()
                            .map(|(phase, stickers)| {
                                stickers
                                    .layers()
                                    .iter()
                                    .enumerate()
                                    .map(|(index, s)| {
                                        self.history_dice_sticker(message, index, s, phase, cx)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        _ => Vec::new(),
                    },
                    self.message_custom_emoji_frames(message, cx),
                    inline,
                    widget,
                    &self.message_ui.revealed,
                    inputs.is_secret,
                    inputs.fact_check_expanded,
                    self.session(),
                    // Settings → Appearance: font size + bubble/plain style;
                    // grouping from the neighbouring rows.
                    BubbleLook {
                        joined_above: joined_above(inputs.joined_above),
                        ..look
                    },
                    corner,
                    reveal,
                    can_preview,
                    &self.reaction_chip_art(message, cx),
                    cx,
                );
                let row = self.with_suggested_post_block(message, row, cx);
                // M1: `cx.listener` closures must be `'static`, so the
                // row's ids are copied out of the message first.
                let (row_chat, row_msg) = (message.chat_id, message.id);
                let wide_right = look
                    .wide
                    .then(|| self.selection_check_right(message, &look, cx));
                let selection = self.selection_row(row_chat, &[row_msg], wide_right, cx);
                let (selection_overlay, selection_tint, selection_slide) =
                    (selection.overlay, selection.tint, selection.slide);
                // The side the bubble sits on (`hasRightLayout`): the wide
                // layout keeps outgoing messages on the left.
                let right = quill::chat_wide::has_right_layout(message.is_outgoing, look.wide);
                let vanishing = inputs
                    .vanishing
                    .then(|| self.vanish_progress(row_chat, row_msg))
                    .flatten();
                let highlighted = inputs.highlighted;
                let failed = message.failed();
                let element = div()
                    .relative()
                    .child(super::vanish::row_tracker(quill::ids::ChatMessage::new(
                        row_chat, row_msg,
                    )))
                    .when(inputs.run_start, |this| {
                        this.pt(px(self.shape().message_run_gap))
                    })
                    // Jump target, forward selection and failed sends tint
                    // the whole row instead of outlining it: no border or
                    // padding, so the row never shifts as the state flips.
                    .rounded_md()
                    .when_some(
                        highlighted.then(|| self.jump_highlight_alpha(cx)).flatten(),
                        |this, alpha| {
                            this.bg(super::chat_palette::themed(cx.theme().primary).opacity(alpha))
                        },
                    )
                    .when(selection_tint > 0., |this| {
                        this.bg(cx.theme().selection.opacity(selection_tint))
                    })
                    .when_some(
                        self.menu_target_tint(row_chat, row_msg, cx),
                        |this, tint| this.bg(tint),
                    )
                    // M1: failed sends stay visibly marked so the retry
                    // affordance is noticed (`updateMessageSendFailed`).
                    .when(failed, |this| this.bg(cx.theme().danger.opacity(0.08)))
                    // M1: right-click opens the message context menu at
                    // the click position (window coordinates).
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.open_message_menu(
                                MessageMenuState {
                                    chat_id: row_chat,
                                    message_id: row_msg,
                                    position: event.position,
                                },
                                window,
                                cx,
                            );
                        }),
                    )
                    // M1: swipe-to-reply — press on the row, release >24px
                    // to the left of the press point starts a reply.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.chat_ui
                                .swipe_reply
                                .press(row_chat, row_msg, event.position.x);
                            // A press that starts on text selects text; any
                            // other press may become a message drag
                            // (`selection_drag`). In selection mode the
                            // row's overlay takes the press instead.
                            if !this.selecting_in(row_chat) {
                                this.selection_press_row(row_chat, row_msg, event, window, cx);
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                            if this.chat_ui.swipe_reply.release_on(
                                row_chat,
                                row_msg,
                                event.position.x,
                            ) {
                                this.begin_reply_from_message(row_chat, row_msg, window, cx);
                            }
                            // Double-click runs the quick action setting
                            // (tdesktop `chatQuickAction`); on selected
                            // text it selects the word instead.
                            if event.click_count == 2
                                && !this.selecting_in(row_chat)
                                && !gpui_kit::base::TextSelection::has_selection(window, cx)
                            {
                                this.double_click_action(row_chat, row_msg, window, cx);
                            }
                            cx.notify();
                        }),
                    )
                    // Selecting slides an outgoing bubble aside for the check.
                    .child(if right && selection_slide > 0. {
                        div()
                            .debug_selector(move || format!("row-slid-{}", row_msg.0))
                            .relative()
                            .right(px(selection_slide))
                            .child(row)
                            .into_any_element()
                    } else {
                        row.into_any_element()
                    })
                    // M1: explicit failed-send notice with a retry hint.
                    .when(failed, |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(danger())
                                .child(tr(keys::Q_CHAT_FAILED_TO_SEND_RIGHT_CLICK)),
                        )
                    })
                    .children(selection_overlay)
                    .into_any_element();
                match vanishing {
                    Some(t) => self.ghost_row(row_chat, row_msg, t, element),
                    None => element,
                }
            }
        }
    }

    /// kit Phase 3: automatic older-history paging — called (deferred) when
    /// the top row of the virtualized history becomes visible. Notifies the
    /// frame only when a request was actually sent (the driver dedupes
    /// in-flight `getChatHistory` requests and stops at `loaded_complete`).
    /// The window stops short of the latest message and its end is near:
    /// load the next newer page (the driver dedupes in-flight requests).
    pub(in crate::ui) fn maybe_auto_load_newer(&mut self, cx: &mut Context<Self>) {
        let in_thread = self.thread_active();
        if let Some(live) = self.live.as_mut()
            && (in_thread || live.driver.session.threads.thread.is_none())
            && live.driver.session.threads.saved.sublist.is_none()
            && live
                .driver
                .session
                .threads
                .saved
                .tag_view
                .search()
                .is_none()
        {
            // Thread and topic windows page forward on their own.
            let sent = if in_thread {
                live.driver.fetch_thread_history_newer()
            } else if live.driver.session.open_forum_topic().is_some() {
                live.driver.fetch_topic_history_newer()
            } else {
                live.driver.fetch_history_newer()
            };
            if sent.ok().flatten().is_some() {
                cx.notify();
            }
        }
    }

    /// The jump-to-latest button: a window that stops short of the latest
    /// message is replaced by the newest page (the scroller re-anchors at
    /// the bottom when it lands); otherwise just scroll down.
    pub(in crate::ui) fn jump_to_latest_messages(&mut self, cx: &mut Context<Self>) {
        self.cancel_unread_seek();
        self.end_landing();
        self.forget_scroll_on_return_to_latest();
        // Also when the view only scrolls: a later window would still land
        // on an old jump's target.
        if let Some(session) = self.session_mut() {
            session.cancel_jump();
        }
        let in_thread = self.thread_active();
        // Inside a thread the button addresses the thread's window: its
        // divider goes, and a window short of the newest replies is
        // replaced (the scroller lands at the end when the page arrives).
        let in_topic = self
            .live
            .as_ref()
            .is_some_and(|live| live.driver.session.open_forum_topic().is_some());
        // A Saved Messages sublist (or tag filter) pages from its newest
        // message, so it never stops short of it; the chat's own history
        // under it is not this view's.
        let in_sublist = self.session().is_some_and(|session| {
            session.threads.saved.sublist.is_some()
                || session.threads.saved.tag_view.search().is_some()
        });
        let replaced = if in_sublist {
            false
        } else if in_thread {
            self.live
                .as_mut()
                .is_some_and(|live| matches!(live.driver.thread_jump_to_latest(), Ok(Some(_))))
        } else if in_topic {
            self.live
                .as_mut()
                .is_some_and(|live| matches!(live.driver.topic_jump_to_latest(), Ok(Some(_))))
        } else {
            self.live.as_mut().is_some_and(|live| {
                live.driver
                    .session
                    .open_chat_id()
                    .is_some_and(|chat| live.driver.session.history_has_newer(chat))
                    && live.driver.jump_to_latest().is_ok()
            })
        };
        if !replaced {
            if !in_thread
                && !in_sublist
                && let Some(session) = self.session_mut()
                && let Some(chat) = session.open_chat_id()
                && let Some(history) = session.histories.get_mut(&chat.0)
            {
                history.end_unread_open();
            }
            self.history
                .scroller
                .update(cx, |state, cx| state.scroll_to_end(cx));
        }
        cx.notify();
    }

    /// The "Couldn't load messages · Retry" row: ask for the first page
    /// again.
    pub(in crate::ui) fn retry_history_load(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && live.driver.retry_history().is_err()
        {
            self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_LOAD_HISTORY)));
        }
        cx.notify();
    }

    /// "Couldn't load messages · Retry" centred in the topic pane, keeping
    /// the Retry button as a sibling outside the empty `Role::List`.
    pub(in crate::ui) fn topic_load_failed_row(
        &self,
        sender_name: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("topic-load-failed")
            .flex_1()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_2()
            .p_6()
            .child(
                self.history_placeholder_list_inline(
                    "topic-load-failed-list",
                    sender_name,
                    tr(keys::Q_CHAT_COULDN_T_LOAD_MESSAGES),
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::Q_CHAT_COULDN_T_LOAD_MESSAGES))
                        .into_any_element(),
                    window,
                    cx,
                ),
            )
            .child(
                Button::new("topic-retry")
                    .label(tr(keys::Q_CHAT_RETRY))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.retry_topic_load(cx);
                    })),
            )
    }

    /// The topic pane's Retry row: ask for the topic's first page again.
    pub(in crate::ui) fn retry_topic_load(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && live.driver.retry_topic_history().is_err()
        {
            self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_LOAD_HISTORY)));
        }
        cx.notify();
    }

    /// The message's media is still behind its spoiler (not clicked yet):
    /// it neither shows nor autoplays.
    pub(in crate::ui) fn media_spoiler_covered(&self, message: &HistoryMessage) -> bool {
        matches!(
            super::spoiler_fx::media_cover(
                &message.content,
                super::spoiler_fx::media_key(message.chat_id, message.id),
                &self.message_ui.revealed,
            ),
            Some(super::spoiler_fx::MediaCover::Covered)
        )
    }

    /// A covered media spoiler's dust shimmers (lib_ui draws its frames
    /// every 33 ms): outside an animation layer (`anim_layer`), and while
    /// a reveal fades the cover, the specks are redrawn with the history.
    fn tick_media_spoiler(&self, message: &HistoryMessage, cx: &mut Context<Self>) {
        let key = super::spoiler_fx::media_key(message.chat_id, message.id);
        let redraw = match super::spoiler_fx::media_cover(
            &message.content,
            key,
            &self.message_ui.revealed,
        ) {
            Some(super::spoiler_fx::MediaCover::Fading(_)) => true,
            Some(super::spoiler_fx::MediaCover::Covered) => {
                super::anim_layer::current().is_none() && !super::spoiler_fx::still()
            }
            None => false,
        };
        if redraw {
            self.request_animation_tick(30, cx);
        }
    }

    pub(in crate::ui) fn maybe_auto_load_older(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            // Phase 5.1: a topic view pages its own history.
            let result = if live
                .driver
                .session
                .threads
                .saved
                .tag_view
                .search()
                .is_some()
            {
                live.driver.fetch_saved_tag_page()
            } else if live.driver.session.threads.saved.sublist.is_some() {
                live.driver.fetch_saved_sublist_history()
            } else if live.driver.session.threads.thread.is_some() {
                live.driver.fetch_thread_history()
            } else if live.driver.session.open_forum_topic().is_some() {
                live.driver.fetch_topic_history()
            } else {
                live.driver.fetch_history()
            };
            // A first page that could not be sent ends in the Failed row
            // (`ConnectDriver::fetch_history_for`).
            if matches!(result, Ok(Some(_)) | Err(ConnectSendError::Native)) {
                cx.notify();
            }
        }
    }
}
