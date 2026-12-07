//! Notification activations that need no window: an inline reply typed into
//! the OS notification and "Mark as read" run from the platform's response
//! callback (macOS, Windows) or the poll loop (Linux), so a hidden or
//! minimized window never has to come forward for them. Opening the chat
//! still goes through `flush_notifications` on the next render.

use super::*;
use crate::ui::status_note::StatusNote;
use quill::composer::{ComposerReplyTo, ComposerSnapshot};
use quill::ids::AccountKey;
use quill::lang::{keys, tr};
use quill::locks::LockExt;
use quill::notify_accounts::ChatClick;
use quill::notify_call::CallPick;
use quill::telegram::envelope::ChatKind;

impl QuillApp {
    /// Register the GPUI callback for OS notification activations: calls
    /// and chats are told apart by their tags, and every pick keeps the
    /// account its tag names.
    pub(in crate::ui) fn register_notification_responses(cx: &mut Context<Self>) {
        let notification_app = cx.weak_entity();
        cx.on_system_notification_response(move |response, cx| {
            let action_id = response.action_id.as_ref().map(|id| id.as_ref());
            if let Some((tag_account, call_id)) =
                quill::notify_call::parse_call_notification_tag(&response.tag)
            {
                let Some(account) = quill::notify_accounts::account_from_tag(tag_account) else {
                    return;
                };
                let action = quill::notify_call::CallNotificationAction::from_id(action_id);
                let _ = notification_app.update(cx, |this, cx| {
                    // The account on screen, or a background account whose
                    // call rings (`background_accounts::calls`); the pick
                    // only answers that account's call.
                    let ringing_here = this.background_ring_account() == Some(&account);
                    let on_screen = this.session().is_some_and(|s| s.account == account);
                    if !ringing_here && !on_screen {
                        return;
                    }
                    if let Ok(mut clicks) = this.calls.notify_clicks.lock() {
                        clicks.push(CallPick {
                            account,
                            call_id,
                            action,
                        });
                    }
                    cx.notify();
                });
                // Same as a chat click: a hidden window may never render on
                // its own, and the pick runs from `flush_notifications`.
                let skip = notification_app
                    .read_with(cx, |this, _| this.delivery.windows.window_ids())
                    .unwrap_or_default();
                activate_everything(&skip, cx);
                return;
            }
            let Some((tag_account, chat_id)) = quill::notify::parse_notification_tag(&response.tag)
            else {
                return;
            };
            let Some(account) = quill::notify_accounts::account_from_tag(tag_account) else {
                return;
            };
            let action = NotificationAction::from_id(action_id);
            let _ = notification_app.update(cx, |this, cx| {
                // Run on the account on screen; another account's
                // notification (`parity:notify-all-accounts`) reads there,
                // or switches to it and opens the chat.
                this.queue_account_click(ChatClick::new(account, chat_id, action), cx);
            });
        });
    }

    /// Take the queued incoming clicks of the account on screen. One shown for
    /// another account (switched away since) goes back to
    /// `background.clicks`, which runs it on its own account.
    pub(in crate::ui) fn take_on_screen_clicks(&mut self) -> Vec<ChatClick> {
        let queued: Vec<ChatClick> = self
            .delivery
            .notify_clicks
            .lock_or_recover()
            .drain(..)
            .collect();
        self.split_on_screen_clicks(queued)
    }

    /// Take the already-activated clicks waiting for the main window's render
    /// (`flush_notifications`), returning any whose account switched away to
    /// `background.clicks`.
    pub(in crate::ui) fn take_on_screen_open_clicks(&mut self) -> Vec<ChatClick> {
        let queued = std::mem::take(&mut self.delivery.pending_open_clicks);
        self.split_on_screen_clicks(queued)
    }

    fn split_on_screen_clicks(&mut self, queued: Vec<ChatClick>) -> Vec<ChatClick> {
        if queued.is_empty() {
            return queued;
        }
        let active = self.current_account();
        let (here, elsewhere) = quill::notify_accounts::split_by_account(queued, active.as_ref());
        if !elsewhere.is_empty() {
            self.background.clicks.lock_or_recover().extend(elsewhere);
            // The poll routes them (`drain_account_clicks`).
            quill::wake::UPDATES.poke();
        }
        here
    }

    /// Run the notification clicks that need no window (inline replies,
    /// "Mark as read") and bring the app forward for the ones that open a
    /// chat, which `flush_notifications` runs on the render that follows.
    /// Called from the response callback and from every poll (Linux clicks
    /// arrive on the listener thread).
    pub(in crate::ui) fn drain_background_clicks(&mut self, cx: &mut Context<Self>) {
        self.drain_background_clicks_with(true, cx);
    }

