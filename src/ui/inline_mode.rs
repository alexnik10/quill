//! Bots slice: `@botname query` inline mode in the composer.
//!
//! Typing `@botname query` at the composer start resolves the bot (local
//! user cache first, `searchPublicChat` otherwise), debounces
//! `getInlineQueryResults` (100ms, TGX `InlineSearchContext`), and shows a
//! selectable results dropdown above the composer. Picking a result sends
//! it via `sendInlineQueryResultMessage` and clears the composer (the
//! schema always clears the chat draft on that call).
//!
//! The trigger parser lives in `crate::composer` (pure, unit-tested);
//! this module owns the App-side sync, dropdown, keyboard/mouse picking,
//! and the secret-chat alert hookup. `src/ui/mod.rs` only declares the
//! module, holds the three fields, and calls in at the existing
//! composer/keystroke/render sites.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::gpui::{AnyElement, Context, Window};
use quill::composer::inline_query_trigger;
use quill::inline_grid::layout_results;
use quill::lang::{keys, tr};
use quill::state::{InlineBotResolve, InlineQueryFetch, InlineQuerySlot};
use quill::telegram::envelope::{InlineQueryResultSummary, InlineQueryResultsButton};
use std::time::Duration;

/// The secret-chat inline-bot warning (TGX `SecretChatContextBotAlert`).
/// It lives with the chat that asked, so another chat never confirms it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum BotAlert {
    #[default]
    None,
    /// A typed `@bot query` asked: confirming re-syncs the field.
    Typed,
    /// A `SwitchInline` press asked: the query is inserted on Confirm.
    Switch(String),
}

impl BotAlert {
    pub(super) fn is_pending(&self) -> bool {
        *self != Self::None
    }
}

/// What the results panel shows for the current `@bot query` trigger.
#[derive(Clone)]
pub(super) enum InlineView {
    /// Resolving, loading, failed or empty: one line of text.
    Status(String),
    /// Loaded results in arrival order, with the bot's button.
    Results {
        results: Vec<InlineQueryResultSummary>,
        button: Option<InlineQueryResultsButton>,
    },
}

impl InlineView {
    /// Result indices in the order the grid shows them, which is the order
    /// Up/Down walk.
    pub(super) fn display_order(&self) -> Vec<usize> {
        match self {
            Self::Status(_) => Vec::new(),
            Self::Results { results, .. } => layout_results(results).order(),
        }
    }
}

impl QuillApp {
    /// What is known of the bot `@username`. The session keeps one entry
    /// per username, so each window reads its own trigger's bot and no
    /// window's lookup replaces another's.
    pub(super) fn inline_bot_for(&self, username: &str) -> Option<&InlineBotResolve> {
        self.session()
            .and_then(|session| session.bots.inline_bot(username))
    }

    /// The bot of the `@bot query` trigger in the field, if any.
    pub(super) fn inline_bot_of_trigger(
        &self,
        cx: &gpui_kit::gpui::App,
    ) -> Option<&InlineBotResolve> {
        let text = self.composer.read(cx).value();
        let (username, _) = inline_query_trigger(&text)?;
        self.inline_bot_for(username)
    }
}

/// The panel's content for the current trigger. `None` when there is no
/// `@bot` trigger (the dropdown stays closed).
pub(super) fn inline_view(app: &QuillApp, cx: &Context<QuillApp>) -> Option<InlineView> {
    let text = app.composer.read(cx).value().to_string();
    let (username, query) = inline_query_trigger(&text)?;
    let session = app.session()?;
    let view = match app.inline_bot_for(username) {
        // Until the name turns out to be an inline bot there is no panel
        // (tdesktop `updateInlineBotQuery`): a message may simply start
        // with someone's name.
        None
        | Some(InlineBotResolve::Resolving { .. })
        | Some(InlineBotResolve::Failed { .. })
        | Some(InlineBotResolve::Resolved {
            is_inline: Some(false),
            ..
        }) => return None,
        // `is_inline` is `Some(true)` (cache-verified) or `None`
        // (`searchPublicChat` answer without a user object — the query
        // attempt itself is the capability check).
        Some(InlineBotResolve::Resolved { user_id, .. }) => {
            let chat_id = app.open_chat_id()?;
            let slot = session.bots.inline_query.as_ref().filter(|slot| {
                slot.chat_id == chat_id && slot.bot_user_id == *user_id && slot.query == query
            });
            match slot.map(|slot| &slot.fetch) {
                None | Some(InlineQueryFetch::Loading { .. }) => {
                    InlineView::Status(tr(keys::Q_MEDIA_LOADING_RESULTS).to_string())
                }
                Some(InlineQueryFetch::Failed(reason)) => InlineView::Status(reason.clone()),
                Some(InlineQueryFetch::Loaded {
                    results, button, ..
                }) => {
                    // tdesktop keeps the panel for a button alone.
                    let button = button
                        .clone()
                        .filter(|button| quill::inline_grid::button_action(button).is_some());
                    if results.is_empty() && button.is_none() {
                        InlineView::Status(tr(keys::Q_MEDIA_NO_RESULTS).to_string())
                    } else {
                        InlineView::Results {
                            results: results.clone(),
                            button,
                        }
                    }
                }
            }
        }
    };
    Some(view)
}

