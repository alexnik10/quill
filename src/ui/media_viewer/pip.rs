//! The viewer's side of Picture-in-Picture (tdesktop
//! `OverlayWidget::switchToPip` and the `closeAndContinue` it hands the
//! window): the viewer's player moves into the window and the viewer
//! closes; "back to the viewer" reopens the viewer on the same clip with
//! the same player, where it was. Opening that clip again from the chat
//! does the same (tdesktop `continueStreaming`).
//!
//! The window goes when the clip's message is deleted, the app locks, the
//! account it belongs to logs out (tdesktop's `itemRemoved`,
//! `passcodeLockChanges`, `sessionChanges`), and when another sound
//! starts ([`QuillApp::sound_starts`]). Switching to another account
//! keeps it playing, as tdesktop keeps the other account's session.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::status_note::StatusNote;
use crate::ui::video_player::VideoPlayer;
use crate::ui::video_player::controls::pip::{
    PipHooks, PipOpen, PipWindow, PipWindowStage, open_pip_window,
};
use quill::ids::{AccountKey, ChatId};
use quill::lang::{keys, tr};
use quill::media_viewer::pip::reopen::{ClipRef, reopen_index};
use std::rc::Rc;

/// An open (or opening) Picture-in-Picture window.
pub(in crate::ui) struct PipLink {
    pub(in crate::ui) window: PipWindowStage,
    /// The account it was opened in.
    account: Option<AccountKey>,
    /// The clip, and the viewer item it was opened from (the viewer
    /// reopens on that item alone when its message is no longer loaded).
    clip: ClipRef,
    item: MediaViewerItem,
    /// The window the viewer was in, brought to the front on the way back.
    return_to: Option<AnyWindowHandle>,
    /// Progressive stream kept alive while PiP plays an uncompleted clip.
    stream: Option<crate::ui::viewer_parts::ActiveVideoStream>,
}

impl PipLink {
    /// The viewer item whose clip it plays.
    pub(in crate::ui) fn item(&self) -> &MediaViewerItem {
        &self.item
    }
}

impl QuillApp {
    /// Whether the viewer's clip may go to Picture-in-Picture: never one
    /// from a secret chat, whose window keeps it out of screen capture
    /// (`capture_block`); a floating window would show it to anything
    /// that captures the screen.
    pub(in crate::ui) fn viewer_may_pip(&self, item: &MediaViewerItem) -> bool {
        !self.chat_is_secret(item.chat_id.0)
    }