    /// Render-time half (`flush_notifications`): handle any incoming clicks
    /// that arrived between the last poll and this frame without re-triggering
    /// window activation or another redraw.
    pub(in crate::ui) fn drain_background_clicks_for_render(&mut self, cx: &mut Context<Self>) {
        self.drain_background_clicks_with(false, cx);
    }

    fn drain_background_clicks_with(&mut self, activate: bool, cx: &mut Context<Self>) {
        let clicks = self.take_on_screen_clicks();
        if clicks.is_empty() {
            return;
        }
        let mut open = Vec::new();
        // "Mark as read" sends read receipts: under the lock it waits,
        // queued, for the unlock (the next poll runs it).
        let mut held = Vec::new();
        for click in clicks {
            let chat_id = click.chat_id;
            match click.action {
                NotificationAction::MarkRead if self.refused_while_locked() => held.push(click),
                NotificationAction::MarkRead => self.mark_read_from_notification(chat_id, cx),
                NotificationAction::Reply => {
                    if !self.send_typed_notification_reply(&click.account, chat_id, cx) {
                        open.push(click);
                    }
                }
                NotificationAction::Open => open.push(click),
            }
        }
        if !held.is_empty() {
            self.delivery.notify_clicks.lock_or_recover().extend(held);
        }
        if open.is_empty() {
            return;
        }
        let activation_token = open
            .iter_mut()
            .rev()
            .find_map(|click| click.activation_token.take());
        self.delivery.pending_open_clicks.extend(open);
        if !activate {
            return;
        }
        // A hidden (close-to-tray), occluded or minimized window may never
        // render again on its own: bring the app forward and mark dirty so
        // `flush_notifications` runs and opens the chat.
        activate_everything_with_token(
            &self.delivery.windows.window_ids(),
            activation_token.as_deref(),
            cx,
        );
        cx.notify();
    }

    /// Send what was typed into `account`'s notification for the chat, if
    /// anything was: the one place the typed text is taken, so it is sent
    /// by whichever path runs the Reply click (on screen, or after the
    /// account switch a click on another account's toast asks for) and
    /// never waits to be sent by a later click. Returns whether a message
    /// went out; the caller opens the chat otherwise.
    pub(in crate::ui) fn send_typed_notification_reply(
        &mut self,
        account: &AccountKey,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) -> bool {
        let tag = quill::notify::notification_tag(&account.0, chat_id);
        let Some(text) = super::native_extras::take_reply_text(&tag, account, chat_id) else {
            return false;
        };
        // Length only: message text never goes to the log.
        eprintln!(
            "inline reply typed into a notification: {} chars",
            text.chars().count()
        );
        let outcome = self.send_inline_reply(account, chat_id, &text, cx);
        self.keep_unsent_reply(account, chat_id, text, outcome);
        outcome == InlineReplyOutcome::Sent
    }

    /// Typed text that did not go out (`outcome` is not `Sent`) must not be
    /// lost with the send, whichever path took it (the platform's reply
    /// field or Quill's own toast): the chat that opens instead gets it in
    /// its composer.
    pub(in crate::ui) fn keep_unsent_reply(
        &mut self,
        account: &AccountKey,
        chat_id: ChatId,
        text: String,
        outcome: InlineReplyOutcome,
    ) {
        if outcome != InlineReplyOutcome::Sent && !text.trim().is_empty() {
            self.delivery
                .unsent_replies
                .insert((account.clone(), chat_id), text);
        }
    }

    /// The reply typed into `account`'s notification for the chat that
    /// could not be sent goes into the composer of the chat the click
    /// opened, once that chat shows in the window in place. Without a
    /// `window` (the chat's own window, whose frame is not at hand) the
    /// text waits in that window's state for its next frame.
    pub(in crate::ui) fn compose_unsent_reply(
        &mut self,
        account: &AccountKey,
        chat_id: ChatId,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.open_chat_id() != Some(chat_id) {
            return;
        }
        let Some(text) = self
            .delivery
            .unsent_replies
            .remove(&(account.clone(), chat_id))
        else {
            return;
        };
        self.apply_open_carry(
            chat_id,
            crate::ui::chat_window::ChatOpenCarry {
                compose: Some(text),
                ..Default::default()
            },
            window,
            cx,
        );
    }

