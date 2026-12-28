//! Methods moved out of `message_actions.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::chrome::bars::{BarLine, bar_button, bar_padding};
use crate::ui::line_room::LineRoom;
use crate::ui::status_note::StatusNote;
use crate::ui::surface_reveal::{self, PinnedShown};
use quill::ids::AccountChat;
use quill::ids::TopicId;
use quill::lang::{keys, tr, tr_with};
use quill::state::preview_picture;
use quill::style::{BarButton, PinnedSizes, PinnedText};
use quill::telegram::envelope::effective_content;

/// `st::msgReplyBarSkip`: how far the swapped text slides.
const PINNED_SWAP_SHIFT: f32 = 10.;

/// The bar's title over its one-line preview.
fn pinned_bar_lines_block(title: String, preview: String, sizes: &PinnedSizes) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .when_some(sizes.line_height, |lines, line| lines.line_height(px(line)))
        .child(
            div()
                .text_size(px(sizes.label.size))
                .font_weight(FontWeight(sizes.label.weight))
                .text_color(accent())
                .child(title),
        )
        .child(
            div()
                .debug_selector(|| "pinned-preview".into())
                .text_size(px(sizes.preview))
                .truncate()
                .line_room(sizes.preview, sizes.line_height)
                .text_color(match sizes.color {
                    PinnedText::Text => text_primary(),
                    PinnedText::Muted => text_muted(),
                })
                .child(crate::ui::bidi_line::one_line_plain(
                    crate::ui::search_ui::one_line_preview(&preview),
                )),
        )
}