    /// The viewer's Picture-in-Picture button (and the Touch Bar's): hand
    /// the playing clip to a floating window and close the viewer.
    pub(in crate::ui) fn open_video_pip(&mut self, cx: &mut Context<Self>) {
        // The window takes the pointer and keys: a Space hold's release
        // never comes.
        self.cancel_viewer_boost(cx);
        // Only clips with the controller go (tdesktop `_streamed->controls`).
        if self.viewer.clip.gif().is_some() || self.viewer_loops() {
            return;
        }
        let Some(item) = self.viewer.state.current().cloned() else {
            return;
        };
        if self.viewer.clip.video() != Some(item.message_id) || !self.viewer_may_pip(&item) {
            return;
        }
        let Some((player, stream)) = self.viewer.clip.take_player_and_stream() else {
            return;
        };
        // The viewer's media-session tick went with the player; the window
        // publishes nothing, so a stale Now Playing entry would stay.
        if self.active_playback_id().is_none() {
            quill::media_session::publish(None);
        }
        let clip = ClipRef {
            message_id: item.message_id,
            offset: self.viewer.state.current_offset(),
            file_id: item.play_file_id,
        };
        let dimensions = item
            .natural_size
            .and_then(|(w, h)| Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?)));
        self.close_every_video_pip(cx);
        // One sound at a time: a live PiP goes too.
        self.close_live_pip(cx);
        self.close_media_viewer(cx);
        let last_volume = self.players.volume.last_audible();
        let account = self.session().map(|session| session.account.clone());
        let weak = cx.entity().downgrade();
        // The link belongs to the viewer of the window that opened it.
        let scope = self.windows.scope;
        let hooks = pip_hooks(weak.clone(), scope);
        let screen = self.screen_epoch();
        // Window creation draws at once: let this update finish first.
        let task = cx.spawn(async move |this, cx| {
            let (return_to, open_task) = cx.update(|cx| {
                let return_to = cx.active_window();
                let display = return_to.and_then(|handle| {
                    handle
                        .update(cx, |_, window, cx| window.display(cx).map(|d| d.id()))
                        .ok()
                        .flatten()
                });
                (
                    return_to,
                    open_pip_window(
                        PipOpen {
                            player,
                            dimensions,
                            hooks,
                            last_volume,
                            display,
                            live: None,
                        },
                        cx,
                    ),
                )
            });
            let opened = open_task.await;
            let _ = this.update(cx, |app, cx| {
                let mut opened = opened;
                app.in_screen_scope(screen, cx, |app, cx| {
                    app.in_window_scope(scope, cx, |app, cx| {
                        let Some(link) = app.viewer.pip.as_mut() else {
                            return;
                        };
                        if !matches!(link.window, PipWindowStage::Opening { .. }) {
                            return;
                        }
                        match opened.take() {
                            Some(window) => {
                                link.window = PipWindowStage::Open(window);
                                link.return_to = return_to;
                            }
                            None => {
                                app.viewer.pip = None;
                                app.set_note(StatusNote::error(tr(keys::Q_MEDIA_PIP_FAILED)));
                            }
                        }
                        cx.notify();
                    });
                });
                // The window that opened it closed (or the account switched)
                // meanwhile: so does the Picture-in-Picture window.
                if let Some(window) = opened {
                    cx.defer(move |cx| close_pip_handle(window, cx));
                }
            });
        });
        self.in_window_scope(scope, cx, |app, _| {
            app.viewer.pip = Some(PipLink {
                window: PipWindowStage::Opening { _open: task },
                account,
                clip,
                item,
                return_to: None,
                stream,
            });
        });
        cx.notify();
    }

    /// Close Picture-in-Picture: its player is dropped and the sound
    /// stops. Runs without the main window drawing (it may be minimized
    /// or hidden to the tray).
    pub(in crate::ui) fn close_video_pip(&mut self, cx: &mut App) {
        if let Some(link) = self.viewer.pip.take() {
            self.cancel_pip_stream(&link);
            close_pip_window(link, cx);
        }
    }

    /// Close Picture-in-Picture whichever window's viewer opened it.
    pub(in crate::ui) fn close_every_video_pip(&mut self, cx: &mut App) {
        for link in self.take_video_pips(cx, |_, _, _| true) {
            self.cancel_pip_stream(&link);
            close_pip_window(link, cx);
        }
    }

    /// Another sound starts (a viewer clip, a story, a voice message or
    /// music, a recording preview, a round video with sound): one sound
    /// plays at a time, so Picture-in-Picture closes (tdesktop
    /// `startStreamingPlayer` drops `_pip`).
    pub(in crate::ui) fn sound_starts(&mut self, cx: &mut App) {
        self.close_every_video_pip(cx);
        self.close_live_pip(cx);
    }

    /// A round video was clicked: when it now plays with sound, that is
    /// a sound starting.
    pub(in crate::ui) fn round_sound_started(&mut self, key: (i64, i64), cx: &mut App) {
        if self.players.inline_videos.is_sounding(key) {
            self.sound_starts(cx);
        }
    }

    /// The account `account` logged out or was removed: its
    /// Picture-in-Picture goes with it (tdesktop `sessionChanges`).
    pub(in crate::ui) fn video_pip_account_ended(
        &mut self,
        account: &AccountKey,
        cx: &mut Context<Self>,
    ) {
        let ended = self.take_video_pips(cx, |_, link, _| link.account.as_ref() == Some(account));
        for link in ended {
            self.cancel_pip_stream(&link);
            close_pip_window(link, cx);
        }
        self.live_pip_account_ended(account, cx);
    }

    /// After updates land and at each root render: the window closed
    /// itself, its message was deleted or the app is locked. Only a real
    /// deletion counts (a tombstone), not the message leaving the loaded
    /// part of the history.
    pub(in crate::ui) fn check_video_pip(&mut self, cx: &mut Context<Self>) {
        // The live PiP's checks (`calls::live_pip`) run with the file's.
        self.check_live_pip(cx);
        // Closed: released, or let go of its player on the way out.
        let closed = self.take_video_pips(cx, |_, link, cx| match &link.window {
            PipWindowStage::Opening { .. } => false,
            PipWindowStage::Open(window) => window
                .view
                .upgrade()
                .is_none_or(|view| view.read(cx).player().is_none()),
        });
        for link in &closed {
            self.cancel_pip_stream(link);
        }
        let locked = self.account.passcode.is_locked();
        let ended =
            self.take_video_pips(cx, |app, link, _| locked || app.pip_message_deleted(link));
        for link in ended {
            self.cancel_pip_stream(&link);
            close_pip_window(link, cx);
        }
    }

    fn cancel_pip_stream(&mut self, link: &PipLink) {
        if let Some(stream) = &link.stream
            && !stream.buffer.is_completed()
        {
            let file_id = stream.buffer.file_id();
            stream.buffer.cancel();
            if let Some(live) = self.live.as_mut() {
                let _ = live.driver.cancel_download(file_id);
            }
        }
    }

    /// The clip's message was really deleted (a tombstone), not only
    /// paged out of the loaded history.
    fn pip_message_deleted(&self, link: &PipLink) -> bool {
        let (chat, message) = (link.item.chat_id, link.clip.message_id);
        let Some(account) = link.account.as_ref() else {
            return false;
        };
        // The clip's own account: the one on screen or a background client.
        let session = self
            .session()
            .filter(|session| &session.account == account)
            .or_else(|| {
                let live = self.background.client(account)?.live()?;
                Some(&live.driver.session)
            });
        session
            .and_then(|session| session.histories.get(&chat.0))
            .is_some_and(|history| history.is_tombstone(message))
    }

    /// The viewer is opening `item`: when Picture-in-Picture plays that
    /// very clip, its player comes back to the viewer (no restart) and the
    /// window closes.
    pub(super) fn take_pip_player_for(
        &mut self,
        item: &MediaViewerItem,
        cx: &mut Context<Self>,
    ) -> Option<(
        VideoPlayer,
        Option<crate::ui::viewer_parts::ActiveVideoStream>,
    )> {
        let link = self.viewer.pip.as_ref()?;
        let account = self.session().map(|session| session.account.clone());
        if !link.clip.is(item) || link.item.chat_id != item.chat_id || account != link.account {
            return None;
        }
        let pip = link.window.window()?.clone();
        let view = pip.view.upgrade()?;
        let player = view.read(cx).player().cloned()?;
        let mut link = self.viewer.pip.take()?;
        let stream = link.stream.take();
        let win = link.window.into_window()?;
        cx.defer(move |cx| {
            let _ = win.window.update(cx, |_, window, cx| {
                view.update(cx, |pip, cx| pip.detach(window, cx));
            });
        });
        Some((player, stream))
    }

    /// The viewer plays `player` (from Picture-in-Picture) as it is: no
    /// reopen, no seek; its play state, position, volume and rate stay.
    pub(super) fn adopt_viewer_player(
        &mut self,
        item: &MediaViewerItem,
        player: VideoPlayer,
        stream: Option<crate::ui::viewer_parts::ActiveVideoStream>,
        cx: &mut Context<Self>,
    ) {
        let total = player.transport().total();
        let duration = if total > 0.0 {
            total
        } else {
            f64::from(item.duration_secs.unwrap_or(0).max(0))
        };
        player.clear_watchers();
        self.viewer
            .clip
            .play_with_stream(item.message_id, player, stream);
        self.create_viewer_sliders(duration, cx);
        self.ensure_viewer_session_tick(cx);
        cx.notify();
    }

    /// "Back to the viewer": reopen the viewer on the window's clip, which
    /// takes the window's player (`take_pip_player_for`). The clip is found
    /// by its album position and file in the chat's loaded media; a
    /// message no longer loaded opens alone. When the viewer can't take the
    /// player (another account is active, the file is gone), the window
    /// stays.
    fn pip_enlarge_requested(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.viewer.pip.as_ref() else {
            return;
        };
        let account = self.session().map(|session| session.account.clone());
        if account != link.account {
            return;
        }
        let Some(player) = link
            .window
            .window()
            .and_then(|win| win.view.upgrade())
            .and_then(|view| view.read(cx).player().cloned())
        else {
            return;
        };
        let (clip, item, return_to) = (link.clip, link.item.clone(), link.return_to);
        let items = self
            .history_holding(item.chat_id, item.message_id)
            .map(|messages| collect_media_items(&messages.values().cloned().collect::<Vec<_>>()))
            .unwrap_or_default();
        self.viewer.state = match reopen_index(&items, &clip) {
            Some(index) => MediaViewer::open(items, index),
            None => MediaViewer::open(vec![item], 0),
        };
        self.viewer_note_activity(cx);
        self.reset_viewer_item_state(cx);
        let taken = self
            .viewer
            .clip
            .player()
            .is_some_and(|viewer| viewer.same_as(&player));
        if !taken {
            // Nothing reopened the clip: the window keeps playing it.
            self.close_media_viewer(cx);
            cx.notify();
            return;
        }
        cx.defer(move |cx| {
            cx.activate(true);
            if let Some(handle) = return_to {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
        });
        cx.notify();
    }

    /// The window's volume changed: it is the app's video volume too, and
    /// the player bar's speaker shows it.
    fn pip_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.players.volume = self.players.volume.set(volume);
        self.players.audio.set_volume(self.players.volume());
        cx.notify();
    }
}

