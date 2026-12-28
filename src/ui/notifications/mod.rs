//! Poll loop and OS notification threads.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::audio::{NotificationSound, notification_sound};
use super::connect_ui::live_status_for;
use super::notification_settings::MAX_OS_NOTIFICATION_THREADS;
use super::wake_wait::{PassEnd, PollPace, backlog_hold, run_poll_loop};
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::notify::{NotificationAction, NotificationSoundKind, QueuedNotification};
use quill::state::RedrawNeed;
use quill::telegram::envelope::{AuthorizationState, ChatNotificationSettings};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;
pub(super) fn notification_settings_json(settings: &ChatNotificationSettings) -> String {
    format!(
        r#"{{"@type":"chatNotificationSettings","use_default_mute_for":{},"mute_for":{},"use_default_sound":{},"sound_id":"{}","use_default_show_preview":{},"show_preview":{},"use_default_mute_stories":{},"mute_stories":{},"use_default_story_sound":{},"story_sound_id":"{}","use_default_show_story_poster":{},"show_story_poster":{},"use_default_disable_pinned_message_notifications":{},"disable_pinned_message_notifications":{},"use_default_disable_mention_notifications":{},"disable_mention_notifications":{}}}"#,
        settings.use_default_mute_for,
        settings.mute_for,
        settings.use_default_sound,
        settings.sound_id,
        settings.use_default_show_preview,
        settings.show_preview,
        settings.use_default_mute_stories,
        settings.mute_stories,
        settings.use_default_story_sound,
        settings.story_sound_id,
        settings.use_default_show_story_poster,
        settings.show_story_poster,
        settings.use_default_disable_pinned_message_notifications,
        settings.disable_pinned_message_notifications,
        settings.use_default_disable_mention_notifications,
        settings.disable_mention_notifications
    )
}

/// Main-thread time one poll tick may spend applying TDLib updates (half a
/// 60 Hz frame).
const INGEST_BUDGET: Duration = Duration::from_millis(8);

/// How often urgent TDLib updates may redraw the window while it is
/// inactive.
const INACTIVE_REDRAW: Duration = Duration::from_millis(500);

/// Batched redraws for updates that only touch the chat list
/// ([`RedrawNeed::ChatList`]), window active / inactive: a typing line or
/// an online dot in another chat may show this late.
const CHAT_LIST_REDRAW: (Duration, Duration) =
    (Duration::from_millis(400), Duration::from_millis(2000));

/// Batched full redraws for updates nobody waits on
/// ([`RedrawNeed::Later`]: automatic downloads, user records).
const LATER_REDRAW: (Duration, Duration) =
    (Duration::from_millis(1000), Duration::from_millis(4000));

/// The poll loop's pace. TDLib updates do not wait for the ceiling (the
/// receive thread pokes [`quill::wake::UPDATES`]); it only bounds the
/// time-driven checks in `poll_live` (request sweeps, presence, proxy).
const POLL_PACE: PollPace = PollPace {
    gap: Duration::from_millis(10),
    ceiling: Duration::from_secs(2),
};

/// What the TDLib poll has asked to redraw and not drawn yet.
///
/// Urgent updates ([`RedrawNeed::Now`]) redraw the whole window at once
/// (at most every `INACTIVE_REDRAW` behind another app). The rest are
/// batched: chat-list-only changes redraw just the chat list
/// (`notify_chat_list`) at most once per `CHAT_LIST_REDRAW`, others a full
/// redraw at most once per `LATER_REDRAW`. The two batches are tracked
/// apart, so a pending full redraw never holds a chat-list change back
/// past its own interval. A held-back redraw is never dropped: the poll
/// loop calls back when [`Self::next_due`] says, with
/// [`RedrawNeed::Nothing`] when nothing arrived.
#[derive(Debug)]
pub(super) struct PolledRedraw {
    /// The last full redraw the poll asked for.
    last_full: quill::clock::Instant,
    /// The last chat-list redraw (or full redraw, which includes it).
    last_list: quill::clock::Instant,
    /// What is owed and not drawn yet.
    owed: Owed,
}

/// The redraws owed, three slots: `record` adds to them by what was
/// ingested, a full redraw subsumes the other two (`clear`), and a
/// chat-list or conversation one is settled alone (`take_list`,
/// `take_conversation`).
#[derive(Debug)]
struct Owed {
    /// The most urgent full redraw not drawn yet (`Nothing`, `Later` or
    /// `Now`).
    full: RedrawNeed,
    /// A chat-list redraw is owed.
    list: bool,
    /// A conversation redraw is owed (only in front: behind another app
    /// it waits as an urgent full redraw does, folded into `full`).
    conversation: bool,
}