    /// "Mark as read" from the notification: `viewMessages` through the
    /// chat's last message, as Telegram Desktop does, without moving the
    /// window; the toast goes away.
    pub(in crate::ui) fn mark_read_from_notification(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.mark_chat_as_read(chat_id);
        }
        self.dismiss_os_notification(chat_id, cx);
    }

    /// Send the text typed into the chat's notification
    /// (`quill::notify::plan_inline_reply`): a reply to the notified message
    /// in groups, a plain message in private chats, nothing while the app is
    /// locked or the text is blank. Sending reads the chat, as Telegram
    /// Desktop's `ApiWrap::sendAction` does, and withdraws the toast. Returns
    /// whether a message went out. `account` is the one the notification
    /// was shown for: nothing is sent while another account is on screen.
    pub(in crate::ui) fn send_inline_reply(
        &mut self,
        account: &AccountKey,
        chat_id: ChatId,
        text: &str,
        cx: &mut Context<Self>,
    ) -> InlineReplyOutcome {
        let locked = self.account.passcode.is_locked();
        let Some(session) = self.session().filter(|s| &s.account == account) else {
            return InlineReplyOutcome::NotHere;
        };
        let private_chat = session.chats.get(&chat_id.0).is_none_or(|chat| {
            matches!(
                chat.kind,
                ChatKind::Private { .. } | ChatKind::Secret { .. }
            )
        });
        let message_id = self
            .delivery
            .reply_targets
            .get(&(account.clone(), chat_id))
            .copied();
        let Some(plan) = quill::notify::plan_inline_reply(text, locked, private_chat, message_id)
        else {
            return InlineReplyOutcome::NotHere;
        };
        let snapshot = ComposerSnapshot::capture(chat_id, session.view_generation, plan.text)
            .with_reply(
                plan.reply_to
                    .map(|message_id| ComposerReplyTo::new(chat_id, message_id)),
            );
        let Some(live) = self.live.as_mut() else {
            return InlineReplyOutcome::NotHere;
        };
        match live.driver.send_text_snapshot(&snapshot) {
            Ok(_) => {
                let _ = live.driver.mark_chat_as_read(chat_id);
                self.dismiss_os_notification(chat_id, cx);
                InlineReplyOutcome::Sent
            }
            Err(_) => {
                // Not sendable here (no rights, a closed topic, a channel):
                // open the chat instead so the user sees why.
                self.set_note(StatusNote::silent(tr(
                    keys::Q_PREFS_REPLY_FROM_THE_NOTIFICATION_WAS,
                )));
                InlineReplyOutcome::Refused
            }
        }
    }
}

/// How sending the text typed into a notification ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum InlineReplyOutcome {
    /// A message went out.
    Sent,
    /// Nothing to send here: another account is on screen, the app is
    /// locked, the text is blank or there is no client.
    NotHere,
    /// The chat refused it (no rights, a closed topic, a channel): the typed
    /// text must not vanish, so the caller opens the chat to show why.
    Refused,
}

impl InlineReplyOutcome {
    /// Whether the notification's Reply click should open the chat: another
    /// account's toast switches to it, and a refused reply shows why in the
    /// chat instead of vanishing with its text.
    pub(in crate::ui) fn opens_chat(self, account_on_screen: bool) -> bool {
        match self {
            Self::Sent => false,
            Self::Refused => true,
            Self::NotHere => !account_on_screen,
        }
    }
}

/// Bring the app and every window forward except Quill's notification
/// windows (`skip`): activating one would take the focus off the main
/// window, and on Windows GPUI's activation sends a synthetic Alt press
/// into it.
pub(in crate::ui) fn activate_everything(skip: &[WindowId], cx: &mut App) {
    activate_everything_with_token(skip, None, cx);
}

/// Like [`activate_everything`], passing a single-use Wayland
/// `xdg_activation_v1` token (from D-Bus `ActivationToken`) to the main
/// window first and restoring hidden windows (tray / minimized) so they
/// render.
pub(in crate::ui) fn activate_everything_with_token(
    skip: &[WindowId],
    activation_token: Option<&str>,
    cx: &mut App,
) {
    let main_id = crate::ui::link_inbox::main_window_id(cx);
    let mut windows: Vec<AnyWindowHandle> = cx
        .windows()
        .into_iter()
        .filter(|window| !skip.contains(&window.window_id()))
        .collect();
    if let Some(main_id) = main_id
        && let Some(pos) = windows
            .iter()
            .position(|window| window.window_id() == main_id)
    {
        windows.swap(0, pos);
    }
    cx.activate(true);
    let mut token = activation_token;
    for window in windows {
        let is_main = main_id == Some(window.window_id());
        let window_token = token.take();
        let _ = window.update(cx, |_, window, cx| {
            if is_main {
                crate::ui::link_inbox::raise_main_window_with_token(window, window_token, cx);
            } else {
                crate::ui::window_control::set_visible(window, true);
                crate::ui::window_control::activate_window_with_token(window, window_token);
                window.refresh();
            }
        });
    }
}
