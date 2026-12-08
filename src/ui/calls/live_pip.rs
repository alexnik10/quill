//! Live Picture-in-Picture: a stream's or a live story's live player in
//! the file PiP's window (`video_player::controls::pip`), in the live
//! controller's PiP form. tdesktop has no live PiP; its window, placement
//! and moves are the file PiP's (`media_view_pip.cpp`).
//!
//! - The stream window's PiP button and the live story header's open it:
//!   the stream window closes (as you closing it would) and the story
//!   viewer closes, while the call, the player and its feed go on. The
//!   call's sound keeps playing through the call.
//! - Enlarge reopens the stream window or the story viewer on the same
//!   story; once it shows the picture, the window lets go of the player
//!   (the same one: nothing restarts).
//! - Close keeps a stream's call (the main window's call bar brings the
//!   stream window back). A live story has no surface but the viewer, so
//!   closing its PiP leaves it, as closing the viewer does.
//! - One sound at a time: it closes a file PiP and a file PiP closes it,
//!   and so does any other sound starting (`QuillApp::sound_starts`).
//! - It goes on lock, on logout of its account, and when its call or
//!   stream ends. A rejoin or a restart does not close it: the window
//!   plays the new feed (`live_pip_follow`).
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::status_note::StatusNote;
use crate::ui::video_player::VideoPlayer;
use crate::ui::video_player::controls::pip::{
    LivePip, LivePipFacts, PipHooks, PipOpen, PipWindow, PipWindowStage, open_pip_window,
};
use gpui_kit::*;
use quill::calls::engine::StreamState;
use quill::ids::{AccountKey, ChatId};
use quill::lang::{keys, tr};
use std::rc::Rc;

/// What a live PiP plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LivePipSource {
    /// A live stream's picture, by its group call.
    Stream { call_id: i32 },
    /// A live story.
    Story { chat_id: ChatId, story_id: i32 },
}

/// An open (or opening) live PiP.
pub(crate) struct LivePipLink {
    pub(crate) window: PipWindowStage,
    pub(crate) source: LivePipSource,
    /// The account it was opened in.
    account: Option<AccountKey>,
    /// The window the picture was in, brought to the front on enlarge.
    return_to: Option<AnyWindowHandle>,
}

impl QuillApp {
    /// The live story the PiP plays: the viewer keeps it joined.
    pub(crate) fn live_pip_story(&self) -> Option<(ChatId, i32)> {
        match self.group_call.live_pip.as_ref()?.source {
            LivePipSource::Story { chat_id, story_id } => Some((chat_id, story_id)),
            LivePipSource::Stream { .. } => None,
        }
    }

    /// The PiP plays the stream: its player and state outlive the
    /// stream window.
    pub(crate) fn live_pip_keeps_stream(&self) -> bool {
        self.group_call
            .live_pip
            .as_ref()
            .is_some_and(|link| matches!(link.source, LivePipSource::Stream { .. }))
    }