impl Owed {
    const NONE: Self = Self {
        full: RedrawNeed::Nothing,
        list: false,
        conversation: false,
    };

    /// A full redraw was drawn: it covers everything owed.
    fn clear(&mut self) {
        *self = Self::NONE;
    }

    fn take_list(&mut self) {
        self.list = false;
    }

    fn take_conversation(&mut self) -> bool {
        std::mem::take(&mut self.conversation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PolledAction {
    Wait,
    ChatList,
    Conversation,
    Full,
}

fn gap_for((active_gap, inactive_gap): (Duration, Duration), active: bool) -> Duration {
    if active { active_gap } else { inactive_gap }
}

impl PolledRedraw {
    pub(super) fn new(now: quill::clock::Instant) -> Self {
        Self {
            last_full: now,
            last_list: now,
            owed: Owed::NONE,
        }
    }

    /// How long the owed full redraw may wait after the last one.
    fn full_gap(&self, active: bool) -> Option<Duration> {
        match self.owed.full {
            RedrawNeed::Now if active => Some(Duration::ZERO),
            RedrawNeed::Now => Some(INACTIVE_REDRAW),
            RedrawNeed::Later => Some(gap_for(LATER_REDRAW, active)),
            RedrawNeed::Nothing | RedrawNeed::ChatList | RedrawNeed::Conversation => None,
        }
    }

    /// How long the owed chat-list redraw may wait after the last one.
    fn list_gap(&self, active: bool) -> Option<Duration> {
        self.owed.list.then(|| gap_for(CHAT_LIST_REDRAW, active))
    }

    /// When the soonest owed redraw comes due, from `now`.
    pub(super) fn next_due(&self, active: bool, now: quill::clock::Instant) -> Option<Duration> {
        let left = |gap: Duration, last: quill::clock::Instant| {
            gap.saturating_sub(now.duration_since(last))
        };
        let full = self.full_gap(active).map(|gap| left(gap, self.last_full));
        let list = self.list_gap(active).map(|gap| left(gap, self.last_list));
        let conversation = self.owed.conversation.then_some(Duration::ZERO);
        full.into_iter().chain(list).chain(conversation).min()
    }

    /// One poll's updates each record their own need, so conversation
    /// progress never turns another update's batched redraw into an urgent
    /// one.
    pub(super) fn record(&mut self, need: RedrawNeed, active: bool) {
        match need {
            RedrawNeed::Nothing => {}
            RedrawNeed::ChatList => self.owed.list = true,
            RedrawNeed::Conversation if active => self.owed.conversation = true,
            RedrawNeed::Conversation => self.owed.full = self.owed.full.max(RedrawNeed::Now),
            RedrawNeed::Later | RedrawNeed::Now => self.owed.full = self.owed.full.max(need),
        }
    }

    /// Record `need` and say what to redraw now.
    pub(super) fn decide(
        &mut self,
        need: RedrawNeed,
        active: bool,
        now: quill::clock::Instant,
    ) -> PolledAction {
        self.record(need, active);
        let since = |last: quill::clock::Instant| now.duration_since(last);
        if self
            .full_gap(active)
            .is_some_and(|gap| since(self.last_full) >= gap)
        {
            return self.drawn(now);
        }
        if self
            .list_gap(active)
            .is_some_and(|gap| since(self.last_list) >= gap)
        {
            self.owed.take_list();
            self.last_list = now;
            return PolledAction::ChatList;
        }
        if self.owed.take_conversation() {
            return PolledAction::Conversation;
        }
        PolledAction::Wait
    }

    /// A full redraw now, whatever is pending and however recently the
    /// window drew: for what only a render hands out (a forced reply),
    /// which must not wait for the inactive window's interval.
    pub(super) fn drawn(&mut self, now: quill::clock::Instant) -> PolledAction {
        self.owed.clear();
        self.last_full = now;
        self.last_list = now;
        PolledAction::Full
    }
}

impl QuillApp {
    pub(super) fn spawn_poll_loop(&mut self, cx: &mut Context<Self>) {
        // screen-scope: the poll loop drains whichever client is on screen; the
        // `connect` field owns it, so replacing the client ends it.
        // window-scope: `poll_live` puts the main window's state in place itself.
        let task = cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let hold = backlog_hold(&executor);
            run_poll_loop(executor, &quill::wake::UPDATES, POLL_PACE, hold, || {
                this.update(cx, |this, cx| {
                    let work_left = this.poll_pass(cx);
                    let now = quill::clock::Instant::now();
                    let active = this.frame.window_active.get();
                    let redraw = this.delivery.polled_redraw.next_due(active, now);
                    this.live.as_ref().map(|live| {
                        let timed = live.driver.next_deadline(now, quill::state::unix_ms_now());
                        PassEnd {
                            work_left,
                            due: redraw.into_iter().chain(timed).min(),
                        }
                    })
                })
                .ok()
                .flatten()
            })
            .await;
        });
        self.connect.poll = super::connection_state::PollLoop::Running { _task: task };
    }

    pub(super) fn reload_account_keybindings(&mut self, cx: &mut Context<Self>) {
        self.preferences.keybinding.invalidate_account();
        self.apply_pending_keybindings(cx);
    }

    fn apply_pending_keybindings(&mut self, cx: &mut Context<Self>) {
        let Some(live) = self.live.as_ref() else {
            return;
        };
        let account = live.driver.session.account.clone();
        if self.preferences.keybinding.keymap.carries(&account) {
            return;
        }
        let customs = live.driver.load_custom_keybindings();
        // Empty prefs rebuild defaults too, replacing the previous account's chords.
        // A keymap borrowed elsewhere is left as it was: the keymap stays
        // `Stale` and the next call tries again.
        if super::keybindings::apply_custom_bindings(cx, &customs) {
            self.preferences.keybinding.keymap = super::keybindings::Keymap::Applied(account);
        }
    }

    /// Redraw for what the TDLib poll applied, as urgently as it needs
    /// (`quill::state::redraw_need`; batching rules on [`PolledRedraw`]).
    /// Called after every poll, with [`RedrawNeed::Nothing`] when nothing
    /// arrived, so held-back redraws still land.
    /// `deliver`: something only a render hands out is queued (see
    /// [`PolledRedraw::drawn`]); redraw at once even behind another app.
    pub(super) fn redraw_polled(
        &mut self,
        need: RedrawNeed,
        deliver: bool,
        cx: &mut Context<Self>,
    ) {
        let active = self.frame.window_active.get();
        let now = quill::clock::Instant::now();
        let action = if deliver {
            self.delivery.polled_redraw.drawn(now)
        } else {
            self.delivery.polled_redraw.decide(need, active, now)
        };
        match action {
            PolledAction::Wait => {}
            PolledAction::ChatList => self.notify_chat_list(cx),
            // The media viewer draws in the root render and shows the
            // progress of the download it waits for; the message menu draws
            // there too and shows the reply count.
            PolledAction::Conversation
                if self.viewer.state.is_open() || self.message_ui.menu.is_open() =>
            {
                cx.notify()
            }
            PolledAction::Conversation => self.notify_conversations(cx),
            PolledAction::Full => cx.notify(),
        }
    }

    /// The app state `poll_live` itself sets, outside the session, that
    /// the window draws (status line, login-review box, folder tab, lost
    /// connection): compared before and after a poll.
    fn polled_chrome(&self) -> (StatusNote, bool, Option<i32>, bool) {
        (
            self.connection.note().clone(),
            matches!(
                self.account_boxes.notice,
                super::account_state::OpenNotice::LoginPrevented(_)
            ),
            self.chat_list.view.folder(),
            self.connection_lost(),
        )
    }

    fn sync_rows_on_screen(&mut self) {
        let rows = self.screen.history.on_screen.try_borrow().ok();
        let rows = rows
            .as_ref()
            .filter(|_| !self.screen.viewer.state.is_open());
        if let Some(live) = self.live.as_mut() {
            live.driver
                .session
                .note_rows_on_screen(rows.map(|rows| rows.as_slice()));
        }
    }

    /// One pass of the poll loop ([`Self::poll_live`]). No window asked
    /// for what it opens, whichever window's input ran last: an answer
    /// that opens a box or a link names the window its request carried
    /// (`as_asked_by`), and one that carried none shows in the window of
    /// the last press (`chat_window::dialog_hosts`).
    pub(in crate::ui) fn poll_pass(&mut self, cx: &mut Context<Self>) -> bool {
        self.unasked(|this| this.poll_live(cx))
    }

    /// Drain and apply what TDLib has queued, within the budget. Returns
    /// whether work is known to be left, so the poll loop comes back after
    /// its gap instead of resting. Run through [`Self::poll_pass`].
    fn poll_live(&mut self, cx: &mut Context<Self>) -> bool {
        // Updates apply to the main window's view; a chat window's input
        // may have left its own state in place.
        self.set_window_scope(None);
        // What this poll may change outside the session (the status line,
        // the login-review box, the folder tab): any change redraws at once.
        let shown_before = self.polled_chrome();
        self.sync_presence();
        if let Some(err) = quill::settings::take_deferred_write_failure() {
            self.set_note(StatusNote::error(quill::lang::tr_with(
                keys::Q_PREFS_COULDNT_SAVE_SETTINGS,
                &[("err", &err.to_string())],
            )));
        }
        self.apply_pending_keybindings(cx);
        // Notification clicks from the Linux listener thread: replies and
        // read receipts run here, chat opens wake the window.
        self.drain_background_clicks(cx);
        self.drain_account_clicks(cx);
        let settings_open = self.settings.open();
        self.sync_rows_on_screen();
        // Asked of the platform: a hidden or minimized main window does not
        // draw, so its last render may predate its deactivation.
        // A locked Quill is not looked at, whichever window has the focus:
        // its open chat notifies and sounds as tdesktop's does under the
        // lock (`markingAsRead` needs the main widget shown).
        let main_active = self.looked_at(
            self.main_window
                .handle
                .is_some_and(|main| cx.active_window() == Some(main)),
        );
        // Before the drain: a scan it brings in is followed by the removal
        // in the same pass.
        let files_in_use = self
            .live
            .as_ref()
            .is_some_and(|live| live.driver.storage_cleanup_wants_files())
            .then(|| self.files_in_use());
        let Some(live) = self.live.as_mut() else {
            self.clear_device_qr();
            return false;
        };
        live.driver.session.app_active = main_active;
        let prev_auth = live.driver.session.auth.clone();
        let mut progressed = live
            .driver
            .session
            .expire_pending_bot_messages(quill::state::unix_ms_now());
        let mut send_failed = false;
        // What needs a redraw apart from the updates, which record their
        // own; a bot message that expired above shows in the open chat.
        let mut need = if progressed {
            RedrawNeed::Now
        } else {
            RedrawNeed::Nothing
        };
        // Slice auth-logout-warning D1 fix-up: latch `LoggingOut` inside
        // the drain loop. TDLib can queue both `LoggingOut` and `Closed`
        // before one poll runs; a `prev_auth`-only check then sees
        // Ready → Closed and misses the restart entirely.
        let mut saw_logging_out = matches!(prev_auth, AuthorizationState::LoggingOut);
        let budget_start = quill::clock::Instant::now();
        let mut budget_hit = false;
        live.driver.begin_batch();
        // Requests the agent UI driver refused are answered like TDLib's
        // errors, so what they set loading clears.
        if live.driver.ingest_refused_answers() {
            need = RedrawNeed::Now;
            progressed = true;
        }
        while let Some(owned) = live.bridge.next_timeout(Duration::from_millis(0)) {
            if super::frame_clock::trace_notify() {
                let payload = format!("{:?}", owned.envelope.payload);
                let name = payload
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or_default();
                super::frame_clock::trace_ingested(name);
            }
            self.delivery.polled_redraw.record(
                quill::state::redraw_need(&live.driver.session, &owned.envelope),
                self.frame.window_active.get(),
            );
            if live.driver.ingest(owned).is_err() {
                send_failed = true;
            }
            saw_logging_out = saw_logging_out
                || matches!(live.driver.session.auth, AuthorizationState::LoggingOut);
            progressed = true;
            if budget_start.elapsed() >= INGEST_BUDGET {
                budget_hit = true;
                break;
            }
        }
        if live.driver.end_batch().is_err() {
            send_failed = true;
        }
        if quill::startup_trace::enabled() {
            if matches!(live.driver.session.auth, AuthorizationState::Ready) {
                quill::startup_trace::mark("auth_ready");
            }
            if !live.driver.session.main_order.is_empty() {
                quill::startup_trace::mark("chats_loaded");
            }
        }
        // The receive thread ended on its own (panic or closed channel):
        // nothing more will arrive, so surface it like an unexpected
        // Closed with a Retry instead of a UI that silently goes stale.
        if self
            .connect
            .claim_closed_note(live.bridge.stopped_unexpectedly(), budget_hit)
        {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                StatusNote::silent(tr(keys::Q_PREFS_CONNECTION_TO_TELEGRAM_WAS_CLOSED)),
            );
            progressed = true;
            need = RedrawNeed::Now;
        }
        if let Some(files) = files_in_use {
            live.driver.set_files_in_use(files);
        }
        // The driver's timed work (`quill::connect::ticks`).
        let ticks = live.driver.poll_ticks(
            quill::connect::TickScope::OnScreen { settings_open },
            quill::clock::Instant::now(),
            quill::net_watch::latest(),
        );
        progressed |= ticks.progressed;
        if ticks.redraw_now {
            need = RedrawNeed::Now;
        }
        // A forced reply arms the composer at the next render
        // (`flush_notifications`): draw it now, whatever the updates were.
        let deliver = live.driver.session.force_reply_ready();
        // Parity slice: the selected folder tab may have been deleted or
        // removed remotely (`updateChatFolders`); fall back to Main.
        if let Some(folder_id) = self.screen.chat_list.view.folder()
            && !live
                .driver
                .session
                .chat_list
                .chat_folders
                .iter()
                .any(|f| f.id == folder_id)
        {
            // (`live` is borrowed here, so the view changes on the chat
            // list itself, the same transition `set_chat_list_view` runs.)
            let filter = self.screen.chat_list.view.filter();
            self.screen.chat_list.show_view(filter, None);
        }
        let err = live.driver.session.auth_state.last_auth_error;
        let new_auth = live.driver.session.auth.clone();
        self.auth_ui.follow_auth(&new_auth);
        self.after_sign_in(&prev_auth, &new_auth);
        // Slice auth-logout-warning: the `logOut` flow ends in Closed —
        // restart the live connection at the end of this poll so the user
        // lands back on the login screen instead of the dead "Closed"
        // view. The quit path (`close`) also ends in Closed but never
        // passes through LoggingOut, so it never restarts.
        let logged_out = logout_restart_trigger(saw_logging_out, &new_auth);
        if send_failed {
            self.set_note(StatusNote::error(tr(
                keys::Q_PREFS_FAILED_TO_SEND_TDLIB_REQUEST,
            )));
        } else if progressed {
            if let Some(err) = err {
                self.set_note(StatusNote::error(err.user_message()));
            } else if new_auth != prev_auth {
                self.set_note(StatusNote::silent(live_status_for(&new_auth)));
            }
        }
        // From here on, `progressed` marks results the UI drains (status
        // notes, finished exports, links): those redraw at once.
        let ingested = std::mem::take(&mut progressed);
        // Picture-in-Picture: its account logging out, or its message
        // deleted (tdesktop `sessionChanges`, `itemRemoved`), handled here
        // too because the root render does not run while the main window
        // is minimized or hidden.
        if saw_logging_out
            && let Some(account) = self
                .live
                .as_ref()
                .map(|live| live.driver.session.account.clone())
        {
            self.video_pip_account_ended(&account, cx);
        }
        self.forget_sends_after_auth(&prev_auth, saw_logging_out);
        self.poll_device_qr(cx);
        self.drain_account_notices();
        if ingested {
            self.check_video_pip(cx);
            // A deleted voice note or song stops with its message.
            self.check_playing_track(cx);
            // A contact change invalidated the list the Contacts tab shows.
            self.refetch_open_contacts();
            self.refetch_open_folder_links();
            // The tray, the badge and the OS menus follow what was applied.
            quill::wake::CHROME.poke();
        }
        need = need.max(self.poll_chat_export_progress());
        // Locked: the answers that would show or start something stay
        // where they landed and are drained at the first pass after the
        // unlock (`poll_drains`, docs/decisions/lock-is-a-render-state.md).
        if !self.lock_waits() && self.poll_drains(cx) {
            progressed = true;
        }
        // Under the lock too: a locked settle shows the generic text, and a
        // photo that landed should not wait out the deadline for it.
        progressed |= self.settle_preview_waits(cx);
        self.finish_successful_sends(cx);
        if progressed || send_failed || self.polled_chrome() != shown_before {
            need = RedrawNeed::Now;
        }
        progressed |= ingested;
        // Bots slice: re-run the inline progress check after every batch
        // of session updates, for every window's composer: send a query
        // that waited for its bot or for an older query.
        if progressed {
            self.progress_inline_mode(cx);
        }
        self.deliver_notifications(None, cx);
        self.redraw_polled(need, deliver, cx);
        self.discard_stopped_media_playback(cx);
        // A parked voice note or song starts when its file lands, under the
        // lock too, as tdesktop's player plays on while locked; the lock
        // dropped the parked clips.
        if !self.lock_waits() {
            self.feed_active_video_streams(cx);
        }
        self.resume_play_intent(cx);
        // Documents that finished go where the user saves files; locked,
        // they wait for the unlock (the copy shows a note).
        if !self.lock_waits() {
            self.save_finished_documents(cx);
        }
        if logged_out {
            self.restart_live_connection(cx);
        }
        // Everything drained is applied: whoever reads the applied state
        // (the quick replies box) wakes now, not on the receive thread's
        // earlier poke.
        quill::wake::APPLIED.poke();
        budget_hit
    }