impl QuillApp {
    /// Bots slice: keep the inline-results dropdown in sync with the
    /// composer text. Called on every composer change (next to
    /// `sync_command_menu`).
    pub(super) fn sync_inline_mode(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value();
        // tdesktop `parseInlineBotQuery` is empty while a message is edited.
        let trigger = (!self.chat_ui.is_editing())
            .then(|| inline_query_trigger(&text))
            .flatten();
        let Some((username, query)) = trigger else {
            // Trigger gone: close, and clear a typed-mode alert marker
            // (an empty stash is ours; a non-empty one belongs to a
            // `SwitchInline` button press).
            if self.chat_ui.bot_alert == BotAlert::Typed {
                self.chat_ui.bot_alert = BotAlert::None;
            }
            self.chat_ui.inline.close();
            return;
        };
        // TGX: the first inline use in a secret chat shows the privacy
        // alert before any query is sent. The banner renders while the
        // stash is set; confirming re-syncs (the text is already there).
        if self.open_chat_is_secret() && !self.screen.inline_bot.is_confirmed() {
            if !self.chat_ui.bot_alert.is_pending() {
                self.chat_ui.bot_alert = BotAlert::Typed;
            }
            self.chat_ui.inline.close();
            cx.notify();
            return;
        }
        // A failed lookup is not an answer to keep: the next composer event
        // asks again (a lookup that failed offline works once back online).
        let unknown = matches!(
            self.inline_bot_for(username),
            None | Some(InlineBotResolve::Failed { .. })
        );
        if unknown {
            self.resolve_inline_bot(username);
            // The query goes out once the bot is known (`progress_inline_mode`).
            self.chat_ui.inline.open_waiting();
            cx.notify();
            return;
        }
        // Same username: only bots with inline mode (or unknown
        // capability) get a debounced query.
        let proceed = matches!(
            self.inline_bot_for(username),
            Some(InlineBotResolve::Resolved {
                is_inline: Some(true) | None,
                ..
            })
        );
        self.chat_ui.inline.open();
        if !proceed {
            cx.notify();
            return;
        }
        self.maybe_dispatch_inline_query(username, query, cx);
        cx.notify();
    }

    /// Bots slice: event-driven progress for the inline flow. Called from
    /// `poll_live` after session updates land, for every window's composer
    /// (each with its state in place). Covers the two cases no composer
    /// keystroke can reach: (1) the bot was resolved while the user sat on
    /// the trigger text, so the debounced `getInlineQueryResults` was never
    /// armed; (2) an older in-flight query's response landed and the
    /// newest query still needs sending. Only a window that waits for one
    /// of these (`InlineMode`'s session wait) sends: two windows with
    /// different queries share the session's one results slot, and would
    /// otherwise replace each other's query at every answer.
    pub(super) fn progress_inline_mode(&mut self, cx: &mut Context<Self>) {
        if self.live.is_none() {
            return;
        }
        self.in_every_window(cx, |this, cx| this.progress_inline_mode_here(cx));
    }

