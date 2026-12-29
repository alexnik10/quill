//! Methods moved out of `conversation.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::chrome::bars::{
    BarLine, bar_padding, beside_field, field_button, field_row, in_field_place, over_emoji_button,
};
use crate::ui::chrome::frame::ConversationFrame;
use quill::lang::{keys, tr};
use quill::style::{EmojiPlace, KeyboardPlace};

impl QuillApp {
    /// One part of the open chat's column: the composer
    /// (`ConversationPart::Bottom`) renders as its own cached slice, so
    /// typing and the caret's blink don't rebuild the history
    /// (`app_slice`).
    ///
    /// The rows above the history (the calls, the header, the chat's bars)
    /// and under it (the strips, the composer, its ends) are built once each;
    /// the frame places them. Stacked, the calls and the strips join the
    /// history's part and the composer's part holds the rest. Floating, the
    /// header card takes the rows above (`floating_bars`) and the composer's
    /// card the rows under.
    pub(in crate::ui) fn conversation(
        &mut self,
        part: ConversationPart,
        forum_on_screen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mode = self.pane_mode();
        let frame = self.conversation_frame();
        match part {
            ConversationPart::Bars => self.floating_bars(mode, window, cx),
            ConversationPart::Top => {
                crate::ui::frame_clock::trace_slice_render("history");
                // One instant for the rows work and the dust of this frame,
                // in panes that build no rows too.
                self.pin_vanish_now();
                let history = self.history_pane(mode, forum_on_screen, window, cx);
                let dust = self.vanish_overlay(cx);
                let (calls, strips) = match frame {
                    ConversationFrame::Stacked => (self.call_rows(window, cx), self.strip_rows(cx)),
                    ConversationFrame::Floating(_) => (Vec::new(), Vec::new()),
                };
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .children(calls)
                    .child(history)
                    .children(strips)
                    // A deleted message's dust drifts over everything.
                    .children(dust.map(super::anim_layer::occluder))
                    .into_any_element()
            }
            ConversationPart::Bottom => {
                let rows = self.composer_rows(mode, cx);
                // Floating: what sits under the history is one card, when
                // there is something besides the strips.
                let (strips, card) = match frame {
                    ConversationFrame::Floating(_) => (self.strip_rows(cx), !rows.is_empty()),
                    ConversationFrame::Stacked => (Vec::new(), false),
                };
                div()
                    .when(card, |this| self.stack_card(this, cx))
                    .relative()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .children(strips)
                    .children(rows)
                    .into_any_element()
            }
        }
    }

    /// The history's part: the list, or the pane in its place.
    fn history_pane(
        &mut self,
        mode: PaneMode,
        forum_on_screen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match mode {
            PaneMode::Synthetic => div()
                .id("conversation-history")
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .role(Role::Log)
                .aria_label(tr(keys::Q_CHAT_MESSAGE_HISTORY))
                .child(self.chat.clone())
                .into_any_element(),
            PaneMode::Connecting => pane_placeholder(
                tr(keys::Q_CHAT_NOT_SIGNED_IN),
                tr(keys::Q_CHAT_SIGN_IN_TO_SEE_YOUR),
                cx,
            )
            .into_any_element(),
            PaneMode::Ready => self
                .session_history(forum_on_screen, window, cx)
                .into_any_element(),
        }
    }

