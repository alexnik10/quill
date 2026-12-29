//! Rendering of the full-pane Pinned Messages view: header, scrollable
//! timeline of real message bubbles, Go-to-Message action, and footer bar.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chrome::WallpaperSeat;
use super::super::chrome::bars::{BarLine, in_field_place};
use super::super::chrome::frame::HistoryInsets;
use super::super::conversation::day_separator;
use super::super::conversation::row_build::RowBuild;
use super::super::conversation::row_chrome::ChromeInputs;
use super::super::history::HistoryShared;
use super::super::history_row::HistoryRow;
use super::super::lean_buttons::ghost_text_button;
use super::super::message_actions::{confirm, confirm_hide_pinned};
use super::super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::*;
use gpui_kit::gpui::StyleRefinement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::go_to_message::{MessageListContext, go_to_message_offered};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr, trn};
use quill::state::{ChatSummary, HistoryMessage, PinnedOlder};
use quill::telegram::envelope::ChatKind;
use std::hash::{Hash, Hasher};

fn pinned_rows_signature(
    chat_id: ChatId,
    messages: &[HistoryMessage],
    chrome_epoch: u64,
    wide: bool,
    today: i64,
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    chat_id.0.hash(&mut hasher);
    messages.len().hash(&mut hasher);
    for msg in messages {
        msg.id.0.hash(&mut hasher);
        msg.date.hash(&mut hasher);
        msg.extras.edit_date.hash(&mut hasher);
        msg.media_album_id.hash(&mut hasher);
        msg.is_pinned.hash(&mut hasher);
        msg.interaction_info
            .as_ref()
            .map(|info| (info.view_count, info.forward_count))
            .hash(&mut hasher);
    }
    chrome_epoch.hash(&mut hasher);
    wide.hash(&mut hasher);
    today.hash(&mut hasher);
    hasher.finish()
}

impl QuillApp {
    /// Header bar for the full-pane Pinned Messages view: Back button (`←`)
    /// and localized pinned-message count title.
    pub(in crate::ui) fn pinned_messages_header(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total = self
            .session()
            .map_or(0, |session| session.pinned_total_count(chat_id));
        let title = if total > 0 {
            trn(keys::PINNED_MESSAGES_TITLE, total)
        } else {
            tr(keys::Q_CHAT_PINNED_MESSAGES).to_string()
        };
        let m = self.shape();
        let sizes = m.header_sizes();
        div()
            .id("pinned-messages-header")
            .px(px(sizes.side))
            .map(|this| crate::ui::chrome::bars::header_height(this, &sizes))
            .map(|this| self.header_frame(this, cx))
            .flex()
            .items_center()
            .gap(px(m.composer_gap))
            .child(
                Button::new("pinned-messages-back")
                    .icon(IconName::ArrowLeft)
                    .ghost()
                    .small()
                    .tooltip(tr(keys::Q_OPS_BACK))
                    .accessibility_label(tr(keys::Q_OPS_BACK))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_pinned_messages_view(cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(sizes.name.size))
                    .font_weight(FontWeight(sizes.name.weight))
                    .truncate()
                    .text_color(text_primary())
                    .child(title),
            )
            .into_any_element()
    }

    /// Bottom footer bar replacing the composer: "Unpin all N messages" for
    /// admins/members who can pin, or "Don't show pinned messages" for readers.
    pub(in crate::ui) fn pinned_messages_footer(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = self.session();
        let total = session.map_or(0, |s| s.pinned_total_count(chat_id));
        let newest = session
            .and_then(|s| s.pinned_list(chat_id).first().map(|m| m.id))
            .unwrap_or(MessageId(0));
        let can_pin = session
            .and_then(|s| s.chats.get(&chat_id.0))
            .is_some_and(|chat| chat.can_pin_messages());
        let action = if can_pin {
            ghost_text_button(
                "pinned-view-unpin-all",
                trn(keys::PINNED_UNPIN_ALL, total.max(1)),
                cx.listener(move |this, _, window, cx| {
                    let app = this.scoped_app(cx);
                    confirm(
                        window,
                        cx,
                        quill::selection_pin::UNPIN_ALL_QUESTION,
                        tr(keys::CONTEXT_UNPIN_FROM_TOP),
                        move |cx| {
                            let _ = app.update(cx, |this, cx| {
                                this.close_pinned_messages_view(cx);
                                this.unpin_all_messages(chat_id, cx);
                            });
                        },
                    );
                }),
            )
        } else {
            ghost_text_button(
                "pinned-view-hide",
                tr(keys::PINNED_HIDE_ALL),
                cx.listener(move |this, _, window, cx| {
                    let app = this.scoped_app(cx);
                    confirm_hide_pinned(window, cx, app, chat_id, newest);
                }),
            )
        };
        let m = self.shape();
        div()
            .id("pinned-messages-footer")
            .px(px(m.header_side_padding))
            .map(|this| in_field_place(this, &m))
            .map(|this| self.bar_frame(this, BarLine::Over, cx))
            .flex()
            .items_center()
            .justify_center()
            .child(action)
            .into_any_element()
    }