impl QuillApp {
    pub(in crate::ui) fn unpin_from_banner(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.unpin_chat_message(chat_id, message_id);
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_CHAT_UNPINNING)),
                Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_UNPIN)),
            });
            cx.notify();
            return;
        }
        if self.demo_session.is_some() {
            let json = format!(
                r#"{{"@type":"updateMessageIsPinned","chat_id":{},"message_id":{},"is_pinned":false}}"#,
                chat_id.0, message_id.0
            );
            if let Some(session) = self.demo_session.as_mut() {
                let dyn_sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
                if let Some(owned) = copy_and_parse(&json, &self.demo_ui.seq, &dyn_sink) {
                    session.apply(owned);
                }
            }
            cx.notify();
        }
    }

    /// Telegram Desktop's pinned bar: the pinned message at the bar's
    /// position, titled "Pinned message", "Previous message" or
    /// "Pinned message #N"; a segment per pinned message on the left. A
    /// click jumps to it and steps to the next older one. The right
    /// button unpins (or hides) a lone pin, or lists several.
    pub(in crate::ui) fn pinned_message_banner(
        &self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The bar slides open and shut (`Ui::SlideWrap` in tdesktop's
        // `PinnedBar`, `slideWrapDuration` 150 ms) and keeps drawing the
        // last pinned message while it slides shut (`surface_reveal`).
        let state = self.pinned_bar_state(chat_id);
        let now = surface_reveal::now_in(cx);
        let animate = surface_reveal::animate(cx);
        // A frame that is already following the bar draws none this time
        // (it cannot happen while a frame draws the banner once).
        let (drawn, moving) = {
            let mut presence = self.frame.surfaces.pinned_bar.try_borrow_mut().ok()?;
            let drawn = presence.follow(state, chat_id.0 as u64, animate, now);
            (drawn, presence.moving(now))
        };
        if moving {
            self.request_animation_tick(60, cx);
        }
        let drawn = drawn?;
        let content = self.pinned_message_banner_body(chat_id, &drawn, cx)?;
        Some(surface_reveal::slide_open(
            content,
            drawn.shown,
            self.frame.surfaces.pinned_bar_size.height.clone(),
            // The bar's height until it was laid out once.
            px(self.shape().pinned_bar_first_guess()),
            px(0.),
            surface_reveal::Attached::Top,
        ))
    }

    /// The pinned bar's memory key for `chat_id` in the account on screen
    /// (`None` with no session).
    /// What the bar's position and "hidden" are kept under: the chat, and
    /// the topic whose pins it shows.
    pub(in crate::ui) fn pinned_key(&self, chat_id: ChatId) -> Option<(AccountChat, TopicId)> {
        let session = self.session()?;
        Some((
            AccountChat::new(session.account.clone(), chat_id),
            session.pinned_topic(chat_id),
        ))
    }

    /// Which pinned message the bar shows, `None` while it shows none:
    /// nothing pinned, or the newest pin hidden.
    fn pinned_bar_state(&self, chat_id: ChatId) -> Option<PinnedShown> {
        let session = self.session()?;
        // A reply or comment thread has no pinned bar (tdesktop watches pins
        // only for a whole chat or a forum topic).
        if session.thread_for_chat(chat_id).is_some() {
            return None;
        }
        let list = session.pinned_list(chat_id);
        let newest = list.first()?.id;
        let key = self.pinned_key(chat_id)?;
        if self.history.hidden_pinned.get(&key) == Some(&newest) {
            return None;
        }
        let loaded = list.len();
        let count = session.pinned_total_count(chat_id).max(loaded);
        let index = self
            .history
            .pinned_cursor
            .get(&key)
            .copied()
            .unwrap_or(0)
            .min(loaded.saturating_sub(1));
        let item = list.get(index)?;
        let title = if index == 0 {
            tr(keys::PINNED_MESSAGE).to_string()
        } else if count == 2 {
            tr(keys::Q_CHAT_PREVIOUS_MESSAGE).to_string()
        } else {
            tr_with(
                keys::Q_CHAT_PINNED_MESSAGE,
                &[("count_index", &count.saturating_sub(index).to_string())],
            )
        };
        Some(PinnedShown {
            chat: chat_id.0,
            message: item.id.0,
            index,
            count,
            title,
            preview: effective_preview(item),
        })
    }

    /// `pinned_message_banner` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    #[inline(never)]
    fn pinned_message_banner_body(
        &self,
        chat_id: ChatId,
        drawn: &surface_reveal::Drawn<PinnedShown>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let shown = &drawn.value;
        let list = session.pinned_list(chat_id);
        // While the bar slides shut after an unpin the list may be empty.
        let newest = list
            .first()
            .map_or(MessageId(shown.message), |item| item.id);
        let count = shown.count;
        let index = shown.index;
        let message_id = MessageId(shown.message);
        let (title, preview) = (shown.title.clone(), shown.preview.clone());
        let can_pin = session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_pin_messages());
        // Up to four segments, oldest on top; the window follows the
        // shown message.
        let shown_segments = count.min(4);
        let position = count.saturating_sub(1).saturating_sub(index);
        let start = position
            .saturating_sub(shown_segments.saturating_sub(1))
            .min(count.saturating_sub(shown_segments));
        let segments = (0..shown_segments).map(|segment| {
            div()
                .flex_1()
                .w(px(2.))
                .rounded_full()
                .bg(if start + segment == position {
                    accent()
                } else {
                    accent().opacity(0.45)
                })
        });
        let sizes = self.shape().pinned_sizes();
        let picture = sizes.picture.and_then(|side| {
            let pinned = list.iter().find(|item| item.id == message_id)?;
            let content = effective_content(&pinned.content, pinned.ephemeral.as_ref());
            Some(pinned_picture(preview_picture(content)?, side))
        });
        let right = if count == 1 {
            pinned_bar_close_button(can_pin, chat_id, message_id, newest, sizes.button, cx)
        } else {
            pinned_bar_list_button(
                self.pinned_view_open_for(chat_id),
                chat_id,
                sizes.button,
                cx,
            )
        };
        // Stepping to another pinned message swaps the text the way
        // tdesktop's `MessageBar` does: the old lines slide out towards the
        // message that was shown, the new ones slide in from the other
        // side, cross-fading over `defaultMessageBar.duration` (160 ms).
        let previous = drawn
            .previous
            .as_ref()
            .filter(|_| drawn.swap < 1.)
            .map(|previous| {
                let lines = (previous.title.clone(), previous.preview.clone());
                (lines, previous.index < index)
            });
        let m = self.shape();
        let lines_height = px(m.pinned_bar_stripe);
        let lines = |title, preview| pinned_bar_lines_block(title, preview, &sizes);
        let text = match previous {
            None => lines(title, preview).into_any_element(),
            Some(((old_title, old_preview), up)) => {
                let swap = drawn.swap;
                let sign = if up { -1. } else { 1. };
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(lines_height)
                    .child(
                        lines(old_title, old_preview)
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(sign * PINNED_SWAP_SHIFT * swap))
                            .opacity(1. - swap),
                    )
                    .child(
                        lines(title, preview)
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(-sign * PINNED_SWAP_SHIFT * (1. - swap)))
                            .opacity(swap),
                    )
                    .into_any_element()
            }
        };
        Some(
            div()
                .id("pinned-message-bar")
                .test_support()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .map(|this| bar_padding(this, m.pinned_bar_padding()))
                .bg(bg_canvas())
                .map(|this| self.bar_frame(this, BarLine::Under, cx))
                .map(|this| self.pinned_bar_frame(this))
                .child(
                    div()
                        .id("pinned-message-jump")
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .flex_1()
                        .role(gpui_kit::Role::Button)
                        .aria_label(tr(keys::Q_CHAT_GO_TO_PINNED_MESSAGE))
                        .tab_index(0)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.jump_to_pinned_message(message_id, cx);
                            if let Some(key) = this.pinned_key(chat_id) {
                                this.history
                                    .pinned_cursor
                                    .insert(key, (index + 1) % count.max(1));
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .h(lines_height)
                                .children(segments),
                        )
                        .children(picture)
                        .child(text),
                )
                .child(right)
                .into_any_element(),
        )
    }

    pub(in crate::ui) fn jump_to_replied_message(
        &mut self,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.jump_to_replied_message(message_id) {
                    Ok(_) => chat_search_jump_note(&live.driver.session),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_JUMP_TO_MESSAGE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            let _ = session.begin_chat_search_jump(message_id);
            self.screen
                .connection
                .set_note_for(&self.screen.windows, chat_search_jump_note(session));
        }
        cx.notify();
    }
}