    /// Slice auth-logout-warning: drop the logged-out client and start a
    /// fresh connection — the auth flow resumes at
    /// `WaitTdlibParameters` → phone entry, i.e. the login screen. The
    /// old client is already Closed: the closing set finishes it on the
    /// next poll and the new client opens after that. If the
    /// restart fails the status line says so and the poll loop (which
    /// breaks on `live.is_none()`) stops.
    pub(super) fn restart_live_connection(&mut self, cx: &mut Context<Self>) {
        self.payments.marketplace.forget();
        let account = self.session().map(|session| session.account.clone());
        self.close_screen_client(cx);
        // D2 fix-up: the warning promises "Downloaded media will be
        // erased from this device" — TDLib destroyed its own data, but
        // Quill's decrypted media scratch is only swept at startup. Only
        // this account's: another signed-in account may be using its own.
        if let Some(account) = &account {
            quill::local_path::sweep_account_media_cache(account);
        }
        avatar_icon::forget_cached_icons();
        self.start_connection(cx);
    }

    /// Phase 8.1: run notification clicks and a forced reply, which open
    /// things in the window, then hand out what is still queued. Runs
    /// from `render`, which is the only UI path with a `&mut Window`.
    pub(super) fn flush_notifications(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Where Quill's own notification windows would go. The main
        // window's display is noted when it changes (`display_events`):
        // looking it up enumerates every display.
        self.delivery.windows.platform = super::notify_windows::platform_of(window);
        self.post_debug_notification_once(cx);
        // Inline replies and "Mark as read" need no window; what is left
        // opens a chat.
        // main-only: clicks are the app's; a chat they open is routed.
        self.drain_background_clicks_for_render(cx);
        // main-only: as above.
        for click in self.take_on_screen_open_clicks() {
            self.run_notification_action(click.chat_id, click.action, window, cx);
        }
        // Other accounts: switches asked for by their notifications.
        // main-only: an account switch is the app's.
        self.flush_background_accounts(window, cx);
        self.answer_call_picks(window, cx);
        // B1: a forced reply arms the composer of the window showing its
        // chat, on that window's own frame (`arm_force_reply_here`).
        // main-only: notifications are the app's.
        self.deliver_notifications(Some(window), cx);
    }
}