    /// The stream bar's PiP button: the stream's picture goes into a
    /// floating window and the stream window closes; the call stays.
    /// Refused while locked: the lock closes Picture-in-Picture
    /// (`check_live_pip`), so the stream window would close for a PiP that
    /// never shows; the stream window stays instead.
    pub(crate) fn open_stream_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refused_while_locked() {
            return;
        }
        let Some(call_id) = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .map(|call| call.id)
        else {
            return;
        };
        let Some(player) = self.group_call.stream.player.clone() else {
            return;
        };
        let return_to = Some(window.window_handle());
        self.open_live_pip(player, LivePipSource::Stream { call_id }, return_to, cx);
        self.group_call_screen.window_closed_by_user = Some(call_id);
        self.group_call_screen.clear_stream_wish();
        self.close_call_box();
        // The stream window goes now, out of full screen first, rather
        // than on the main window's next frame.
        if self.group_call.window.is(window.window_handle()) {
            self.group_call.window = crate::ui::group_call_state::CallWindow::Closed;
            crate::ui::group_call_stream_layout::leave_stream_full(window);
            window.remove_window();
        }
        cx.notify();
    }

    /// The live story header's PiP button: the story's picture goes into
    /// a floating window and the viewer closes; the story stays joined.
    pub(crate) fn open_story_pip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((chat_id, story_id)) = self.stories.live.watching() else {
            return;
        };
        let Some(player) = self.stories.live.player.clone() else {
            return;
        };
        let return_to = Some(window.window_handle());
        let source = LivePipSource::Story { chat_id, story_id };
        self.open_live_pip(player, source, return_to, cx);
        self.close_story_viewer(cx);
    }

    pub(in crate::ui) fn open_live_pip(
        &mut self,
        player: VideoPlayer,
        source: LivePipSource,
        return_to: Option<AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        // One sound at a time; one live PiP at a time.
        self.close_every_video_pip(cx);
        self.close_live_pip(cx);
        let account = self.session().map(|session| session.account.clone());
        let weak = cx.entity().downgrade();
        let display = return_to.and_then(|handle| {
            handle
                .update(cx, |_, window, cx| window.display(cx).map(|d| d.id()))
                .ok()
                .flatten()
        });
        let open = PipOpen {
            dimensions: player.picture_size(),
            player,
            hooks: live_pip_hooks(weak.clone()),
            last_volume: 1.0,
            display,
            live: Some(live_pip_controls(weak.clone(), source)),
        };
        // Window creation draws at once: this update finishes first.
        // window-scope: the live PiP is the app's (`group_call`), no chat window's.
        // screen-scope: the live PiP belongs to the app and outlives an account switch; this opens or closes its window.
        let task = cx.spawn(async move |this, cx| {
            let opened = cx.update(|cx| open_pip_window(open, cx)).await;
            let _ = this.update(cx, |app, cx| {
                let Some(link) = app.group_call.live_pip.as_mut() else {
                    // The link is gone (the task would have been dropped
                    // with it): the window goes too.
                    if let Some(window) = opened {
                        close_window(window, false, cx);
                    }
                    return;
                };
                match opened {
                    Some(window) => link.window = PipWindowStage::Open(window),
                    None => {
                        app.group_call.live_pip = None;
                        // The stream window went when PiP was pressed: it
                        // may open again.
                        if let LivePipSource::Stream { call_id } = source
                            && app.group_call_screen.window_closed_by_user == Some(call_id)
                        {
                            app.group_call_screen.window_closed_by_user = None;
                        }
                        app.set_note(StatusNote::error(tr(keys::Q_MEDIA_PIP_FAILED)));
                        app.check_live_pip(cx);
                    }
                }
                cx.notify();
            });
        });
        self.group_call.live_pip = Some(LivePipLink {
            window: PipWindowStage::Opening { _open: task },
            source,
            account,
            return_to,
        });
    }

    /// Close the live PiP. A stream's call stays (the next window sync
    /// drops its player while its window stays closed); a live story the
    /// viewer does not show is left at the next check. Runs without the
    /// main window drawing.
    pub(crate) fn close_live_pip(&mut self, cx: &mut App) {
        let Some(link) = self.group_call.live_pip.take() else {
            return;
        };
        if let Some(window) = link.window.into_window() {
            close_window(window, false, cx);
        }
        cx.refresh_windows();
    }

    /// The window shows the picture again (the stream window, or the
    /// viewer on the story): the PiP lets go of the player, which plays on
    /// there, and closes.
    fn detach_live_pip(&mut self, cx: &mut Context<Self>) {
        if let Some(window) = self
            .group_call
            .live_pip
            .take()
            .and_then(|link| link.window.into_window())
        {
            close_window(window, true, cx);
        }
    }

    /// Enlarge: back to the stream window or the story.
    fn live_pip_enlarge(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.group_call.live_pip.as_ref() else {
            return;
        };
        // Another account is active: its windows cannot take the player,
        // so the PiP closes (a stream's call stays on its account).
        let account = self.session().map(|session| session.account.clone());
        if account != link.account {
            self.close_live_pip(cx);
            cx.notify();
            return;
        }
        let (source, return_to) = (link.source, link.return_to);
        match source {
            LivePipSource::Stream { .. } => self.show_group_call_window(cx),
            LivePipSource::Story { chat_id, story_id } => {
                let items = self
                    .session()
                    .map(|session| {
                        quill::story_viewer::collect_found_story_items(
                            &[(chat_id.0, story_id)],
                            &session.stories.stories,
                        )
                    })
                    .unwrap_or_default();
                // The story is gone: nothing can take the picture back.
                if items.is_empty() {
                    self.close_live_pip(cx);
                    cx.notify();
                    return;
                }
                self.begin_story_viewer(items, 0, cx);
                if let Some(handle) = return_to {
                    cx.defer(move |cx| {
                        cx.activate(true);
                        let _ = handle.update(cx, |_, window, _| window.activate_window());
                    });
                }
            }
        }
        self.check_live_pip(cx);
        cx.notify();
    }

    /// After updates land and at each root render: the window closed
    /// itself, the picture shows elsewhere again, the app locked, or the
    /// call or stream ended.
    pub(crate) fn check_live_pip(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.group_call.live_pip.as_ref() else {
            // A live story kept by a PiP that is gone, with no viewer on
            // it: leave it, as closing the viewer would have.
            if self.stories.live.watching().is_some() && !self.stories.viewer.is_open() {
                self.sync_live_story(cx);
            }
            return;
        };
        let source = link.source;
        if let Some(window) = link.window.window() {
            let closed = window
                .view
                .upgrade()
                .is_none_or(|view| view.read(cx).player().is_none());
            if closed {
                self.group_call.live_pip = None;
                self.check_live_pip(cx);
                return;
            }
        }
        let locked = self.account.passcode.is_locked();
        if locked || !self.live_pip_source_alive(source) {
            // The lock, not the user, closes a stream's PiP: its call
            // window comes back and draws under the lock, as call windows
            // do, so the call keeps a window and a picture.
            if let LivePipSource::Stream { call_id } = source
                && locked
                && self.group_call_screen.window_closed_by_user == Some(call_id)
            {
                self.group_call_screen.window_closed_by_user = None;
            }
            self.close_live_pip(cx);
            return;
        }
        // A rejoin or a restart gave the source a new feed: the window
        // plays it (`live_pip_follow`).
        self.follow_live_pip_feed(cx);
        let Some(link) = self.group_call.live_pip.as_ref() else {
            return;
        };
        let shown_again =
            match source {
                LivePipSource::Stream { .. } => self.group_call.window.handle().is_some(),
                LivePipSource::Story { chat_id, story_id } => {
                    self.stories.viewer.is_open()
                        && self.stories.viewer.current().is_some_and(|item| {
                            item.chat_id == chat_id && item.story_id == story_id
                        })
                }
            };
        if shown_again && link.window.window().is_some() {
            self.detach_live_pip(cx);
        }
    }

    /// The PiP's call is still there and its picture not over: the stream
    /// or live story's call is tracked, not left, and not ended; a live
    /// story is still the one watched. A stream's call being rejoined
    /// on its own (`ActiveGroupCall::rejoining`: TDLib's `need_rejoin`
    /// or the driver's rejoin, while attempts are left) counts: its new
    /// feed comes into the same window. Once the attempts are spent the
    /// PiP closes, as for a left call; the stream window keeps the
    /// manual Rejoin.
    fn live_pip_source_alive(&self, source: LivePipSource) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        // The same call id on another account is not this PiP's call.
        if self
            .group_call
            .live_pip
            .as_ref()
            .is_some_and(|link| link.account.as_ref() != Some(&session.account))
        {
            return false;
        }
        let calls = &session.calls;
        match source {
            LivePipSource::Stream { call_id } => {
                calls.active_group_call.as_ref().is_some_and(|call| {
                    call.id == call_id
                        && (call.is_joined || call.rejoining())
                        && !call.rejoin.is_left()
                        && call.media.stream_state() != StreamState::Ended
                })
            }
            LivePipSource::Story { chat_id, story_id } => {
                self.stories.live.watching() == Some((chat_id, story_id))
                    && !calls
                        .story_stream
                        .as_ref()
                        .is_some_and(|call| call.media.stream_state() == StreamState::Ended)
            }
        }
    }

    /// The account `account` logged out or was removed: its live PiP
    /// goes with it.
    pub(crate) fn live_pip_account_ended(&mut self, account: &AccountKey, cx: &mut Context<Self>) {
        if self
            .group_call
            .live_pip
            .as_ref()
            .is_some_and(|link| link.account.as_ref() == Some(account))
        {
            self.close_live_pip(cx);
        }
    }

    /// The badge and the mute toggle's state.
    fn live_pip_facts(&self, source: LivePipSource) -> LivePipFacts {
        let calls = self.session().map(|s| &s.calls);
        let (call, muted) = match source {
            LivePipSource::Stream { .. } => (
                calls.and_then(|c| c.active_group_call.as_ref()),
                self.stream_muted(),
            ),
            LivePipSource::Story { .. } => (
                calls.and_then(|c| c.story_stream.as_ref()),
                self.live_story_muted(),
            ),
        };
        LivePipFacts {
            viewers: call.map_or(0, |call| call.viewer_count),
            muted,
        }
    }

    fn toggle_live_pip_mute(&mut self, source: LivePipSource, cx: &mut Context<Self>) {
        match source {
            LivePipSource::Stream { .. } => self.toggle_stream_mute(cx),
            LivePipSource::Story { .. } => self.toggle_live_story_sound(cx),
        }
    }
}