    /// Full scrollable chronological timeline of real message bubbles for all
    /// pinned messages of `chat_id` (oldest at top, newest at bottom, matching
    /// Telegram Desktop `HistoryView::PinnedSection`).
    pub(in crate::ui) fn pinned_messages_body(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = self.session();
        let chat: Option<ChatSummary> = session.and_then(|s| s.chats.get(&chat_id.0).cloned());
        let sender_name = chat
            .as_ref()
            .map(|c| c.title.clone())
            .unwrap_or_else(|| tr(keys::Q_CHAT_PINNED_MESSAGES).to_string());
        let is_secret = chat
            .as_ref()
            .is_some_and(|c| matches!(c.kind, ChatKind::Secret { .. }));
        let older_state = session
            .and_then(|s| s.pinned_fetch(chat_id)?.data())
            .map(|page| page.older)
            .unwrap_or(PinnedOlder::Complete);
        let first_loading = session
            .and_then(|s| s.pinned_fetch(chat_id))
            .is_some_and(|fetch| fetch.is_loading() && fetch.data().is_none());

        // Chronological order (oldest first, newest at bottom), matching
        // Telegram Desktop's `PinnedWidget::listIsLessInOrder`.
        let mut messages: Vec<HistoryMessage> = session
            .map(|s| s.pinned_list(chat_id).into_iter().rev().cloned().collect())
            .unwrap_or_default();

        if messages.is_empty() && first_loading {
            let skeleton = super::super::history::history_skeleton().into_any_element();
            return match self.conversation_frame().pane_frame() {
                Some(frame) => frame.wrap(skeleton),
                None => skeleton,
            };
        }

        let media_roots = self.media_display_roots();
        let mark = self.chrome_mark();
        let wide = self.chat_wide();
        let today = quill::local_time::civil_local(quill::local_time::now_unix()).day_number();
        let signature = pinned_rows_signature(chat_id, &messages, mark.epoch, wide, today);
        let media_signature = self.history_media_signature();

        let needs_rebuild = self.chat_ui.pinned_view.as_ref().is_none_or(|view| {
            view.chat_id != chat_id || view.rows_signature != signature || view.rows.is_empty()
        });

        if needs_rebuild {
            let built_rows = {
                let chrome_inputs = ChromeInputs {
                    session: self.session(),
                    chat: chat.as_ref(),
                    sender_name: &sender_name,
                    media_roots: &media_roots,
                    wide,
                    posts: self.shape().post_look(),
                    thread: None,
                };
                let row_build = RowBuild {
                    chrome: &chrome_inputs,
                    epoch: mark.epoch,
                    highlight: None,
                    unread_anchor: None,
                    is_secret,
                };
                let (rows, _) = self.build_rows(
                    std::mem::take(&mut messages),
                    Default::default(),
                    None,
                    &row_build,
                );
                rows
            };
            let count = built_rows.len();
            let ends = built_rows
                .first()
                .and_then(HistoryRow::first_id)
                .zip(built_rows.last().and_then(HistoryRow::last_id));
            if let Some(view) = self.chat_ui.pinned_view.as_mut() {
                let prev_count = view.scroller.read(cx).item_count();
                let prev_ends = view.ends;
                if prev_count == 0 {
                    view.scroller.update(cx, |state, cx| {
                        state.reset(count, cx);
                    });
                } else if count != prev_count {
                    match (ends, prev_ends) {
                        (Some((_, last)), Some((_, prev_last)))
                            if last == prev_last && count > prev_count =>
                        {
                            let added = count.saturating_sub(prev_count);
                            view.scroller.update(cx, |state, cx| {
                                state.prepend(added, cx);
                            });
                        }
                        _ => {
                            view.scroller.update(cx, |state, cx| {
                                state.splice(0..prev_count, count, cx);
                            });
                        }
                    }
                } else if media_signature != view.media_signature || ends != prev_ends {
                    view.scroller.update(cx, |state, cx| {
                        let _ = state.remeasure_items(0..count, cx);
                    });
                }
                view.rows = built_rows;
                view.ends = ends;
                view.rows_signature = signature;
                view.media_signature = media_signature;
            }
        } else if let Some(view) = self.chat_ui.pinned_view.as_mut()
            && media_signature != view.media_signature
        {
            let count = view.rows.len();
            view.media_signature = media_signature;
            view.scroller.update(cx, |state, cx| {
                let _ = state.remeasure_items(0..count, cx);
            });
        }

        // Keep shared media roots and chat palette ready for `render_history_row_body`.
        self.history.shared = HistoryShared { media_roots };
        let look = self.chat_look(Some(chat_id.0), cx);
        let seat = self.wallpaper_seat();
        let palette = self.history_palette(&look, cx);
        self.history.palette.set(palette);
        let insets = self.history_insets();
        let margin = self.shape().message_side_margin;
        if let Some(view) = self.chat_ui.pinned_view.as_mut()
            && view.insets_laid != insets
        {
            view.insets_laid = insets;
            let count = view.rows.len();
            if count > 0 {
                view.scroller.update(cx, |state, cx| {
                    let _ = state.remeasure_items(0..count, cx);
                });
            }
        }

        let Some(scroller) = self
            .chat_ui
            .pinned_view
            .as_ref()
            .map(|view| view.scroller.clone())
        else {
            return div().flex_1().into_any_element();
        };

        let weak = cx.weak_entity();
        let window_chat = self.windows.scope;
        let screen = self.screen_epoch();
        // Auto-load on scroll ONLY for `PinnedOlder::More` — never `Failed`,
        // which must wait for an explicit Retry click so row 0 cannot loop.
        let can_auto_load_older = older_state.can_auto_load();

        let top_banner: Option<AnyElement> = match older_state {
            PinnedOlder::Loading { .. } => Some(
                div()
                    .id("pinned-older-loading")
                    .w_full()
                    .when(insets != HistoryInsets::ZERO, |this| {
                        this.pt(insets.top).pl(insets.left).pr(insets.right)
                    })
                    .py_1p5()
                    .flex()
                    .justify_center()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_CHAT_LOADING))
                    .into_any_element(),
            ),
            PinnedOlder::Failed { .. } => Some(
                div()
                    .id("pinned-older-retry-bar")
                    .w_full()
                    .when(insets != HistoryInsets::ZERO, |this| {
                        this.pt(insets.top).pl(insets.left).pr(insets.right)
                    })
                    .py_1p5()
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
                        Button::new("pinned-older-retry")
                            .label(tr(keys::Q_CHAT_RETRY))
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.retry_more_pinned_messages(chat_id, cx);
                            })),
                    )
                    .into_any_element(),
            ),
            PinnedOlder::More { .. } | PinnedOlder::Complete => None,
        };

        let reveal = self.chat_ui.pinned_view.as_ref().map_or_else(
            || {
                super::super::motion::RevealMotion::Settled
                    .sample(false, cx.background_executor().now())
            },
            |view| {
                let mut motion = view.reveal.get();
                let sample = motion.sample(
                    super::super::surface_reveal::animate(cx),
                    cx.background_executor().now(),
                );
                view.reveal.set(motion);
                sample
            },
        );
        if reveal.active {
            self.request_animation_tick(60, cx);
        }

        let scroller_for_jump = scroller.clone();
        let body_content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when(reveal.active, |this| {
                this.opacity(0.35 + 0.65 * reveal.eased)
                    .pt(px(8. * (1. - reveal.eased)))
            })
            .children(top_banner)
            .child(super::super::anim_layer::effect_area(
                MessageScroller::new(
                    "pinned-messages-scroller",
                    scroller,
                    move |ix, window, cx| {
                        if ix == 0 && can_auto_load_older {
                            let weak = weak.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.in_screen_scope(screen, cx, |this, cx| {
                                        this.in_window_scope(window_chat, cx, |this, cx| {
                                            this.maybe_load_more_pinned_messages(chat_id, cx);
                                        })
                                    })
                                });
                            });
                        }
                        weak.update(cx, |this, cx| {
                            this.render_pinned_row(ix, chat_id, window, cx)
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                    },
                )
                .with_row_style(StyleRefinement::default().pb(px(self.shape().message_gap)))
                .with_list_style(insets.list_style(margin))
                .with_jump_button_shown_after(px(480.))
                .with_jump_button_renderer({
                    let glass = crate::ui::glass::lens(crate::ui::glass::GlassRole::Control, cx);
                    move |button| {
                        let scroller = scroller_for_jump.clone();
                        crate::ui::glass::glass_button(button, glass)
                            .accessibility_label(tr(keys::Q_CHAT_JUMP_TO_BOTTOM_2))
                            .on_click(move |_, _, cx| {
                                scroller.update(cx, |state, cx| {
                                    let last = state.item_count().saturating_sub(1);
                                    state.scroll_to_item(last, cx);
                                });
                            })
                    }
                })
                .wrap_jump_button(move |button| {
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .pr(insets.right + px(16.))
                        .pb(insets.bottom)
                        .child(super::super::anim_layer::occluder(button))
                        .into_any_element()
                })
                .size_full()
                .min_h_0(),
            ));

        super::super::wallpaper::history_backdrop(
            div()
                .id("pinned-messages-timeline")
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .role(Role::Log)
                .aria_label(tr(keys::Q_CHAT_PINNED_MESSAGES)),
            seat,
            look.wallpaper.as_ref(),
            look.dimming,
            super::super::wallpaper_cache::Slot::History(cx.entity_id()),
        )
        .children(match seat {
            WallpaperSeat::History => self.wallpaper_fade(&look, cx),
            WallpaperSeat::Window => None,
        })
        .child(body_content)
        .child(self.history_width_probe(cx))
        .into_any_element()
    }

    fn render_pinned_row(
        &self,
        ix: usize,
        chat_id: ChatId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = self
            .chat_ui
            .pinned_view
            .as_ref()
            .and_then(|view| view.rows.get(ix))
        else {
            return div().into_any_element();
        };
        let joins = self
            .chat_ui
            .pinned_view
            .as_ref()
            .map(|view| crate::ui::history_row::Joins::of(&view.rows, ix))
            .unwrap_or_default();
        let first_id = row.first_id();
        let pending = row.first_message().is_some_and(|message| message.pending());
        let hover = &self.history.row_hover;
        let corner = hover.corner_actions(
            first_id,
            self.a11y_tree_wanted(window),
            self.history_insets(),
        );
        let palette = self.history.palette.get();
        let outgoing = super::super::chat_palette::row_is_outgoing(row);
        let can_preview = window.can_preview_files();
        let bubble = super::super::chat_palette::with_palette(palette, outgoing, || {
            self.render_history_row_body(row, joins, corner, can_preview, cx)
        });
        let bubble = match first_id {
            Some(id) => hover.area(id, bubble),
            None => bubble,
        };
        let wide = self.chat_wide();

        let go_to_button = first_id
            .filter(|id| go_to_message_offered(MessageListContext::Pinned, *id, pending))
            .map(|message_id| {
                Button::new(("pinned-go-to", message_id.0 as u64))
                    .icon(IconName::ArrowUpRight)
                    .ghost()
                    .small()
                    .tooltip(tr(keys::Q_CHAT_GO_TO_MESSAGE))
                    .accessibility_label(tr(keys::Q_CHAT_GO_TO_MESSAGE))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pinned_messages_go_to(chat_id, message_id, cx);
                    }))
            });

        let row_body = div()
            .id((
                "pinned-message-row",
                first_id.map_or(ix as u64, |id| id.0 as u64),
            ))
            .flex()
            .items_center()
            .w_full()
            .gap_1()
            .child(div().flex_1().min_w_0().child(bubble))
            .when_some(go_to_button, |this, btn| {
                this.child(div().flex_shrink_0().pr_2().child(btn))
            });

        div()
            .relative()
            .flex()
            .flex_col()
            .when_some(row.day_label(), |this, label| {
                this.child(super::super::chat_palette::with_palette(
                    palette,
                    false,
                    || {
                        super::super::chat_wide_ui::wide_column(
                            wide,
                            self.shape().message_side_margin,
                            day_separator(label, cx),
                        )
                    },
                ))
            })
            .child(row_body)
            .into_any_element()
    }
}