/// Slice auth-logout-warning D1 fix-up: whether this poll restarts the
/// live connection. `saw_logging_out` is latched through the drain loop
/// (not just `prev_auth`) so a `LoggingOut → Closed` batch arriving in
/// one poll still triggers the restart. The quit path never passes
/// through `LoggingOut`, so it never restarts.
fn logout_restart_trigger(saw_logging_out: bool, new_auth: &AuthorizationState) -> bool {
    saw_logging_out && matches!(new_auth, AuthorizationState::Closed)
}

mod account_notifications;
mod avatar_icon;
pub(in crate::ui) use avatar_icon::{AvatarDecode, forget_cached_icons};
mod debug_notification;
mod deliver;
#[cfg(test)]
pub(in crate::ui) use deliver::attention_asks;
mod inline_reply;
pub(in crate::ui) use inline_reply::activate_everything_with_token;
#[cfg(target_os = "linux")]
mod linux_dbus;
#[cfg(target_os = "linux")]
pub(in crate::ui) use linux_dbus::linux_service_capabilities;
mod native_extras;
mod photo_preview;
pub(in crate::ui) use photo_preview::PreviewWait;
mod poll_drains;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reply_after_switch_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod ringtone_tests;
mod spawn_call_notification;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(in crate::ui) mod viewer_progress_tests;

