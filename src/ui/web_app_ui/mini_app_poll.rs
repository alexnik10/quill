//! The mini-app poll: it sleeps until the helper's reader thread or an
//! applied mini-app answer pokes [`quill::wake::MINI_APPS`], so a hidden or
//! idle app costs no wake-ups. Only the stages that watch other state
//! (a suggested emoji lookup, the phone and payment flows) tick on a short
//! timer while they last.

use super::*;
use crate::ui::status_note::StatusNote;
use crate::ui::wake_wait::{PassEnd, PollPace, backlog_hold, run_poll_loop};
use quill::lang::{keys, tr};

/// A poke is applied after at most `gap`; `ceiling` is the longest an
/// answer with no poke of its own can wait.
const POLL_PACE: PollPace = PollPace {
    gap: Duration::from_millis(30),
    ceiling: Duration::from_secs(5),
};
/// How often a stage that watches other state looks again.
const WATCH_TICK: Duration = Duration::from_millis(250);

impl QuillApp {
    /// Poll the helper and the session's mini-app answers while something
    /// is going on; stops by itself when nothing is left.
    pub(in crate::ui) fn ensure_mini_app_poll(&mut self, cx: &mut Context<Self>) {
        if self.mini_apps.poll.is_some() {
            return;
        }
        // window-scope: the mini app is the screen's; a step aimed at a chat names its chat.
        let task = self.spawn_screen(cx, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let hold = backlog_hold(&executor);
            run_poll_loop(executor, &quill::wake::MINI_APPS, POLL_PACE, hold, || {
                this.update(cx, |this, cx| {
                    let from = this.mini_app_asker();
                    let keep = this.as_asked_by(from, |this| this.poll_mini_apps(cx));
                    if keep {
                        return Some(PassEnd {
                            work_left: false,
                            due: this.mini_app_watch_due(),
                        });
                    }
                    // Nothing is left to wait for: the task held here ends
                    // with this pass, and a later start makes a new one.
                    this.mini_apps.poll = None;
                    None
                })
                .ok()
                .flatten()
            })
            .await;
        });
        self.mini_apps.poll = Some(task);
    }

    /// The window the open app's flow started in: its answers and events
    /// open their boxes and links there (`None`: the main window, also
    /// while no app is open).
    fn mini_app_asker(&self) -> Option<quill::ids::ChatId> {
        self.mini_apps
            .window
            .as_ref()
            .and_then(|window| window.launch_window)
    }

    /// One poll step; `true` while there is still something to wait for.
    pub(super) fn poll_mini_apps(&mut self, cx: &mut Context<Self>) -> bool {
        // The helper's queued events first: a popup the poll side shows
        // replaces the one the helper shows, and a `PopupClosed` already
        // queued for that one is its real answer, not a dismissal.
        let events: Vec<HelperEvent> = match self.mini_apps.window.as_ref() {
            Some(window) => window.events.try_iter().collect(),
            None => Vec::new(),
        };
        for event in events {
            self.handle_helper_event(event, cx);
        }
        self.poll_mini_app_session(cx);
        self.end_lost_data_sends(cx);
        self.end_lost_write_access();
        let overdue = self.mini_apps.window.as_ref().is_some_and(|window| {
            window.helper.start_due_in(quill::clock::Instant::now()) == Some(Duration::ZERO)
        });
        if overdue {
            // The helper started but never said ready: close the launch.
            self.close_mini_app_window(cx);
            self.set_status_note(
                StatusNote::error(tr(keys::Q_MEDIA_THE_MINI_APP_WINDOW_COULDNT)),
                cx,
            );
        }
        self.mini_apps.window.is_some()
            || self.mini_apps.flow.is_waiting()
            || !self.mini_apps.data_sends.is_empty()
            || self.session().is_some_and(|session| {
                session.bots.web_apps.opening().is_some() || session.web_app_answer_due()
            })
    }

    /// A write-access check or grant whose request left flight with no
    /// answer (the stale sweep, a reconnect) never reports: the app hears
    /// "no", and its next request is not turned away as busy, as a lost
    /// emoji status grant ends. Runs after the pass took its answers, so an
    /// answered request is never taken for a lost one.
    fn end_lost_write_access(&mut self) {
        let waiting = match self.mini_apps.window.as_ref().map(|w| w.write_access) {
            Some(
                launch_flow::WriteAccess::Checking(request)
                | launch_flow::WriteAccess::Allowing(request),
            ) => request,
            _ => return,
        };
        let lost = self
            .session()
            .is_some_and(|session| session.requests.get(waiting).is_none());
        if lost {
            self.with_window(|window| {
                window.write_access = launch_flow::WriteAccess::Idle;
                window.emit(BridgeReply::write_access_requested(false));
            });
        }
    }

    /// When a stage that watches other state (nothing pokes for it) wants
    /// its next look: while one is open.
    fn mini_app_watch_due(&self) -> Option<Duration> {
        let window = self.mini_apps.window.as_ref()?;
        if let Some(due) = window.helper.start_due_in(quill::clock::Instant::now()) {
            return Some(due.max(WATCH_TICK));
        }
        let tick =
            (window.phone.waiting_on().is_some() || window.invoice.is_some()).then_some(WATCH_TICK);
        match (window.emoji.resolve_due_in(), tick) {
            (Some(deadline), Some(tick)) => Some(deadline.min(tick)),
            (deadline, tick) => deadline.or(tick),
        }
    }
}