    /// [`Self::progress_inline_mode`] for the window whose state is in
    /// place.
    fn progress_inline_mode_here(&mut self, cx: &mut Context<Self>) {
        // A page that landed may still not fill the panel.
        self.load_more_inline_results_if_needed(cx);
        if !self.chat_ui.inline.take_session_wait() {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        let Some((username, query)) = inline_query_trigger(&text) else {
            return;
        };
        let resolved_same = matches!(
            self.inline_bot_for(username),
            Some(InlineBotResolve::Resolved {
                is_inline: Some(true) | None,
                ..
            })
        );
        if !resolved_same {
            // Waiting on this bot's resolution (its entry answers by its
            // request). An entry that is gone is asked again.
            let waits = match self.inline_bot_for(username) {
                Some(InlineBotResolve::Resolving { .. }) => true,
                Some(_) => false,
                None => {
                    self.ask_inline_bot(username);
                    true
                }
            };
            if waits {
                self.chat_ui.inline.wait_for_session();
            }
            return;
        }
        self.maybe_dispatch_inline_query(username, query, cx);
    }

    /// Resolve `@username`: local user-cache hit short-circuits (no
    /// request); otherwise `searchPublicChat` via the driver.
    fn resolve_inline_bot(&mut self, username: &str) {
        self.ask_inline_bot(username);
    }

    fn ask_inline_bot(&mut self, username: &str) {
        let hit = self.session().and_then(|session| {
            session
                .users
                .values()
                .find(|user| {
                    user.username.eq_ignore_ascii_case(username)
                        || user
                            .active_usernames
                            .iter()
                            .any(|active| active.eq_ignore_ascii_case(username))
                })
                .map(|user| (user.id, user.is_bot, user.is_inline))
        });
        let Some(live) = self.live.as_mut() else {
            return;
        };
        match hit {
            Some((_, false, _)) => {
                live.driver
                    .session
                    .bots
                    .set_inline_bot(InlineBotResolve::Failed {
                        username: username.to_string(),
                        reason: format!("@{username} is not a bot"),
                    });
            }
            Some((user_id, true, is_inline)) => {
                live.driver
                    .session
                    .bots
                    .set_inline_bot(InlineBotResolve::Resolved {
                        username: username.to_string(),
                        user_id,
                        is_inline: Some(is_inline),
                    });
            }
            None => {
                if live.driver.resolve_inline_bot(username).is_err() {
                    live.driver
                        .session
                        .bots
                        .set_inline_bot(InlineBotResolve::Failed {
                            username: username.to_string(),
                            reason: tr(keys::Q_MEDIA_COULD_NOT_LOOK_UP_THE).to_string(),
                        });
                }
            }
        }
    }

    /// Debounced `getInlineQueryResults` (100ms quiet window, TGX). The
    /// token pattern mirrors the link-preview prefetch: only the latest
    /// quiet window fires, and it re-checks the trigger survived.
    fn maybe_dispatch_inline_query(&mut self, username: &str, query: &str, cx: &mut Context<Self>) {
        let (user_id, chat_id) = match (
            self.inline_bot_for(username).and_then(|r| match r {
                InlineBotResolve::Resolved { user_id, .. } => Some(*user_id),
                _ => None,
            }),
            self.open_chat_id(),
        ) {
            (Some(user_id), Some(chat_id)) => (user_id, chat_id),
            _ => return,
        };
        let fresh = self
            .session()
            .and_then(|s| s.bots.inline_query.as_ref())
            .is_some_and(|slot| {
                // A failed first page is asked again by the next composer
                // event (the user retyping the query); only the events of
                // the composer ask, never a frame or a poll.
                slot.chat_id == chat_id
                    && slot.bot_user_id == user_id
                    && slot.query == query
                    && !matches!(slot.fetch, quill::state::InlineQueryFetch::Failed(_))
            });
        if fresh {
            return;
        }
        // Idempotency: `poll_live` re-runs the progress check after every
        // batch of session updates — never arm two timers for the same
        // trigger. A newer keystroke bumps the token and re-arms for its
        // own (username, query).
        if self.chat_ui.inline.is_armed_for(username, query) {
            return;
        }
        let armed_username = username;
        let armed_query = query;
        let username = username.to_string();
        let query = query.to_string();
        let timer = self.spawn_scoped(cx, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            this.update(cx, |this, cx| {
                this.chat_ui.inline.timer_fired();
                // The trigger must have survived the quiet window; a
                // newer keystroke scheduled its own timer.
                let text = this.composer.read(cx).value().to_string();
                if inline_query_trigger(&text) != Some((username.as_str(), query.as_str())) {
                    return;
                }
                let Some(chat_id) = this.open_chat_id() else {
                    return;
                };
                // A new query starts at the top of its results.
                this.chat_ui.inline.select(0);
                this.composer_ui
                    .inline_scroll
                    .set_offset(gpui_kit::gpui::point(
                        gpui_kit::gpui::px(0.),
                        gpui_kit::gpui::px(0.),
                    ));
                let Some(live) = this.live.as_mut() else {
                    return;
                };
                match live.driver.inline_query(user_id, chat_id, &query, "") {
                    Ok(Some(_)) => {}
                    // An older query of this chat and bot is in flight:
                    // this one goes out when it answers.
                    Ok(None) => this.chat_ui.inline.wait_for_session(),
                    // Nothing was sent: the panel says so, and the next
                    // composer event asks again.
                    Err(_) => {
                        live.driver.session.bots.inline_query = Some(InlineQuerySlot {
                            chat_id,
                            bot_user_id: user_id,
                            query: query.clone(),
                            fetch: InlineQueryFetch::Failed(
                                tr(keys::Q_MEDIA_COULD_NOT_LOAD_INLINE_RESULTS).to_string(),
                            ),
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        });
        self.chat_ui.inline.arm(armed_username, armed_query, timer);
    }

    /// Bots slice: close the inline-results dropdown. Returns true when it
    /// consumed the key (open); mirrors `close_command_menu`.
    pub(super) fn close_inline_results(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.chat_ui.inline.is_open() {
            return false;
        }
        // A query waiting out its pause is for a panel that is gone: closing
        // drops its timer.
        self.chat_ui.inline.close();
        cx.notify();
        true
    }

    /// Bots slice: Up/Down highlight across the shown results.
    /// Returns true when the dropdown consumed the key.
    pub(super) fn step_inline_results(&mut self, delta: i32, cx: &mut Context<Self>) -> bool {
        let count = inline_view(self, cx)
            .map(|view| view.display_order().len())
            .unwrap_or(0);
        if !self.chat_ui.inline.is_open() || count == 0 {
            return false;
        }
        let stepped =
            quill::inline_grid::step_selection(self.chat_ui.inline.selected(), delta, count);
        self.chat_ui.inline.select(stepped);
        self.scroll_inline_selection_into_view(cx);
        cx.notify();
        true
    }

    /// Bots slice: Enter with the dropdown open picks the highlighted
    /// result. Returns true when Enter was consumed.
    pub(super) fn pick_inline_result_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(InlineView::Results { results, .. }) = inline_view(self, cx) else {
            return false;
        };
        let order = layout_results(&results).order();
        if !self.chat_ui.inline.is_open() || order.is_empty() {
            return false;
        }
        let index = self.chat_ui.inline.selected().min(order.len() - 1);
        let Some(result) = order.get(index).and_then(|&at| results.get(at)) else {
            return false;
        };
        self.send_inline_pick(result.query_id, result.id.clone(), window, cx);
        true
    }

    /// Bots slice: tap / Enter pick. Sends via
    /// `sendInlineQueryResultMessage` and clears the composer (the schema
    /// always clears the chat draft on that call).
    pub(super) fn send_inline_pick(
        &mut self,
        query_id: i64,
        result_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_id) = self.open_chat_id() else {
            return;
        };
        // No connection: nothing is cleared, the typed query stays.
        if self.live.is_none() {
            self.set_note(StatusNote::error(tr(
                keys::Q_MEDIA_COULD_NOT_SEND_THE_INLINE,
            )));
            cx.notify();
            return;
        }
        // Clear first: the schema clears the chat draft on send, so the
        // composer must never show a stale `@bot query` after the round
        // trip.
        let typed = self.composer_markup(cx);
        self.composer.update(cx, |input, cx| {
            input.set_value(String::new(), window, cx);
        });
        self.chat_ui.inline.close();
        let reply = self.send_reply_for(chat_id, cx);
        let sent = self.live.as_mut().map(|live| {
            live.driver
                .send_inline_query_result(chat_id, query_id, &result_id, reply)
        });
        if matches!(sent, Some(Ok(_))) {
            self.consume_sent_reply(chat_id, cx);
        }
        match sent {
            // TDLib's answer gives the text back if it refuses the pick
            // (`settle_sent_text`).
            Some(Ok(Some(request))) => self.remember_inline_pick(request, typed),
            Some(Ok(None)) | None => {}
            Some(Err(_)) => {
                // Nothing went out: the `@bot query` the user typed comes back.
                self.set_composer_markup(&typed, window, cx);
                self.set_note(StatusNote::error(tr(
                    keys::Q_MEDIA_COULD_NOT_SEND_THE_INLINE,
                )));
            }
        }
        cx.notify();
    }

    /// Bots slice: the inline-results panel above the composer (see
    /// `inline_grid.rs` for the grid and list rows).
    pub(super) fn inline_results_dropdown(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.chat_ui.inline.is_open() {
            return None;
        }
        let view = inline_view(self, cx)?;
        self.inline_results_panel(&view, cx)
    }
}