/// Close a Picture-in-Picture window handle immediately.
fn close_pip_handle(win: PipWindow, cx: &mut App) {
    let view = win.view.clone();
    let _ = win.window.update(cx, |_, window, cx| {
        let _ = view.update(cx, |pip, cx| pip.close(window, cx));
    });
}

/// Close a Picture-in-Picture window whose link was taken.
fn close_pip_window(link: PipLink, cx: &mut App) {
    let Some(win) = link.window.into_window() else {
        return;
    };
    // Not from inside this update: the window's view may be the one
    // that asked.
    cx.defer(move |cx| close_pip_handle(win, cx));
}

/// What the window tells the app (each deferred by the window). `scope`
/// is the window whose viewer opened it (`None`: the main window): its
/// link sits in that window's slot, and "back to the viewer" reopens
/// that window's viewer.
fn pip_hooks(app: WeakEntity<QuillApp>, scope: Option<ChatId>) -> PipHooks {
    let closed = app.clone();
    let enlarge = app.clone();
    PipHooks {
        closed: Rc::new(move |cx| {
            let _ = closed.update(cx, |app, cx| {
                // A link whose view is gone; a newer window keeps its own.
                app.check_video_pip(cx);
            });
        }),
        enlarge: Rc::new(move |cx| {
            let _ = enlarge.update(cx, |app, cx| {
                app.in_window_scope(scope, cx, |app, cx| app.pip_enlarge_requested(cx))
            });
        }),
        volume: Rc::new(move |volume, cx| {
            let _ = app.update(cx, |app, cx| app.pip_volume(volume, cx));
        }),
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "pip_tests.rs"]
mod tests;