    /// The bars of a call, the player and a capture notice, top to bottom.
    pub(super) fn call_rows(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        [
            self.player_bar(window, cx)
                .map(IntoElement::into_any_element),
            self.call_bar(cx)
                .or_else(|| self.group_call_bar(cx))
                .map(IntoElement::into_any_element),
            self.capture_notice(cx).map(IntoElement::into_any_element),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The strips between the history and the composer: the bottom tab
    /// strip and the busy-decline banner.
    fn strip_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        [
            self.subsection_tabs_strip(SubsectionTabsMode::Bottom, cx)
                .map(IntoElement::into_any_element),
            // Phase C2i: busy-decline banner — the calls that arrived
            // while another call was active were declined with
            // `discardCall` (TDLib has no hold/swap API). Dismissible.
            self.call_busy_banner(cx).map(IntoElement::into_any_element),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The composer, or the note in its place, and the chat's ends under
    /// it (the channel footer, the bottom action bar), top to bottom.
    fn composer_rows(&mut self, mode: PaneMode, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if matches!(mode, PaneMode::Ready)
            && let Some(chat_id) = self.open_pinned_view_chat()
        {
            return vec![self.pinned_messages_footer(chat_id, cx)];
        }
        let composer = self.composer_available(mode);
        let mut rows = Vec::new();
        if composer {
            rows.push(self.composer_block(mode, cx));
        }
        if let Some(note) = self.composer_note(mode, composer) {
            rows.push(self.composer_note_row(note, cx));
        }
        if !self.thread_pending() {
            rows.extend(self.channel_footer(cx).map(IntoElement::into_any_element));
            rows.extend(
                self.bottom_action_bar(cx)
                    .map(IntoElement::into_any_element),
            );
        }
        rows
    }

    /// The note shown in the composer's place, if any.
    fn composer_note(&self, mode: PaneMode, composer: bool) -> Option<String> {
        match mode {
            PaneMode::Connecting => Some(tr(keys::Q_CHAT_SIGN_IN_TO_SEND_MESSAGES).to_string()),
            PaneMode::Ready if !composer && self.session().is_some_and(|s| s.is_frozen()) => {
                Some(tr(keys::Q_CHAT_YOUR_ACCOUNT_IS_FROZEN_AND_2).to_string())
            }
            PaneMode::Ready if !composer => {
                let open = self.session().and_then(|s| s.open_chat_id());
                let in_topic = self
                    .session()
                    .is_some_and(|s| s.open_forum_topic().is_some());
                let is_channel = open.is_some_and(|id| {
                    self.session()
                        .and_then(|s| s.chats.get(&id.0).map(|c| c.is_channel()))
                        .unwrap_or(false)
                });
                if is_channel || self.saved_readonly() || self.bottom_action().is_some() {
                    // The join/leave footer replaces the plain note for
                    // channels; Saved sublists need none.
                    None
                } else if let Some(reason) = self.composer_restriction() {
                    Some(reason)
                } else if in_topic {
                    // Parity slice 4: closed topics and a missing send
                    // permission hide the composer with an explanatory note.
                    let topic_closed = open.is_some_and(|id| {
                        self.session().is_some_and(|s| {
                            s.open_topic_info(id)
                                .is_some_and(|t| s.topic_closed_to_viewer(id, &t))
                        })
                    });
                    let send_allowed = self.open_chat_takes_messages();
                    if topic_closed {
                        Some(tr(keys::Q_CHAT_THIS_TOPIC_IS_CLOSED_NEW).to_string())
                    } else if !send_allowed {
                        Some(tr(keys::Q_CHAT_YOU_DONT_HAVE_PERMISSION_TO).to_string())
                    } else {
                        // The topic's info hasn't loaded yet; the composer
                        // appears once it arrives.
                        Some(tr(keys::Q_CHAT_LOADING_TOPIC).to_string())
                    }
                } else if open.is_none() {
                    Some(tr(keys::Q_CHAT_SELECT_A_CHAT_TO_START).to_string())
                } else {
                    // Phase B1: secret chats that can't send yet explain why
                    // instead of the generic unsupported note.
                    self.secret_composer_note()
                        .or_else(|| {
                            self.session()
                                .and_then(|s| {
                                    open.and_then(|id| {
                                        s.chats.get(&id.0).and_then(|c| c.kind.gate_reason())
                                    })
                                })
                                .map(str::to_string)
                        })
                        .or(Some(
                            tr(keys::Q_CHAT_THIS_CONVERSATION_TYPE_IS_NOT).to_string(),
                        ))
                }
            }
            _ => None,
        }
    }

    /// The note in the composer's place as a row.
    fn composer_note_row(&self, note: String, cx: &mut Context<Self>) -> AnyElement {
        // A rights restriction is centered like tdesktop's
        // `TextErrorSendRestriction`; other notes stay left.
        let centered = self.composer_restriction().is_some();
        let delete_closed = self.open_closed_secret_chat_to_delete();
        let shape = self.shape();
        div()
            .id("composer-note")
            .test_support()
            .px_3()
            .map(|this| in_field_place(this, &shape))
            .map(|this| self.bar_frame(this, BarLine::Over, cx))
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .when_some(delete_closed, |this, chat_id| {
                this.flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(note.clone())
                    .child(
                        Button::new("secret-chat-closed-delete")
                            .label(tr(keys::Q_CHAT_DELETE_CHAT))
                            .danger()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_delete_chat_confirm(chat_id, cx);
                            })),
                    )
            })
            .when(delete_closed.is_none(), |this| {
                // Higher than its text, the bar has it in the middle.
                this.when(shape.in_field_place_height().is_some(), |this| {
                    this.flex().flex_col().justify_center()
                })
                .when(centered, |this| this.text_center())
                .child(note)
            })
            .into_any_element()
    }

