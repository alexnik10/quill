//! Methods moved out of `conversation.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::chrome::WallpaperSeat;
use crate::ui::chrome::frame::HistoryInsets;
use crate::ui::history_state::ScrollGoal;
use crate::ui::hover_reaction;
use crate::ui::section_swipe_ui::SwipeSurface;
use quill::lang::{keys, tr, tr_with};

/// The open thread's window, read once per render: it drives the unread
/// divider, the jump button's badge, forward paging and scroll anchoring
/// the way `HistoryState` does for the main history.
struct ThreadWindow {
    thread_id: i64,
    unread_anchor: Option<MessageId>,
    unread_count: i32,
    has_newer: bool,
    window_epoch: u64,
    /// The older end of the replies: complete once they are loaded down
    /// to the root post.
    older: quill::state::OlderEnd,
}

/// The reader's scroll goal in this render (`HistoryUi::aim`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GoalCheckResult {
    /// None, or its rows are not in yet.
    Waiting,
    /// The rows reach it: it places the view instead of the view hold.
    Due,
    /// It was for a view that is gone.
    Stale,
}

impl QuillApp {
    /// kit Phase 3: the shared history row list used by both chat history
    /// and per-topic history, virtualized through the kit `MessageScroller`
    /// — only visible rows build elements. `messages` are oldest-first.
    /// Per-row inputs are snapshotted into `history_rows` each render;
    /// `render_history_row` rebuilds the visible window from them, so all
    /// existing row behavior (albums, replies, reactions, media, swipe,
    /// context menu, failed sends) is unchanged.
    pub(in crate::ui) fn history_message_list(
        &mut self,
        id: &'static str,
        // Build the rows, patch messages changed in place or keep them
        // (`HistoryRowsKey`).
        messages: RowsInput,
        chat: Option<&ChatSummary>,
        sender_name: &str,
        highlight_id: Option<MessageId>,
        media_roots: std::rc::Rc<[PathBuf]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.begin_effect_notes_pass();
        let session = self.session();
        let jump_serial = session.map_or(0, |s| s.search.chat_search.jump_serial);
        // The jump the rows highlight, by serial: the same message asked
        // for again is a new jump.
        let jump = highlight_id.map(|id| (jump_serial, id));
        // Phase B4: secret chats word the timer-change service row as
        // "Self-destruct".
        let is_secret = chat.is_some_and(|c| matches!(c.kind, ChatKind::Secret { .. }));
        // kit Phase 3: the scroller resets when the open chat/topic
        // changes. Read the key up front — the `session` borrow must end
        // before the state below is assigned.
        let viewed_chat = self.viewed_chat();
        let viewed_topic = self.viewed_topic();
        let thread_window = session
            .and_then(|s| viewed_chat.and_then(|chat| s.thread_for_chat(chat)))
            .map(|thread| ThreadWindow {
                thread_id: thread.thread_id,
                unread_anchor: thread.unread_anchor,
                unread_count: thread.unread_count,
                has_newer: thread.history.has_newer(),
                window_epoch: thread.history.window_epoch,
                older: thread.history.older,
            });
        // A Saved Messages sublist or tag filter is its own history.
        let saved_scope = self.saved_view_scope();
        let history_key = (
            viewed_chat.map(|chat| chat.0).unwrap_or(-1),
            viewed_topic,
            thread_window
                .as_ref()
                .map(|thread| thread.thread_id)
                .or(saved_scope)
                .unwrap_or(0),
        );
        let painted_view = viewed_chat
            .zip(session)
            .map(|(chat, session)| (chat, session.history_view_id(chat)));
        let saved_window = saved_scope
            .and_then(|_| self.saved_history())
            .map(|(_, history)| (None, history.has_newer(), history.window_epoch));
        // The loaded window: the thread's own (it opens around its read
        // position and pages forward like the main history), the topic's
        // or the main history's.
        let (unread_anchor, has_newer, window_epoch) = match (&thread_window, saved_window) {
            (Some(thread), _) => (thread.unread_anchor, thread.has_newer, thread.window_epoch),
            (None, Some(saved)) => saved,
            (None, None) => session
                .and_then(|s| {
                    let chat = viewed_chat?;
                    match viewed_topic {
                        Some(topic) => s
                            .threads
                            .topic_histories
                            .get(&(chat.0, topic))
                            .map(|h| (h.unread_anchor, h.has_newer(), h.window_epoch)),
                        None => s.histories.get(&chat.0).map(|h| {
                            (h.unread_anchor(), s.history_has_newer(chat), h.window_epoch)
                        }),
                    }
                })
                .unwrap_or((None, false, 0)),
        };
        let unread_count = match &thread_window {
            Some(thread) => thread.unread_count,
            None if viewed_topic.is_some() => chat
                .zip(viewed_topic)
                .and_then(|(chat, topic)| session.map(|s| s.topic_unread(chat.id, topic)))
                .unwrap_or(0),
            None => chat.map_or(0, |chat| {
                session
                    .and_then(|s| s.direct_unread_count(chat.id))
                    .unwrap_or(chat.unread_count)
            }),
        };
        let rows_started = quill::clock::Instant::now();
        let mark = self.chrome_mark();
        let (build, splice, patch) = match messages {
            RowsInput::Build(messages) => (Some(messages), None, Vec::new()),
            RowsInput::Splice(splice) => (None, Some(splice), Vec::new()),
            RowsInput::Patch(patch) => (None, None, patch),
            RowsInput::Keep => (None, None, Vec::new()),
        };
        let cloned = build.as_ref().map_or(0, |list| list.len() as u64);
        let chrome_due = if build.is_none() && splice.is_none() {
            self.chrome_due_rows()
        } else {
            Vec::new()
        };
        let chrome_inputs = super::row_chrome::ChromeInputs {
            session,
            chat,
            sender_name,
            media_roots: &media_roots,
            wide: self.chat_wide(),
            thread: session.and_then(|s| viewed_chat.and_then(|chat| s.thread_for_chat(chat))),
        };
        let row_build = super::row_build::RowBuild {
            chrome: &chrome_inputs,
            epoch: mark.epoch,
            highlight: highlight_id,
            unread_anchor,
            is_secret,
        };
        // Rows of the same window keep the view where it is; a new window
        // lands instead (`rows_replaced`).
        let same_window = self.history.anchor.is_placed_for(history_key, window_epoch);
        // A goal the reader asked for that these rows reach: it places the
        // view, so nothing is held.
        let goal = self.scroll_goal_now(thread_window.as_ref());
        let goal_due = goal == GoalCheckResult::Due;
        let hold = (same_window && !goal_due && (build.is_some() || splice.is_some()))
            .then(|| self.capture_view_hold(cx));
        if let Some(mut messages) = build {
            // Deleted messages dissolve in place before they go.
            self.merge_vanishing(&mut messages);
            let (mut rows, seed) = self.build_rows(messages, Default::default(), None, &row_build);
            if let Some(row) = self.streaming_bot_row(&seed, &row_build) {
                rows.push(row);
            }
            // kit Phase 3: sync the scroller state with the new row list.
            let count = rows.len();
            let (first, last) = (
                rows.first().and_then(HistoryRow::first_id),
                rows.last().and_then(HistoryRow::last_id),
            );
            // The list caches each row's measured height. A row can grow in
            // place — a photo finishes downloading (placeholder → image), a
            // message is edited, reactions arrive — and would then be clipped,
            // so remeasure rows whose inputs changed. File readiness affects
            // any media row, so a change there remeasures every row.
            let media_signature = self.history_media_signature();
            if self.history.anchor.key() == Some(history_key)
                && count == self.history.rows.len()
                && count == self.history.scroller.read(cx).item_count()
            {
                if media_signature != self.history.media_signature {
                    self.history.scroller.update(cx, |state, cx| {
                        let _ = state.remeasure_items(0..count, cx);
                    });
                } else {
                    let changed: Vec<usize> = rows
                        .iter()
                        .zip(&self.history.rows)
                        .enumerate()
                        .filter(|(_, (new, old))| !new.renders_like(old))
                        .map(|(ix, _)| ix)
                        .collect();
                    if !changed.is_empty() {
                        self.history.scroller.update(cx, |state, cx| {
                            for ix in changed {
                                let _ = state.remeasure_items(ix..ix + 1, cx);
                            }
                        });
                    }
                }
            }
            self.history.media_signature = media_signature;
            let same_chat = self.history.anchor.key() == Some(history_key);
            // A new or replaced window anchors once its rows are in.
            if self.history.anchor.sync(history_key, window_epoch) && same_chat {
                // The window of a chat already open was replaced (jump to
                // the latest, a date jump): the position left behind is not
                // where the reader goes back to.
                self.history.scroll_memory.forget(history_key);
            }
            if !same_chat {
                // New chat/topic (or first render): reset; the anchor below
                // picks the position. Message ids are chat-local, so the
                // anchor starts with no landed jump: a stale highlight id in
                // the new chat must not suppress its search-jump scroll.
                self.history.scroll_date = Default::default();
                self.history.scroll_top_probe.set(None);
                // The painted row range is the old history's: the page
                // keys, the chrome and a11y wait for the new first paint.
                self.history.scroll_view_probe.set(None);
                self.history.scroller.update(cx, |state, cx| {
                    state.reset(count, cx);
                });
            } else if count != self.history.scroller.read(cx).item_count() {
                let prev_count = self.history.scroller.read(cx).item_count();
                // R6: a page landed and the window trimmed its far end —
                // the rows slid. Remove exactly the dropped rows (so the
                // reader's scroll anchor shifts with them) instead of
                // splicing the whole list.
                let slide = (prev_count == self.history.rows.len())
                    .then(|| {
                        let ids = |rows: &[HistoryRow]| -> Vec<(i64, i64)> {
                            rows.iter()
                                .map(|row| {
                                    (
                                        row.first_id().map_or(0, |id| id.0),
                                        row.last_id().map_or(0, |id| id.0),
                                    )
                                })
                                .collect()
                        };
                        quill::state::row_window_shift(&ids(&self.history.rows), &ids(&rows))
                    })
                    .flatten()
                    .filter(|shift| shift.front_removed + shift.tail_removed > 0);
                match (first, last, self.history.ends) {
                    _ if slide.is_some() => {
                        if let Some(shift) = slide {
                            self.history.scroller.update(cx, |state, cx| {
                                if shift.tail_removed > 0 {
                                    state.splice(
                                        prev_count - shift.tail_removed..prev_count,
                                        0,
                                        cx,
                                    );
                                }
                                if shift.front_removed > 0 {
                                    state.splice(0..shift.front_removed, 0, cx);
                                }
                                if shift.front_added > 0 {
                                    state.prepend(shift.front_added, cx);
                                }
                                if shift.tail_added > 0 {
                                    state.append(shift.tail_added, cx);
                                }
                            });
                        }
                    }
                    (Some(_), _, Some((prev_first, _)))
                        if first == Some(prev_first) && count > prev_count =>
                    {
                        // The appended rows are in the new list; the stored
                        // one is still the old, shorter list.
                        let outgoing =
                            rows.get(prev_count.min(count)..count).is_some_and(|added| {
                                added.iter().any(super::chat_palette::row_is_outgoing)
                            });
                        self.append_tail_rows(prev_count, count, outgoing, cx);
                    }
                    (_, Some(_), Some((_, prev_last)))
                        if last == Some(prev_last) && count > prev_count =>
                    {
                        // Older history prepended — the visible anchor stays.
                        let added = count.saturating_sub(prev_count);
                        self.history.scroller.update(cx, |state, cx| {
                            state.prepend(added, cx);
                        });
                    }
                    _ => {
                        // Shrink or reorder (delete/edit), or both ends grew:
                        // the view hold puts the reader back.
                        self.history.scroller.update(cx, |state, cx| {
                            state.splice(0..prev_count, count, cx);
                        });
                    }
                }
            } else if let (Some(first), Some(last)) = (first, last)
                && self.history.ends != Some((first, last))
            {
                // Same row count but row identity changed (e.g. a second album
                // photo turned a Single row into a taller Album row): cached
                // measured heights are stale, so remeasure. This converges —
                // history_ends is updated below — and must not run
                // unconditionally or remeasure's notify() would loop.
                self.history.scroller.update(cx, |state, cx| {
                    let _ = state.remeasure_items(0..count, cx);
                });
            }
            self.history.rows = rows;
            self.history.chrome_epoch = mark.epoch;
            self.history.chrome_seen = mark.revision;
            if let Ok(mut due) = self.history.chrome_due.try_borrow_mut() {
                due.take();
            }
            self.history.row_stats.note_built(rows_started);
            self.history.row_stats.messages_cloned += cloned;
            if let Some(hold) = hold {
                self.apply_view_hold(hold, cx);
            }
            self.rows_replaced(history_key, jump, cx);
        } else if let Some(splice) = splice {
            // Messages came or went: build the rows around them again and
            // keep the rest.
            let spliced = self.splice_rows(splice, &row_build);
            self.commit_spliced_rows(spliced, mark, rows_started, cx);
            if let Some(hold) = hold {
                self.apply_view_hold(hold, cx);
            }
            self.rows_replaced(history_key, jump, cx);
        } else {
            // Kept rows: patch the messages changed in place and bring the
            // chrome around the viewport up to date.
            let patches = chrome_inputs.row_patches(&self.history.rows, patch);
            let fresh =
                chrome_inputs.stale_rows(&self.history.rows, &chrome_due, &patches, mark.epoch);
            self.apply_row_patches(patches, fresh, mark, rows_started, cx);
        }
        // A jump to a message the kept rows already hold lands too.
        self.land_new_jump(jump, cx);
        match goal {
            GoalCheckResult::Due => self.reach_scroll_goal(cx),
            GoalCheckResult::Stale => {
                self.history.aim.take_goal();
            }
            GoalCheckResult::Waiting => {}
        }
        // Read by the next render's view hold and by the landing.
        self.history.had_newer = has_newer;
        self.remember_scroll(history_key, cx);
        self.history.shared = HistoryShared { media_roots };
        // A new jump (search hit, reply, pinned message) restarts the
        // highlight fade, even onto the message highlighted before.
        match (highlight_id, jump_serial) {
            (Some(id), serial)
                if self.history.highlight_fade.get().map(|h| h.serial) != Some(serial)
                    && self.history.rows.iter().any(|row| row.contains(id)) =>
            {
                self.history
                    .highlight_fade
                    .set(Some(crate::ui::history_fx::JumpHighlight::start(
                        serial,
                        crate::ui::motion::ui_motion_enabled(cx),
                        cx.background_executor().now(),
                    )));
            }
            (None, _) => self.history.highlight_fade.set(None),
            _ => {}
        }
        let count = self.history.rows.len();
        self.sync_sponsored_spots(id, cx);
        let (mentions, reactions, poll_votes) = chat
            .as_ref()
            .and_then(|c| self.session().map(|s| s.corner_counts(c.id)))
            .unwrap_or((0, 0, 0));
        let corner_buttons =
            self.jump_corner_buttons(mentions, reactions, poll_votes, unread_count, has_newer, cx);
        // kit Phase 3: only visible rows render. Row 0 becoming visible
        // pages older history (the driver dedupes in-flight requests and
        // reports exhaustion; the loader notifies only when a request was
        // actually sent, so this cannot notify-loop while pinned at top).
        // Inline players for rows that don't render this pass leave this
        // window. Those not painted in view this pass pause once it has
        // painted.
        let target = self.history_redraw_target();
        self.prepare_speed_pill(cx);
        self.players.inline_videos.begin_render(
            self.windows.scope,
            target,
            self.history.measure.get().pane(),
            cx,
        );
        self.begin_widget_pass(target, cx);
        let surface = self.history_userpic_surface();
        self.players
            .userpic_videos
            .begin_render(surface, target, cx);
        let weak = cx.weak_entity();
        let look = self.chat_look(self.viewed_chat().map(|c| c.0), cx);
        let seat = self.wallpaper_seat();
        let palette = self.history_palette(&look, cx);
        self.history.palette.set(palette);
        let date_pill =
            super::chat_palette::with_palette(palette, false, || self.scroll_date_pill(cx));
        let probe = self.history.scroll_probe.clone();
        let top_probe = self.history.scroll_top_probe.clone();
        let view_probe = self.history.scroll_view_probe.clone();
        let hit_rows = self.history.hit_rows.clone();
        let tile_hits = self.history.tile_hits.clone();
        let row_hover = self.history.row_hover.clone();
        let painted_ids = self.history.painted_ids.clone();
        let seen = self.history.seen.clone();
        let on_screen_rows = self.history.on_screen.clone();
        let seen_app = cx.weak_entity();
        let bar_probe = self.history.bar_probe.clone();
        let landing_probe = self.landing_probe();
        let landing_app = cx.weak_entity();
        let viewport = self.history.viewport.clone();
        // What floats over the rows (Floating): the first and last rows
        // carry it as padding, and reads use what is left.
        let insets = self.history_insets();
        self.note_history_insets(insets, cx);
        let history_focus = self.message_ui.history_focus.clone();
        let drag_app = cx.weak_entity();
        let hover_app = cx.weak_entity();
        let reveal = self.history_reveal(cx);
        // The pull to the next channel lifts the rows over its indicator.
        let (pull_shift, pull_indicator, pull_listener) = self.pull_layer(cx);
        let swipe = self.section_swipe_layer(SwipeSurface::History, cx);
        let reveal = match (reveal, pull_shift > 0.) {
            (reveal, false) => reveal,
            (Some((shift, extra)), true) => Some((shift - pull_shift, extra)),
            (None, true) => Some((-pull_shift, 0.)),
        };
        let reveal_probe = self.frame.motion.reveal_probe();
        // Built for a chat window: the work the rows defer (paging, GIF
        // autoplay, the jump button) runs with that window's state in
        // place (`in_window_scope`).
        let window_chat = self.windows.scope;
        // The deferred work also belongs to the account on screen now.
        let screen = self.screen_epoch();
        super::selectable_text::selection_viewport(
            super::wallpaper::history_backdrop(
                div()
                    .id(id)
                    // Selecting messages gives the rows the keyboard
                    // (`selection_drag`): Space, Up and Down act on them,
                    // typing goes on to the composer.
                    .track_focus(&history_focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        this.history_key_down(event, window, cx);
                    }))
                    // The reader's own clicking ends a landing (scrolling:
                    // `landing_scroll_watch`).
                    .capture_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, _| {
                        this.end_landing();
                        this.cancel_unread_seek();
                    }))
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    // kit Phase 7: screen-reader landmark for the message history.
                    .role(Role::Log)
                    .aria_label(tr_with(
                        keys::Q_CHAT_MESSAGE_HISTORY_2,
                        &[("sender_name", sender_name)],
                    ))
                    // Middle-click autoscroll (`ui/widgets/middle_click_autoscroll`).
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.autoscroll_press(event.position, window, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            this.autoscroll_release(cx);
                        }),
                    ),
                seat,
                // The chat's wallpaper, else the account's (None keeps the
                // theme background).
                look.wallpaper.as_ref(),
                look.dimming,
                super::wallpaper_cache::Slot::History(cx.entity_id()),
            )
            .children(match seat {
                WallpaperSeat::History => self.wallpaper_fade(&look, cx),
                WallpaperSeat::Window => None,
            })
            .child(self.landing_scroll_watch(cx))
            .child(self.section_swipe_listener(SwipeSurface::History, cx))
            .child(super::history_fx::reveal_viewport(
                reveal,
                super::anim_layer::effect_area(
                    MessageScroller::new(
                        id,
                        self.history.scroller.clone(),
                        move |ix, window, cx| {
                            let gif_view = weak.clone();
                            cx.defer(move |cx| {
                                let _ = gif_view.update(cx, |this, cx| {
                                    this.in_screen_scope(screen, cx, |this, cx| {
                                        this.in_window_scope(window_chat, cx, |this, cx| {
                                            this.maybe_autoplay_gif(ix, cx)
                                        })
                                    })
                                });
                            });
                            if ix == 0 {
                                let weak = weak.clone();
                                cx.defer(move |cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.in_screen_scope(screen, cx, |this, cx| {
                                            this.in_window_scope(window_chat, cx, |this, cx| {
                                                this.maybe_auto_load_older(cx)
                                            })
                                        })
                                    });
                                });
                            }
                            // Prefetch the next newer page a few rows before the
                            // window's end so reading on rarely waits.
                            if has_newer && ix + NEWER_PREFETCH_ROWS >= count {
                                let weak = weak.clone();
                                cx.defer(move |cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.in_screen_scope(screen, cx, |this, cx| {
                                            this.in_window_scope(window_chat, cx, |this, cx| {
                                                this.maybe_auto_load_newer(cx)
                                            })
                                        })
                                    });
                                });
                            }
                            weak.update(cx, |this, cx| this.render_history_row(ix, window, cx))
                                .unwrap_or_else(|_| div().into_any_element())
                        },
                    )
                    // The kit's default row wrapper pads every non-last row with
                    // pb_8 (32px); override it with the density's gap under a
                    // message (pb_1, the old gap_1 density, in Standard; none in
                    // Compact, where bubbles keep their own inset). The kit also
                    // supplies row px and list py, so the outer div needs
                    // neither.
                    .with_row_style(StyleRefinement::default().pb(px(self.density().message_gap)))
                    // The kit's own 8 px at the list's ends, past the pills.
                    .when(insets != HistoryInsets::ZERO, |scroller| {
                        scroller.with_list_style(
                            StyleRefinement::default()
                                .pt(insets.top + px(8.))
                                .pb(insets.bottom + px(8.))
                                // The kit's own row inset stays inside the
                                // column: these replace its `px_3`.
                                .pl(insets.left + px(crate::ui::chat_wide_ui::ROW_INSET))
                                .pr(insets.right + px(crate::ui::chat_wide_ui::ROW_INSET)),
                        )
                    })
                    // Jump to latest: shows the unread count, and replaces a
                    // window that stops short of the latest message instead of
                    // only scrolling to its end.
                    // tdesktop `cornerButtonsDownShown`: past
                    // `historyToDownShownAfter` (480px) from the bottom, anywhere
                    // while unread messages are left below, or always while the
                    // window stops short of the latest message.
                    .with_jump_button_shown_after(px(if unread_count > 0 { 0. } else { 480. }))
                    .jump_button_always(has_newer)
                    .with_jump_button_renderer({
                        let jump = cx.weak_entity();
                        let glass =
                            crate::ui::glass::lens(crate::ui::glass::GlassRole::Control, cx);
                        move |button| {
                            let button = crate::ui::glass::glass_button(button, glass);
                            // tdesktop `lng_jump_to_bottom`; the badge's count
                            // follows the name, as on the other jump buttons.
                            let name = if unread_count > 0 {
                                tr_with(
                                    keys::Q_CHAT_JUMP_TO_BOTTOM,
                                    &[("unread_count", &unread_count.to_string())],
                                )
                            } else {
                                tr(keys::Q_CHAT_JUMP_TO_BOTTOM_2).to_string()
                            };
                            button
                                .accessibility_label(name)
                                .when(unread_count > 0, |button| {
                                    button.label(unread_count.to_string())
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = jump.update(cx, |this, cx| {
                                        this.in_window_scope(window_chat, cx, |this, cx| {
                                            this.jump_down_messages(cx)
                                        })
                                    });
                                })
                        }
                    })
                    // What animates under the jump button, while it shows, is
                    // drawn by the conversation. The button sits at the
                    // bottom-right corner, where tdesktop puts it
                    // (`historyToDownPosition`), under the "@" / heart stack,
                    // not over the middle of the last message.
                    .wrap_jump_button(move |button| {
                        div()
                            .w_full()
                            .flex()
                            .justify_end()
                            .pr(insets.right + px(16.))
                            .pb(insets.bottom)
                            .child(super::anim_layer::occluder(button))
                            .into_any_element()
                    })
                    .size_full()
                    .min_h_0(),
                ),
            ))
            // Paints after the rows: the first row reaching below the
            // top edge is what the floating date describes. The same pass
            // keeps the rows' bounds for drag selection and listens to the
            // window's pointer for it: a drag runs over rows whose
            // selection overlays block hover, so element listeners on the
            // list would miss it.
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        row_hover.rows_painted(window, cx);
                        hover_reaction::listen(hover_app.clone(), window_chat, window, cx);
                        // Take the rows out so no guard is held across the
                        // calls below; a re-entrant borrow skips one frame.
                        let Ok(mut slot) = probe.try_borrow_mut() else {
                            return;
                        };
                        let mut rows = std::mem::take(&mut *slot);
                        drop(slot);
                        reveal_probe.note(&rows, count, bounds.top());
                        tile_hits.frame_painted();
                        if let Ok(mut hits) = hit_rows.try_borrow_mut() {
                            *hits = rows.iter().map(|(ix, row, _)| (*ix, *row)).collect();
                        }
                        viewport.set(Some(HistoryViewport::new(bounds, insets)));
                        // What a reader sees: under the pills is not read.
                        let bounds = insets.inside(bounds);
                        let moved = drag_app.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if !phase.bubble() {
                                return;
                            }
                            let held = event.pressed_button == Some(MouseButton::Left);
                            let _ = moved.update(cx, |this, cx| {
                                if this.message_ui.selection_drag.is_none() {
                                    return;
                                }
                                if held {
                                    this.selection_drag_pointer(event.position, window, cx);
                                } else {
                                    // The button is up and no release came:
                                    // the press ended elsewhere.
                                    this.selection_drag_lost(cx);
                                }
                            });
                        });
                        let released = drag_app.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase.bubble() && event.button == MouseButton::Left {
                                let position = event.position;
                                let _ = released.update(cx, |this, cx| {
                                    this.selection_release(position, window, cx);
                                    // A release off every row ends a swipe
                                    // too; after the rows saw this one.
                                    this.defer_screen(cx, |this, _| {
                                        this.chat_ui.swipe_reply.clear()
                                    });
                                });
                            }
                        });
                        let top = rows
                            .iter()
                            .filter(|(_, row, _)| row.bottom() > bounds.top())
                            .min_by_key(|(ix, _, _)| *ix)
                            .map(|(ix, row, has_day)| (*ix, *has_day && row.top() >= bounds.top()));
                        let on_screen = rows
                            .iter()
                            .filter(|(_, row, _)| {
                                row.bottom() > bounds.top() && row.top() < bounds.bottom()
                            })
                            .map(|(ix, _, _)| *ix);
                        let range = on_screen.clone().min().zip(on_screen.max());
                        super::history_reads::note_seen(
                            &painted_ids,
                            &seen,
                            &on_screen_rows,
                            painted_view.clone(),
                            bounds,
                            || {
                                // Redraw so `report_visible_history` reads the
                                // newly seen rows (scrolling alone doesn't
                                // re-render the app view).
                                // screen-scope: a redraw of the window; the view reads the
                                // account on screen at that time.
                                cx.defer(move |cx| {
                                    let _ = seen_app.update(cx, |this, cx| {
                                        this.in_window_scope(window_chat, cx, |this, cx| {
                                            this.notify_tick(
                                                crate::ui::app_slice::SliceKind::Conversation,
                                                cx,
                                            )
                                        })
                                    });
                                });
                            },
                        );
                        let bar = bar_probe.take();
                        if let Some(probe) = landing_probe {
                            let error = super::landing::landing_error(probe, bar, &rows, bounds);
                            cx.defer(move |cx| {
                                let _ = landing_app.update(cx, |this, cx| {
                                    this.in_screen_scope(screen, cx, |this, cx| {
                                        this.in_window_scope(window_chat, cx, |this, cx| {
                                            this.advance_landing(error, cx)
                                        })
                                    })
                                });
                            });
                        }
                        rows.clear();
                        // Hand the buffer back to reuse its allocation.
                        if let Ok(mut slot) = probe.try_borrow_mut()
                            && slot.is_empty()
                        {
                            *slot = rows;
                        }
                        if top.is_some() {
                            top_probe.set(top);
                        }
                        if range.is_some() {
                            view_probe.set(range);
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .children(pull_indicator)
            .child(pull_listener)
            .child(swipe)
            .children(date_pill)
            .child(self.history_width_probe(cx))
            // tdesktop's corner "@" / heart buttons.
            .children(corner_buttons.map(super::anim_layer::occluder)),
        )
        .into_any_element()
    }

    /// kit Phase 3: resolve one virtualized history row to its element —
    /// the per-render snapshot in `history_rows`/`history_shared`, with the
    /// row's highlight, selected-forward, failed-send and mouse behavior
    /// unchanged from the pre-virtualization list.
    pub(in crate::ui) fn render_history_row(
        &self,
        ix: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self.history.rows.get(ix) else {
            return div().into_any_element();
        };
        self.note_stale_chrome(ix, row, cx);
        let first_id = row.first_id();
        let hover = &self.history.row_hover;
        let corner = hover.corner_actions(first_id, self.a11y_tree_wanted(window));
        let palette = self.history.palette.get();
        let outgoing = super::chat_palette::row_is_outgoing(row);
        let can_preview = window.can_preview_files();
        let element = super::chat_palette::with_palette(palette, outgoing, || {
            self.render_history_row_body(row, corner, can_preview, cx)
        });
        let element = match first_id {
            Some(id) => hover.area(id, element),
            None => element,
        };
        let element = self.swiped_history_row(first_id, element, cx);
        let has_day = row.day_label().is_some();
        let covered = self.history.scroll_date.covered_row() == Some(ix);
        // The wide layout centres dates and the unread label in its column.
        let wide = self.chat_wide();
        let metrics = self.chrome_metrics();
        let bar_probe = self.history.bar_probe.clone();
        let probe = self.history.scroll_probe.clone();
        let painted_ids = self.history.painted_ids.clone();
        let ids = row.message_ids();
        // Notes where the row is painted, for the floating date pill and
        // for what is read.
        let tracker = canvas(
            |_, _, _| {},
            move |bounds, _, _, _| {
                // A re-entrant borrow drops this row's probe for one frame.
                if let Ok(mut rows) = probe.try_borrow_mut() {
                    rows.push((ix, bounds, has_day));
                }
                if let Ok(mut painted) = painted_ids.try_borrow_mut() {
                    painted.push((bounds, ids));
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        // Screen-reader focus (`history_a11y`): the focused message, or the
        // unread bar, is the focused history's active descendant.
        let (row_focused, bar_focused) = self.history_a11y_row_focus(ix);
        let a11y_focus = row_focused.then(|| row.first_id()).flatten().map(|id| {
            (
                super::super::history_a11y::row_element_id(id),
                self.history_row_a11y_name(row),
            )
        });
        let element = match a11y_focus {
            Some((id, name)) => div()
                .id(id)
                .role(Role::ListItem)
                .aria_label(name)
                .aria_active_descendant()
                .flex()
                .flex_col()
                .child(element)
                .into_any_element(),
            None => element,
        };
        // A channel's ads follow the message they were placed after, under
        // its row and outside the row's tracked bounds (`sponsored_spots`).
        let sponsored = self.sponsored_under_row(row, can_preview, cx);
        let row = div()
            .relative()
            .flex()
            .flex_col()
            .child(tracker)
            .when_some(row.day_label(), |this, label| {
                this.child(super::chat_palette::with_palette(palette, false, || {
                    let separator =
                        super::chat_wide_ui::wide_column(wide, day_separator(label, cx));
                    // The floating pill stands in for it.
                    div()
                        .when(covered, |this| this.opacity(0.))
                        .child(separator)
                }))
            })
            .when(row.unread_divider(), |this| {
                this.child(super::chat_palette::with_palette(palette, false, || {
                    unread_divider(wide, bar_focused, bar_probe.clone(), metrics, cx)
                }))
            })
            .child(element);
        match sponsored {
            Some(footer) => div()
                .flex()
                .flex_col()
                .child(row)
                .child(footer)
                .into_any_element(),
            None => row.into_any_element(),
        }
    }
}

impl QuillApp {
    /// New rows at the tail: tail-follow keeps the view pinned when the
    /// user is at the bottom (a newer page is held in place by the view
    /// hold instead). `outgoing`: one of the new rows is the user's own.
    pub(super) fn append_tail_rows(
        &mut self,
        prev_count: usize,
        count: usize,
        outgoing: bool,
        cx: &mut Context<Self>,
    ) {
        let added = count.saturating_sub(prev_count);
        let newer_page = self.history.had_newer;
        let mut following = false;
        self.history.scroller.update(cx, |state, cx| {
            following = state.is_following_tail();
            state.append(added, cx);
        });
        // tdesktop reveals a few new rows at the bottom of a history that
        // is pinned there (`itemRevealDuration`); an inactive window just
        // snaps.
        if following
            && !newer_page
            && prev_count > 0
            && added <= NEW_ROW_REVEAL_MAX
            && self.frame.window_active.get()
            && self.frame.motion.list_fills.get()
        {
            self.frame
                .motion
                .start_reveal(prev_count, quill::clock::Instant::now());
        }
        // A sent message turns a freeform wallpaper.
        if following && !newer_page && outgoing {
            self.rotate_wallpaper_on_send(cx);
        }
    }

    /// Where the reader's scroll goal stands with the rows this render
    /// shows.
    fn scroll_goal_now(&self, thread: Option<&ThreadWindow>) -> GoalCheckResult {
        match (self.history.aim.goal(), thread) {
            (None, _) => GoalCheckResult::Waiting,
            (Some(ScrollGoal::ThreadRoot { thread_id }), Some(thread))
                if thread.thread_id == thread_id
                    && thread.older == quill::state::OlderEnd::Complete =>
            {
                GoalCheckResult::Due
            }
            (Some(ScrollGoal::ThreadRoot { thread_id }), Some(thread))
                if thread.thread_id == thread_id =>
            {
                GoalCheckResult::Waiting
            }
            // The thread closed, or another one opened: the goal goes.
            (Some(ScrollGoal::ThreadRoot { .. }), _) => GoalCheckResult::Stale,
        }
    }

    /// Scroll to the goal, now that the rows are in, and let it go.
    fn reach_scroll_goal(&mut self, cx: &mut Context<Self>) {
        if self.history.rows.is_empty() {
            return;
        }
        let Some(goal) = self.history.aim.take_goal() else {
            return;
        };
        self.end_landing();
        self.cancel_unread_seek();
        match goal {
            ScrollGoal::ThreadRoot { .. } => self.history.scroller.update(cx, |state, cx| {
                state.scroll_to_item(0, cx);
            }),
        }
    }

    /// After rows were built or spliced: note the list's ends, anchor a
    /// new window and scroll to a new jump target.
    fn rows_replaced(
        &mut self,
        history_key: quill::state::ScrollKey,
        jump: Option<(u64, MessageId)>,
        cx: &mut Context<Self>,
    ) {
        let rows = &self.history.rows;
        self.history.ends = rows
            .first()
            .and_then(HistoryRow::first_id)
            .zip(rows.last().and_then(HistoryRow::last_id));
        self.history_a11y_rows_changed(cx);
        // A new or replaced window: start at the saved position, else the
        // jump target, else the "Unread messages" divider, else the bottom.
        if self.history.anchor.is_anchoring() && !self.history.rows.is_empty() {
            self.history.anchor.placed();
            self.anchor_opened_history(history_key, jump, cx);
        }
        self.land_new_jump(jump, cx);
    }

    /// A jump (search hit, reply, pinned message): bring the message to
    /// the middle of the view once per jump. Jumps are told apart by their
    /// serial, so the same message asked for again lands again.
    fn land_new_jump(&mut self, jump: Option<(u64, MessageId)>, cx: &mut Context<Self>) {
        if jump == self.history.anchor.landed() {
            return;
        }
        // A jump counts as landed once a row holds its message: the rows of
        // a topic or thread it opened may still be on their way.
        match jump {
            Some((_, target)) => {
                if self.start_landing(super::landing::LandingGoal::Message(target), cx) {
                    self.history.anchor.set_landed(jump);
                }
            }
            None => self.history.anchor.set_landed(None),
        }
    }
}