/// Close `window` (deferred: its view may be the one that asked).
/// `detach`: the picture shows elsewhere, so the player is let go of
/// without telling the owner it closed.
fn close_window(window: PipWindow, detach: bool, cx: &mut App) {
    cx.defer(move |cx| {
        let view = window.view.clone();
        let _ = window.window.update(cx, |_, window, cx| {
            let _ = view.update(cx, |pip, cx| {
                if detach {
                    pip.detach(window, cx);
                } else {
                    pip.close(window, cx);
                }
            });
        });
    });
}

/// What the window tells the app (each deferred by the window).
fn live_pip_hooks(app: WeakEntity<QuillApp>) -> PipHooks {
    let closed = app.clone();
    PipHooks {
        closed: Rc::new(move |cx| {
            let _ = closed.update(cx, |app, cx| app.check_live_pip(cx));
        }),
        enlarge: Rc::new(move |cx| {
            let _ = app.update(cx, |app, cx| app.live_pip_enlarge(cx));
        }),
        // No volume line: the sound is the call's.
        volume: Rc::new(|_, _| {}),
    }
}

/// The live controls' facts and mute, read from the app.
fn live_pip_controls(app: WeakEntity<QuillApp>, source: LivePipSource) -> LivePip {
    let facts = app.clone();
    let feed_left = app.clone();
    LivePip {
        feed_left: Rc::new(move |cx| {
            let _ = feed_left.update(cx, |app, cx| app.check_live_pip(cx));
        }),
        facts: Rc::new(move |cx| {
            facts
                .upgrade()
                .map(|app| app.read(cx).live_pip_facts(source))
                .unwrap_or_default()
        }),
        toggle_mute: Rc::new(move |cx| {
            let _ = app.update(cx, |app, cx| app.toggle_live_pip_mute(source, cx));
        }),
        back_label: match source {
            LivePipSource::Stream { .. } => tr(keys::Q_AV_LIVE_PIP_BACK_STREAM),
            LivePipSource::Story { .. } => tr(keys::Q_AV_LIVE_PIP_BACK_STORY),
        },
    }
}