#[cfg(test)]
mod tests {
    use super::{POLL_PACE, PolledAction, PolledRedraw, logout_restart_trigger};
    use quill::clock::Instant;
    use quill::state::RedrawNeed;
    use quill::telegram::envelope::AuthorizationState;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn conversation_progress_redraws_only_the_conversation_and_holds_nothing_back() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        assert_eq!(
            redraw.decide(RedrawNeed::Conversation, true, start + ms(1)),
            PolledAction::Conversation
        );
        assert_eq!(redraw.next_due(true, start + ms(1)), None);
        // An urgent update in the same poll still redraws everything.
        let _ = redraw.decide(RedrawNeed::Conversation, false, start + ms(2));
        assert_eq!(
            redraw.decide(RedrawNeed::Now, true, start + ms(3)),
            PolledAction::Full
        );
        assert_eq!(redraw.next_due(true, start + ms(3)), None);
        // Behind another app it waits as long as an urgent redraw would.
        let _ = redraw.decide(RedrawNeed::Conversation, false, start + ms(4));
        assert!(redraw.next_due(false, start + ms(4)).is_some());
    }

    #[test]
    fn progress_on_and_off_screen_in_one_poll_redraws_each_at_its_own_pace() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        redraw.record(RedrawNeed::Later, true);
        redraw.record(RedrawNeed::ChatList, true);
        redraw.record(RedrawNeed::Conversation, true);
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, true, start + ms(1)),
            PolledAction::Conversation
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Conversation, true, start + ms(2)),
            PolledAction::Conversation
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, true, start + ms(400)),
            PolledAction::ChatList
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, true, start + ms(1000)),
            PolledAction::Full
        );
        assert_eq!(redraw.next_due(true, start + ms(1000)), None);
    }

    #[test]
    fn a_pending_redraw_is_reported_until_it_is_drawn() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        assert_eq!(redraw.next_due(true, start), None);
        let _ = redraw.decide(RedrawNeed::ChatList, true, start + ms(1));
        assert_eq!(redraw.next_due(true, start + ms(1)), Some(ms(399)));
        let _ = redraw.decide(RedrawNeed::Nothing, true, start + ms(500));
        assert_eq!(redraw.next_due(true, start + ms(500)), None);
    }

    #[test]
    fn the_soonest_owed_redraw_sets_the_due_time() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        let _ = redraw.decide(RedrawNeed::Later, true, start + ms(100));
        assert_eq!(redraw.next_due(true, start + ms(100)), Some(ms(900)));
        let _ = redraw.decide(RedrawNeed::ChatList, true, start + ms(200));
        assert_eq!(redraw.next_due(true, start + ms(200)), Some(ms(200)));
        assert_eq!(redraw.next_due(false, start + ms(200)), Some(ms(1800)));
    }

    #[test]
    fn a_poll_on_the_due_time_draws_what_was_owed() {
        let cases = [
            (RedrawNeed::ChatList, true, PolledAction::ChatList),
            (RedrawNeed::ChatList, false, PolledAction::ChatList),
            (RedrawNeed::Later, true, PolledAction::Full),
            (RedrawNeed::Later, false, PolledAction::Full),
            (RedrawNeed::Now, false, PolledAction::Full),
        ];
        for (need, active, drawn) in cases {
            let start = Instant::now();
            let arrived = start + ms(100);
            let mut redraw = PolledRedraw::new(start);
            assert_eq!(redraw.decide(need, active, arrived), PolledAction::Wait);
            let wait = redraw.next_due(active, arrived);
            let wait = wait.expect("a redraw is owed");
            let early = arrived + wait.saturating_sub(ms(1));
            assert_eq!(
                redraw.decide(RedrawNeed::Nothing, active, early),
                PolledAction::Wait,
                "{need:?} early"
            );
            let due = arrived + wait;
            assert_eq!(
                redraw.decide(RedrawNeed::Nothing, active, due),
                drawn,
                "{need:?} on time"
            );
            assert_eq!(redraw.next_due(active, due), None);
        }
    }

    #[test]
    fn nothing_new_never_redraws() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        for step in 0..100 {
            let at = start + ms(step * 120);
            assert_eq!(
                redraw.decide(RedrawNeed::Nothing, true, at),
                PolledAction::Wait
            );
        }
    }

    #[test]
    fn a_stream_of_chat_list_updates_redraws_the_list_a_few_times_a_second() {
        // Ten presence / typing updates a second for ten seconds, polled
        // every 10 ms in between: the chat list redraws at most every
        // 400 ms, the conversation never.
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        let (mut lists, mut fulls) = (0, 0);
        for tick in 1..=1000_u64 {
            let need = if tick % 10 == 0 {
                RedrawNeed::ChatList
            } else {
                RedrawNeed::Nothing
            };
            match redraw.decide(need, true, start + ms(tick * 10)) {
                PolledAction::ChatList => lists += 1,
                PolledAction::Full => fulls += 1,
                PolledAction::Conversation | PolledAction::Wait => {}
            }
        }
        assert_eq!(fulls, 0);
        assert!((20..=25).contains(&lists), "{lists} chat-list redraws");
    }

    #[test]
    fn a_pending_chat_list_redraw_becomes_full_when_something_else_comes() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        assert_eq!(
            redraw.decide(RedrawNeed::ChatList, true, start + ms(10)),
            PolledAction::Wait
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Now, true, start + ms(20)),
            PolledAction::Full
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, true, start + ms(500)),
            PolledAction::Wait
        );
    }

    #[test]
    fn behind_another_app_batches_stretch() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        assert_eq!(
            redraw.decide(RedrawNeed::ChatList, false, start + ms(1000)),
            PolledAction::Wait
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, false, start + ms(2000)),
            PolledAction::ChatList
        );
        // Urgent updates still redraw every 500 ms.
        assert_eq!(
            redraw.decide(RedrawNeed::Now, false, start + ms(2100)),
            PolledAction::Full
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Now, false, start + ms(2200)),
            PolledAction::Wait
        );
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, false, start + ms(2600)),
            PolledAction::Full
        );
    }

    #[test]
    fn logout_restart_trigger_covers_batched_transition() {
        // D1: `LoggingOut` and `Closed` batched in one poll — the latch
        // saw LoggingOut even though prev_auth was Ready.
        assert!(logout_restart_trigger(true, &AuthorizationState::Closed));
        // Quit path: Closed without ever seeing LoggingOut — no restart.
        assert!(!logout_restart_trigger(false, &AuthorizationState::Closed));
        // LogOut sent but Closed not reached yet — keep polling.
        assert!(!logout_restart_trigger(
            true,
            &AuthorizationState::LoggingOut
        ));
        assert!(!logout_restart_trigger(false, &AuthorizationState::Ready));
    }

    #[test]
    fn a_pending_full_redraw_does_not_hold_the_chat_list_back() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        assert_eq!(
            redraw.decide(RedrawNeed::Later, true, start + ms(100)),
            PolledAction::Wait
        );
        assert_eq!(
            redraw.decide(RedrawNeed::ChatList, true, start + ms(200)),
            PolledAction::Wait
        );
        // The chat list goes out on its own interval...
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, true, start + ms(400)),
            PolledAction::ChatList
        );
        // ...and the full redraw still lands on its own.
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, true, start + ms(1000)),
            PolledAction::Full
        );
    }

    #[test]
    fn delivering_draws_at_once_even_behind_another_app() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        assert_eq!(
            redraw.decide(RedrawNeed::Now, false, start + ms(600)),
            PolledAction::Full
        );
        // A notification queued 10 ms later does not wait out the
        // inactive interval, and takes everything pending with it.
        assert_eq!(
            redraw.decide(RedrawNeed::ChatList, false, start + ms(605)),
            PolledAction::Wait
        );
        assert_eq!(redraw.drawn(start + ms(610)), PolledAction::Full);
        assert_eq!(
            redraw.decide(RedrawNeed::Nothing, false, start + ms(5000)),
            PolledAction::Wait
        );
    }

    /// Feeds `PolledRedraw` a pseudo-random stream of needs, polled the
    /// way the poll loop does (when an update arrives or a redraw comes
    /// due, with the window going to the background and back), and checks
    /// that every need is covered by a redraw no later than its interval
    /// allows: held back, never dropped.
    #[test]
    fn every_need_is_drawn_within_its_interval() {
        let start = Instant::now();
        let mut redraw = PolledRedraw::new(start);
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut at = start;
        // The oldest need not covered yet: (when, need, active then).
        let mut owed_list: Option<Instant> = None;
        let mut owed_full: Option<(Instant, RedrawNeed)> = None;
        let mut active = true;
        for _ in 0..20_000 {
            let arrival = ms(10 + next(111));
            let due = redraw
                .next_due(active, at)
                .map(|due| due.max(POLL_PACE.gap))
                .filter(|due| *due < arrival);
            at += due.unwrap_or(arrival);
            if next(200) == 0 {
                active.toggle();
            }
            let need = match next(10) {
                _ if due.is_some() => RedrawNeed::Nothing,
                0..=4 => RedrawNeed::Nothing,
                5..=7 => RedrawNeed::ChatList,
                8 => RedrawNeed::Later,
                _ => RedrawNeed::Now,
            };
            match need {
                RedrawNeed::ChatList => {
                    owed_list.get_or_insert(at);
                }
                RedrawNeed::Later | RedrawNeed::Now => {
                    let owed = owed_full.get_or_insert((at, need));
                    owed.1 = owed.1.max(need);
                }
                RedrawNeed::Conversation | RedrawNeed::Nothing => {}
            }
            match redraw.decide(need, active, at) {
                PolledAction::Full => {
                    owed_list = None;
                    owed_full = None;
                }
                PolledAction::ChatList => owed_list = None,
                PolledAction::Conversation | PolledAction::Wait => {}
            }
            // The longest an owed redraw may wait, plus one poll gap.
            let slack = POLL_PACE.gap;
            if let Some(since) = owed_list {
                let (on, off) = super::CHAT_LIST_REDRAW;
                let limit = if active { on } else { off };
                assert!(
                    at - since <= limit + slack,
                    "chat list held {:?}",
                    at - since
                );
            }
            if let Some((since, need)) = owed_full {
                let limit = match (need, active) {
                    (RedrawNeed::Now, true) => Duration::ZERO,
                    (RedrawNeed::Now, false) => super::INACTIVE_REDRAW,
                    (_, true) => super::LATER_REDRAW.0,
                    (_, false) => super::LATER_REDRAW.1,
                };
                assert!(
                    at - since <= limit + slack,
                    "{need:?} held {:?} (active: {active})",
                    at - since
                );
            }
        }
    }
}