/// The small picture of a pinned photo or video.
fn pinned_picture(
    mini: std::sync::Arc<quill::telegram::envelope::MiniThumbnail>,
    side: f32,
) -> AnyElement {
    use crate::ui::image_budget::{SizedSource, sized_image};
    img(sized_image(SizedSource::Mini(mini), px(side)))
        .id("pinned-message-picture")
        .debug_selector(|| "pinned-message-picture".into())
        .size(px(side))
        .aspect_square()
        .flex_none()
        .rounded_sm()
        .object_fit(ObjectFit::Cover)
        .into_any_element()
}

/// The pinned bar's close button for a lone pin: unpins it, or for readers
/// hides the bar. Built in a frame of its own, like `lean_buttons`.
fn pinned_bar_close_button(
    can_pin: bool,
    chat_id: ChatId,
    message_id: MessageId,
    newest: MessageId,
    sizes: BarButton,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let button = Button::new("pinned-bar-close")
        .icon(gpui_kit::assets::IconName::X)
        .ghost()
        .small()
        .tooltip(if can_pin {
            tr(keys::CONTEXT_UNPIN_FROM_TOP)
        } else {
            tr(keys::Q_CHAT_HIDE)
        })
        .accessibility_label(if can_pin {
            tr(keys::Q_CHAT_UNPIN_MESSAGE)
        } else {
            tr(keys::Q_CHAT_HIDE_PINNED_MESSAGE)
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            let app = this.scoped_app(cx);
            if can_pin {
                confirm(
                    window,
                    cx,
                    tr(keys::PINNED_UNPIN_SURE),
                    tr(keys::CONTEXT_UNPIN_FROM_TOP),
                    move |cx| {
                        let _ = app.update(cx, |this, cx| {
                            this.unpin_from_banner(chat_id, message_id, cx);
                        });
                    },
                );
            } else {
                confirm_hide_pinned(window, cx, app, chat_id, newest);
            }
        }));
    bar_button(button, sizes).into_any_element()
}

/// The pinned bar's list button when several messages are pinned: opens the
/// full-pane Pinned Messages view (Telegram Desktop `HistoryView::PinnedSection`).
fn pinned_bar_list_button(
    open: bool,
    chat_id: ChatId,
    sizes: BarButton,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let button = Button::new("pinned-bar-list")
        .icon(gpui_kit::assets::IconName::List)
        .ghost()
        .small()
        .selected(open)
        .tooltip(tr(keys::Q_CHAT_PINNED_MESSAGES))
        .accessibility_label(tr(keys::Q_CHAT_PINNED_MESSAGES))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_pinned_messages_view(chat_id, cx);
        }));
    bar_button(button, sizes).into_any_element()
}