    /// The composer with its bars, popups and input row.
    fn composer_block(&mut self, mode: PaneMode, cx: &mut Context<Self>) -> AnyElement {
        // `None`: the chat takes no polls at all, so no Poll entry. Else
        // whether the viewer's rights allow one.
        let polls_allowed = self.session().and_then(|session| {
            let chat = session.chats.get(&session.open_chat_id()?.0)?;
            session
                .chat_takes_polls(chat)
                .then(|| session.may_send_polls(chat))
        });
        let show_attach = matches!(mode, PaneMode::Ready) && !self.chat_ui.is_editing();
        // Something to send (text, an attachment, an edit): the
        // composer shows Send instead of the mic.
        // A rich draft shown in place of the field sends too.
        let rich_preview = self.rich_draft_preview(cx);
        // Picked files wait in the send box, which takes the field
        // as its caption and everything that hangs off it
        // (`send_card`): the bar under the box rests.
        let boxed = self.send_box_shown();
        let sendable = !show_attach
            || self.forward_bar_here()
            || rich_preview.is_some()
            || (!boxed && !self.composer.read(cx).value().trim().is_empty());
        let shape = self.shape();
        let keyboard = self.custom_keyboard_panel(cx);
        let (keyboard_over, keyboard_under) = match shape.bot_keyboard_place {
            KeyboardPlace::AboveField => (keyboard, None),
            KeyboardPlace::BelowField => (None, keyboard),
        };
        let button = shape.composer_button();
        let emoji = show_attach.then(|| field_button(self.composer_emoji_button(cx), button));
        let (emoji_first, emoji_last) = match shape.composer_emoji_place {
            EmojiPlace::First => (emoji, None),
            EmojiPlace::Last => (None, emoji),
        };
        div()
            .id("composer-file-drop")
            .test_support()
            .relative()
            // The emoji / sticker / GIF popover floats above the
            // composer, anchored to its left edge.
            .when_some(self.media_panel_reveal(cx), |this, panel| {
                // Over the history: animations under it are
                // drawn by the conversation (`anim_layer`).
                this.child(over_emoji_button(panel, &shape))
            })
            // tdesktop shows the recording video message as a
            // camera circle over the chat.
            .when_some(self.round_record_overlay(cx), |this, circle| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(relative(1.))
                        .pb(px(24.))
                        .flex()
                        .justify_center()
                        .child(super::anim_layer::occluder(circle)),
                )
            })
            .px_3()
            .map(|this| bar_padding(this, self.shape().composer_padding()))
            .map(|this| self.composer_frame(this, cx))
            .flex()
            .flex_col()
            .gap_2()
            .when(self.recording_here(), |this| {
                this.child(self.record_bar(cx))
            })
            .when_some(self.chat_ui.forward_result.clone(), |this, result| {
                this.child(self.forward_success_banner(&result, cx))
            })
            .when(
                self.forward_draft().is_some()
                    && !self.share.forward.picker_open()
                    && !self.forward_bar_here()
                    // Selecting here: the header carries the buttons.
                    && !self
                        .session()
                        .and_then(|s| s.open_chat_id())
                        .is_some_and(|chat| self.selecting_in(chat)),
                |this| {
                    this.when_some(self.forward_draft(), |this, draft| {
                        this.child(self.forward_selection_banner(&draft, cx))
                    })
                },
            )
            .children(self.forward_bar_slot(cx))
            // Phase S2: inline-bot warning banner for secret chats.
            // Gated on the open chat still being one: a pending
            // alert from a previous chat never renders elsewhere.
            .when(
                self.chat_ui.bot_alert.is_pending() && self.open_chat_is_secret(),
                |this| this.child(self.inline_bot_alert_banner(cx)),
            )
            .children(self.composer_edit_bar_slot(cx))
            .children(self.composer_reply_bar_slot(cx))
            .when_some(self.suggest_bar_panel(cx), |this, bar| this.child(bar))
            .when_some(self.reply_quote_panel(cx), |this, panel| this.child(panel))
            // B1: bot custom keyboard (`replyMarkupShowKeyboard`)
            // above the composer.
            .children(keyboard_over)
            // Force-reply keyboard bar (`replyMarkupForceReply`)
            // above the composer.
            .when_some(self.force_reply_panel(cx), |this, panel| this.child(panel))
            // Phase 3.3: `/` command menu above the composer.
            .when_some(
                (!boxed).then(|| self.mention_menu_dropdown(cx)).flatten(),
                |this, panel| this.child(panel),
            )
            .when_some(
                (!boxed).then(|| self.suggest_menu_dropdown(cx)).flatten(),
                |this, panel| this.child(panel),
            )
            .when_some(
                (!boxed).then(|| self.command_menu_dropdown(cx)).flatten(),
                |this, panel| this.child(panel),
            )
            // Bots slice: `@bot` inline-results dropdown above
            // the composer (mutually exclusive with the `/`
            // menu — see `sync_command_menu`).
            .when_some(
                (!boxed).then(|| self.inline_results_dropdown(cx)).flatten(),
                |this, panel| this.child(panel),
            )
            .when_some(
                (!boxed).then(|| self.sticker_suggestions_row(cx)).flatten(),
                |this, row| this.child(row),
            )
            .when_some(
                (!boxed)
                    .then(|| self.animated_emoji_suggestion(cx))
                    .flatten(),
                |this, row| this.child(row),
            )
            // Phase A1: slow-mode countdown. The composer stays
            // usable (typing is fine) but sends are blocked
            // until the wait expires; the send button shows the
            // remaining time (`composer_send_button`) and
            // the button asks the frame clock for a frame a second.
            // Non-default send options as clearable chips; the
            // schedule picker opens above the input.
            // Pickers open directly above the input, next to the
            // buttons that summon them.
            // The share box's schedule step shows inside its dialog.
            .when(!boxed && self.chat_ui.schedule_popup_shown(), |this| {
                this.child(self.schedule_popup(cx))
            })
            .when_some(self.paid_messages_notice(cx), |this, row| this.child(row))
            .when_some(
                (!boxed).then(|| self.composer_options_row(cx)).flatten(),
                |this, row| this.child(row),
            )
            // MED4: detected-URL chip (send-time preview
            // control) and caption bar (above/below toggle
            // while editing a caption, n / max counter).
            .when_some(self.preview_chip(cx), |this, chip| this.child(chip))
            .when_some(self.edit_replacement_chip(cx), |this, chip| {
                this.child(chip)
            })
            .when_some(self.caption_bar(cx), |this, bar| this.child(bar))
            .when_some(
                (!boxed).then(|| self.text_limit_bar(cx)).flatten(),
                |this, bar| this.child(bar),
            )
            // kit Phase 5: the composer input row — attach and
            // emoji/sticker pickers, the borderless growing
            // kit Textarea (auto_grow on the state sizes
            // it; no fixed height, no custom focus ring or
            // placeholder machinery), the voice/video record
            // button, and the round send button.
            .child(
                div()
                    .id("composer-input-row")
                    .test_support()
                    .relative()
                    .flex()
                    .items_end()
                    .gap(px(shape.composer_gap))
                    .map(|row| field_row(row, show_attach, &shape))
                    .when(show_attach, |row| {
                        row.when_some(self.bot_menu_button(cx), |row, menu| {
                            row.child(beside_field(menu, &shape))
                        })
                        .child(
                            self.ai_compose_attach_column(
                                self.attach_menu_button(polls_allowed, cx)
                                    .into_any_element(),
                                cx,
                            ),
                        )
                        .children(emoji_first)
                        .when(rich_preview.is_none() && shape.format_button(), |row| {
                            row.child(self.format_menu_button(cx))
                        })
                    })
                    .when(!show_attach, |row| row.children(self.ai_compose_button(cx)))
                    .when_some(rich_preview, |row, preview| row.child(preview))
                    // The field, or its empty seat while the
                    // send box holds it.
                    .child(if boxed {
                        div().flex_1().min_w_0().into_any_element()
                    } else {
                        self.composer_field(cx).into_any_element()
                    })
                    // Scheduled-messages button while the chat has
                    // any (`updateChatHasScheduledMessages`).
                    .when_some(self.scheduled_messages_button(cx), |row, button| {
                        row.child(button)
                    })
                    // Show / hide the bot's reply keyboard, or
                    // tdesktop's `/` button.
                    .when_some(self.composer_bot_button(cx), |row, bot| {
                        row.child(field_button(bot, button))
                    })
                    .when_some(self.suggest_post_toggle(cx), |row, toggle| {
                        row.child(field_button(toggle, button))
                    })
                    // "Send as" identity of the chat
                    // (`chat.message_sender_id`).
                    .when_some(self.send_as_button(cx), |row, sender| {
                        row.child(beside_field(sender, &shape))
                    })
                    .children(emoji_last)
                    // Telegram Desktop's round button: the mic
                    // while there's nothing to send, Send once
                    // there is, Save when editing, the slow-mode
                    // countdown while the chat is rate-limited.
                    .child(self.composer_send_button(show_attach, sendable, cx))
                    // Emoji for `:word` or a pointed-at word,
                    // as wide as the row.
                    .when_some(
                        (!boxed).then(|| self.emoji_bar_overlay(cx)).flatten(),
                        |row, bar| row.child(bar),
                    ),
            )
            // M2: rich editor block bar + live block preview
            // under the textarea while the editor is open.
            .when(self.chat_ui.rich.editor_open(), |this| {
                this.child(self.rich_editor_bar(cx))
            })
            .children(keyboard_under)
            .into_any_element()
    }

    pub(in crate::ui) fn session_history(
        &mut self,
        forum_on_screen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        super::video_player::warm_decoder(cx);
        let tabs_left = self.subsection_tabs_column(cx);
        // Stacked, the header and the bars head the history; floating,
        // they are the header card's (`floating_bars`).
        let (header, bars) = match self.conversation_frame() {
            ConversationFrame::Stacked => {
                let (header, bars) = self.history_bars(cx);
                (Some(header), bars)
            }
            ConversationFrame::Floating(_) => (None, Vec::new()),
        };
        let body = self.history_body(tabs_left, forum_on_screen, window, cx);
        div()
            .id("conversation-history")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .children(header)
            .children(bars)
            .child(body)
    }

    /// The history's body: the message list, or the pane that stands in
    /// for it, beside the left tab column when the chat has one.
    #[inline(never)]
    fn history_body(
        &mut self,
        tabs_left: Option<AnyElement>,
        forum_on_screen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(chat_id) = self.open_pinned_view_chat() {
            return self.pinned_messages_body(chat_id, cx);
        }
        let session = self.session();
        let open = session.and_then(|s| s.open_chat_id());
        let title = open
            .and_then(|id| session.and_then(|s| s.chats.get(&id.0).map(|c| c.title.clone())))
            .unwrap_or_else(|| tr(keys::Q_CHAT_NO_CHAT_SELECTED).into());
        let supported = open
            .and_then(|id| session.and_then(|s| s.chats.get(&id.0).map(|c| c.supported())))
            .unwrap_or(false);
        let gate = open.and_then(|id| {
            session.and_then(|s| s.chats.get(&id.0).and_then(|c| c.kind.gate_reason()))
        });
        let main_history = open.and_then(|id| session.and_then(|s| s.histories.get(&id.0)));
        let main_empty = (main_history.is_none_or(|h| h.messages.is_empty())
            || open.is_some_and(|id| session.is_some_and(|s| s.history_loading(id))))
            && !open.is_some_and(|id| self.vanishing_in_emptied(id));
        // kit Phase 3: owned — `history_message_list` takes `&mut self`,
        // so the chat summary can't borrow the session here.
        let chat: Option<ChatSummary> =
            open.and_then(|id| session.and_then(|s| s.chats.get(&id.0).cloned()));
        let media_roots = self.media_display_roots();
        let sender_name = title.clone();
        let highlight_id = session.and_then(|s| match s.search.chat_search.jump {
            ChatSearchJump::Ready { message_id } | ChatSearchJump::Loading { message_id, .. } => {
                Some(message_id)
            }
            // Where the message is shown is not decided yet.
            ChatSearchJump::Locating { .. }
            | ChatSearchJump::Move { .. }
            | ChatSearchJump::None
            | ChatSearchJump::Missing { .. } => None,
        });
        // Phase 5.1: forum supergroups render a topic list instead of the
        // general history; a selected topic renders its own history.
        let is_forum = chat.as_ref().is_some_and(|c| c.is_forum_chat());
        // Subsection tabs: bots with topics and forums with tabs show "All"
        // (the chat) plus topic tabs instead of the topic list.
        let has_topics = open.is_some_and(|id| session.is_some_and(|s| s.chat_has_topics(id)));
        let tabs_used =
            open.is_some_and(|id| session.is_some_and(|s| s.subsection_tabs_used_for(id)));
        let open_topic = session.and_then(|s| s.open_forum_topic());
        let topic_history = match (open, open_topic) {
            (Some(id), Some(topic_id)) => {
                session.and_then(|s| s.threads.topic_histories.get(&(id.0, topic_id)))
            }
            _ => None,
        };
        let topic_empty = topic_history.is_none_or(|h| h.messages.is_empty());
        let topic_key_ids = open.zip(open_topic);
        let topic_loading = topic_empty
            && topic_key_ids.is_some_and(|(id, topic)| {
                session.is_some_and(|s| s.topic_history_loading(id, topic))
            });
        let topic_failed = topic_empty
            && topic_key_ids.is_some_and(|(id, topic)| {
                session.is_some_and(|s| s.topic_history_load_failed(id, topic))
            });
        // Channel comments / group reply thread of the open chat.
        let thread_open = open
            .and_then(|id| session.and_then(|s| s.thread_for_chat(id)))
            .filter(|thread| !matches!(thread.status, quill::state::ThreadStatus::Failed(_)));
        let thread_pending = session.is_some_and(Session::thread_unavailable);
        // Saved Messages: the sublist list, one sublist or a tag filter.
        let saved_mode = self.saved_mode();
        let saved_rows = self.saved_rows_input(highlight_id);
        // A pane in the list's place keeps clear of the pills.
        let frame = self.conversation_frame().pane_frame();
        let pane = move |pane: AnyElement| match frame {
            Some(frame) => frame.wrap(pane),
            None => pane,
        };
        super::subsection_tabs::with_left_column(
            tabs_left,
            px(self.shape().card_margin),
            if let Some(reason) = gate {
                pane(
                    pane_placeholder(tr(keys::Q_CHAT_UNSUPPORTED_CHAT), reason, cx)
                        .into_any_element(),
                )
            } else if open.is_none() {
                pane(
                    pane_placeholder(
                        tr(keys::Q_CHAT_SELECT_A_CHAT),
                        tr(keys::Q_CHAT_CHOOSE_A_CONVERSATION_FROM_THE),
                        cx,
                    )
                    .into_any_element(),
                )
            } else if !supported {
                pane(
                    pane_placeholder(
                        tr(keys::Q_CHAT_UNSUPPORTED_CHAT),
                        tr(keys::Q_CHAT_THIS_CONVERSATION_TYPE_IS_NOT),
                        cx,
                    )
                    .into_any_element(),
                )
            } else if saved_mode == Some(super::saved_sublists::SavedMode::Sublists) {
                pane(self.saved_sublists_pane(cx))
            } else if let Some((key, rows)) = saved_rows {
                let list = self.history_message_list(
                    "saved-history",
                    rows,
                    chat.as_ref(),
                    &sender_name,
                    highlight_id,
                    media_roots,
                    window,
                    cx,
                );
                self.history.rows_key = Some(key);
                let failed = self
                    .saved_history()
                    .is_some_and(|(_, history)| history.older == quill::state::OlderEnd::Failed)
                    .then_some(super::older_retry::OlderRetryFor::Saved);
                let list = super::older_retry::with_older_retry(list, failed, cx);
                self.saved_filter_stage(list, window, cx)
            } else if thread_pending {
                pane(self.thread_status_pane(cx))
            } else if let Some(thread) = thread_open {
                let (key, rows) = self.thread_rows_input(thread, highlight_id);
                let failed = (thread.history.older == quill::state::OlderEnd::Failed)
                    .then_some(super::older_retry::OlderRetryFor::Thread);
                let newer = thread
                    .history
                    .newer_failed()
                    .then_some(super::older_retry::NewerRetryFor::Thread);
                let list = self.history_message_list(
                    "thread-history",
                    rows,
                    chat.as_ref(),
                    &sender_name,
                    highlight_id,
                    media_roots,
                    window,
                    cx,
                );
                self.history.rows_key = Some(key);
                let list = super::older_retry::with_older_retry(list, failed, cx);
                let list = super::older_retry::with_newer_retry(list, newer, cx);
                self.thread_history_pane(list, cx)
            } else if is_forum
                && open_topic.is_none()
                && !tabs_used
                && open.is_some_and(|id| session.is_some_and(|s| s.chat_views_as_topics(id)))
            {
                // Phase 5.1: opening a forum supergroup shows its topics;
                // with the topic column on screen the pane only asks for
                // a choice.
                if forum_on_screen {
                    pane(self.pane_note(
                        tr(keys::Q_CHAT_CHOOSE_A_TOPIC),
                        tr(keys::Q_CHAT_PICK_A_TOPIC_FROM_THE),
                        cx,
                    ))
                } else {
                    pane(self.forum_topics_pane(open, cx).into_any_element())
                }
            } else if has_topics && open_topic.is_some() {
                // Phase 5.1: per-topic history — same history component,
                // fed from the topic history store (`searchChatMessages`
                // with `topic_id`).
                if topic_failed {
                    pane(
                        self.topic_load_failed_row(&sender_name, window, cx)
                            .into_any_element(),
                    )
                } else if topic_loading {
                    pane(
                        self.history_placeholder_list(
                            "topic-loading",
                            &sender_name,
                            tr(keys::Q_CHAT_LOADING_TOPIC),
                            history_skeleton().into_any_element(),
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                } else if topic_empty {
                    pane(
                        self.history_placeholder_list(
                            "topic-empty",
                            &sender_name,
                            tr(keys::Q_CHAT_NO_MESSAGES_IN_THIS_TOPIC_2),
                            self.pane_note(
                                tr(keys::Q_CHAT_NO_MESSAGES_IN_THIS_TOPIC),
                                tr(keys::Q_CHAT_NO_MESSAGES_IN_THIS_TOPIC_2),
                                cx,
                            ),
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                } else {
                    let (key, rows) =
                        self.topic_rows_input(open, open_topic, topic_history, highlight_id);
                    let failed = topic_history
                        .is_some_and(|h| h.older == quill::state::OlderEnd::Failed)
                        .then_some(super::older_retry::OlderRetryFor::Topic);
                    let newer = topic_history
                        .is_some_and(|h| h.newer_failed())
                        .then_some(super::older_retry::NewerRetryFor::Topic);
                    let list = self.history_message_list(
                        "topic-history",
                        rows,
                        chat.as_ref(),
                        &sender_name,
                        highlight_id,
                        media_roots,
                        window,
                        cx,
                    );
                    self.history.rows_key = Some(key);
                    let list = super::older_retry::with_older_retry(list, failed, cx);
                    super::older_retry::with_newer_retry(list, newer, cx)
                }
            } else if main_empty {
                // Phase S1: an empty secret chat shows TGX's end-to-end
                // encryption explainer (MessagesHolder TYPE_SECRET_CHAT_INFO:
                // "Secret Chats" + EncryptedDescription1-4) instead of the
                // generic placeholder.
                let is_secret = chat
                    .as_ref()
                    .is_some_and(|c| matches!(c.kind, ChatKind::Secret { .. }));
                // kit Phase 9: no history entry yet means the first
                // getChatHistory batch is still in flight — show skeleton
                // message rows instead of the empty placeholder.
                let history_loading =
                    open.is_some_and(|id| session.is_some_and(|s| s.history_loading(id)));
                // R5: the first page failed or timed out — a Retry row
                // instead of an endless skeleton or a false "No messages".
                let history_failed =
                    open.is_some_and(|id| session.is_some_and(|s| s.history_load_failed(id)));
                // The first page is asked when the chat opens
                // (`select_chat_open`, `open_chat_window`); a send that
                // could not go out is the Failed row. Render only draws.
                if history_failed {
                    pane(self.history_load_failed(&sender_name, window, cx))
                } else if history_loading {
                    pane(
                        self.history_placeholder_list(
                            "history-loading",
                            &sender_name,
                            tr(keys::Q_CHAT_LOADING_2),
                            history_skeleton().into_any_element(),
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                } else if is_secret {
                    pane(
                        self.history_placeholder_list(
                            "secret-empty-history",
                            &sender_name,
                            tr(keys::Q_OPS_SECRET_CHATS),
                            self.secret_empty_explainer(cx).into_any_element(),
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                } else if let Some(intro) = self.bot_about_intro(chat.as_ref(), cx) {
                    pane(
                        self.history_placeholder_list(
                            "bot-about-history",
                            &sender_name,
                            tr(keys::BOT_DESCRIPTION),
                            intro,
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                } else if let Some(intro) = self.locked_intro(chat.as_ref(), cx) {
                    pane(
                        self.history_placeholder_list(
                            "locked-intro-history",
                            &sender_name,
                            tr(keys::Q_CHAT_NO_MESSAGES_YET_2),
                            intro,
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                } else if let Some(intro) = self.greeting_intro(chat.as_ref(), cx) {
                    pane(
                        self.history_placeholder_list(
                            "greeting-intro-history",
                            &sender_name,
                            tr(keys::CHAT_INTRO_DEFAULT_TITLE),
                            intro,
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                } else {
                    // tdesktop paints nothing for an empty group or channel
                    // it did not create; no developer text in the pane.
                    pane(
                        self.history_placeholder_list(
                            "empty-chat",
                            &sender_name,
                            tr(keys::Q_CHAT_NO_MESSAGES_YET_2),
                            div().flex_1().into_any_element(),
                            window,
                            cx,
                        )
                        .into_any_element(),
                    )
                }
            } else {
                let (key, rows) =
                    self.main_rows_input(open, open_topic, main_history, highlight_id);
                let older = main_history
                    .is_some_and(|h| h.load_failed())
                    .then_some(super::older_retry::OlderRetryFor::Chat);
                let newer = main_history
                    .is_some_and(|h| h.newer_failed())
                    .then_some(super::older_retry::NewerRetryFor::Chat);
                let list = self.history_message_list(
                    "session-history",
                    rows,
                    chat.as_ref(),
                    &sender_name,
                    highlight_id,
                    media_roots,
                    window,
                    cx,
                );
                self.history.rows_key = Some(key);
                let list = super::older_retry::with_older_retry(list, older, cx);
                let list = super::older_retry::with_newer_retry(list, newer, cx);
                self.saved_filter_stage(list, window, cx)
            },
        )
    }

    /// A reply thread's history under its root bar and info card.
    #[inline(never)]
    fn thread_history_pane(&mut self, list: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        // Floating: the two bars float with the others (`history_bars`).
        if let ConversationFrame::Floating(_) = self.conversation_frame() {
            return list;
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .children(self.thread_bars(cx))
            .child(list)
            .into_any_element()
    }

    /// The first page failed or timed out: the reason inside an empty
    /// `Role::List` with Retry as a sibling beside it.
    #[inline(never)]
    fn history_load_failed(
        &self,
        sender_name: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("history-load-failed")
            .flex_1()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_2()
            .p_6()
            .child(
                self.history_placeholder_list_inline(
                    "history-load-failed-list",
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
                Button::new("history-retry")
                    .label(tr(keys::Q_CHAT_RETRY))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.retry_history_load(cx);
                    })),
            )
            .into_any_element()
    }
}
