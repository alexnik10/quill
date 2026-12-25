//! In-viewer video: autoplay on the video player core
//! (`video_player`), the system media session, and the decoded-frame
//! helpers shared with inline playback and calls.

use super::*;
use crate::ui::play_intent::PlayTarget;
use crate::ui::viewer_parts::ActiveVideoStream;
use quill::lang::{keys, tr, tr_with};
use quill::locks::lock_or_recover;
use quill::video_stream::StreamBuffer;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

impl QuillApp {
    /// Start viewer playback when the current item is a video whose clip is
    /// local, or stream it progressively when `supports_streaming` is set;
    /// otherwise download the full clip and play once it lands.
    pub(in crate::ui) fn maybe_autoplay_viewer_video(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.viewer.state.current().cloned() else {
            return;
        };
        let path = self.viewer_clip_path(&item);
        let can_stream = self.viewer_can_stream(&item);
        // The player opens the file (or stream) itself: there are no frames to wait for.
        match decide_viewer_video_start_with_stream(&item, path.is_some(), can_stream) {
            ViewerVideoStart::Nothing => {}
            ViewerVideoStart::StreamNow => {
                self.drop_play_intents_for_viewer_here();
                self.stream_viewer_video(&item, cx);
            }
            ViewerVideoStart::ParkDownload => {
                if let Some(play_id) = item.play_file_id {
                    let target = PlayTarget::Viewer {
                        chat: item.chat_id,
                        message: item.message_id,
                        window: self.windows.scope,
                    };
                    self.play_when_ready(play_id, target, cx);
                }
            }
            ViewerVideoStart::PlayNow => {
                self.drop_play_intents_for_viewer_here();
                // `decide_viewer_video_start_with_stream` only returns `PlayNow` for a local clip.
                let Some(path) = path else {
                    return;
                };
                self.play_viewer_video(&item, &path, cx);
            }
        }
    }

    fn viewer_can_stream(&self, item: &MediaViewerItem) -> bool {
        if !crate::ui::video_player::supported() || !item.supports_streaming {
            return false;
        }
        let Some(play_id) = item.play_file_id else {
            return false;
        };
        self.session()
            .and_then(|session| session.media.files.get(&play_id.0))
            .is_some_and(|file| file.size > 0 && file.local.can_be_downloaded())
    }

    /// A `.gif` file (not a GIF animation sent as MP4).
    fn viewer_is_gif_file(item: &MediaViewerItem, path: &std::path::Path) -> bool {
        item.mime_type
            .as_deref()
            .is_some_and(|mime| mime.eq_ignore_ascii_case("image/gif"))
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
    }

    /// The viewer clip's transport, while one is open.
    pub(in crate::ui) fn viewer_transport(&self) -> Option<crate::ui::video_player::Transport> {
        self.viewer.clip.player().map(|player| player.transport())
    }

    /// The viewer clip plays (or is about to): a GIF image always does.
    pub(in crate::ui) fn viewer_video_playing(&self) -> bool {
        self.viewer.clip.gif().is_some()
            || self
                .viewer_transport()
                .is_some_and(|transport| transport.is_playing())
    }

    /// The current item is a GIF: loops, no sound, no transport.
    pub(in crate::ui) fn viewer_loops(&self) -> bool {
        self.viewer
            .state
            .current()
            .is_some_and(MediaViewerItem::loops)
    }

    /// Play `item`'s clip in the viewer from its start (or the second a
    /// media-timestamp link asked for). Stops every other player first —
    /// one thing plays at a time. GIFs loop silently with no transport.
    pub(in crate::ui) fn play_viewer_video(
        &mut self,
        item: &MediaViewerItem,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        use crate::ui::video_player::{Purpose, VideoPlayer};
        // The clip Picture-in-Picture plays (back to the viewer, or
        // opened again from the chat): the same player goes on
        // (tdesktop `continueStreaming`).
        if let Some((player, stream)) = self.take_pip_player_for(item, cx) {
            self.adopt_viewer_player(item, player, stream, cx);
            return;
        }
        self.prepare_viewer_video_start(item, cx);
        let looping = item.loops();
        let duration = item.duration_secs.unwrap_or(0).max(0) as f64;
        if looping
            && Self::viewer_is_gif_file(item, path)
            && !crate::ui::video_player::plays_gif_files()
        {
            self.viewer
                .clip
                .animate(item.message_id, path.to_path_buf());
            cx.notify();
            return;
        }
        let hint = (duration > 0.0).then_some(duration);
        let purpose = if looping {
            Purpose::ViewerLoop
        } else {
            Purpose::Viewer
        };
        let player = match VideoPlayer::open(path, purpose, hint, cx) {
            Ok(player) => player,
            Err(err) => {
                self.stop_viewer_video();
                self.viewer.clip.fail(viewer_error_message(item, &err));
                cx.notify();
                return;
            }
        };
        self.finish_viewer_player_open(item, player, None, duration, cx);
    }

    /// Start progressive streaming playback for `item` before its full file
    /// has finished downloading.
    pub(in crate::ui) fn stream_viewer_video(
        &mut self,
        item: &MediaViewerItem,
        cx: &mut Context<Self>,
    ) {
        use crate::ui::video_player::{Purpose, VideoPlayer};
        if let Some((player, stream)) = self.take_pip_player_for(item, cx) {
            self.adopt_viewer_player(item, player, stream, cx);
            return;
        }
        let Some(play_id) = item.play_file_id else {
            return;
        };
        let Some(file) = self
            .session()
            .and_then(|s| s.media.files.get(&play_id.0))
            .cloned()
        else {
            return;
        };
        let Ok(total_size) = u64::try_from(file.size) else {
            return;
        };
        if total_size == 0 {
            return;
        }
        self.prepare_viewer_video_start(item, cx);
        let mime = item.mime_type.as_deref().unwrap_or("video/mp4");
        let stream = StreamBuffer::new(play_id, total_size, mime);
        stream.on_file_update(&file);
        self.playback.active_streams.push(Arc::downgrade(&stream));

        let wake_queue: Arc<Mutex<(VecDeque<u64>, Option<futures_channel::oneshot::Sender<()>>)>> =
            Arc::new(Mutex::new((VecDeque::new(), None)));
        let wake_push = wake_queue.clone();
        stream.set_need_data_wake(Box::new(move |offset| {
            let notify = {
                let mut q = lock_or_recover(&wake_push);
                q.0.push_back(offset);
                q.1.take()
            };
            if let Some(tx) = notify {
                let _ = tx.send(());
            }
        }));
        let stream_weak = Arc::downgrade(&stream);
        let screen = self.screen_epoch();
        let driver_task = cx.spawn(async move |app, cx| {
            loop {
                let (next_offset, wait_rx) = {
                    let mut q = lock_or_recover(&wake_queue);
                    if let Some(offset) = q.0.pop_front() {
                        (Some(offset), None)
                    } else {
                        let (tx, rx) = futures_channel::oneshot::channel();
                        q.1 = Some(tx);
                        (None, Some(rx))
                    }
                };
                let offset = match next_offset {
                    Some(offset) => offset,
                    None => {
                        let Some(rx) = wait_rx else { break };
                        if rx.await.is_err() {
                            break;
                        }
                        continue;
                    }
                };
                let Some(strong) = stream_weak.upgrade() else {
                    break;
                };
                let weak = Arc::downgrade(&strong);
                drop(strong);
                if app
                    .update(cx, |this, cx| {
                        this.in_screen_scope(screen, cx, |this, cx| {
                            this.drive_video_stream(&weak, offset, cx);
                        });
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.drive_video_stream(&Arc::downgrade(&stream), 0, cx);

        let duration = item.duration_secs.unwrap_or(0).max(0) as f64;
        let hint = (duration > 0.0).then_some(duration);
        let purpose = if item.loops() {
            Purpose::ViewerLoop
        } else {
            Purpose::Viewer
        };
        let player = match VideoPlayer::open_stream(stream.clone(), purpose, hint, cx) {
            Ok(player) => player,
            Err(err) => {
                stream.cancel();
                if let Some(live) = self.live.as_mut() {
                    let _ = live.driver.cancel_download(play_id);
                }
                self.stop_viewer_video();
                self.viewer.clip.fail(viewer_error_message(item, &err));
                cx.notify();
                return;
            }
        };
        let active = ActiveVideoStream {
            buffer: stream,
            _driver: driver_task,
        };
        self.finish_viewer_player_open(item, player, Some(active), duration, cx);
    }

    fn prepare_viewer_video_start(&mut self, item: &MediaViewerItem, cx: &mut Context<Self>) {
        // A clip with sound ends Picture-in-Picture (tdesktop
        // `startStreamingPlayer`); a silent loop leaves it playing.
        if !item.loops() {
            self.sound_starts(cx);
        }
        self.stop_voice_playback();
        self.stop_audio_playback();
        self.stop_animation_playback();
        self.stop_viewer_video();
        self.viewer.clip.clear_error();
    }

    fn finish_viewer_player_open(
        &mut self,
        item: &MediaViewerItem,
        player: crate::ui::video_player::VideoPlayer,
        stream: Option<ActiveVideoStream>,
        duration: f64,
        cx: &mut Context<Self>,
    ) {
        let looping = item.loops();
        let start = self
            .viewer
            .pending_seek
            .take_if(|(key, _)| *key == quill::ids::ChatMessage::new(item.chat_id, item.message_id))
            .map(|(_, secs)| secs.max(0.0))
            .or_else(|| {
                item.is_video_photo()
                    .then(|| self.viewer_photo_clip_start())
            })
            .unwrap_or(0.0);
        if looping {
            player.set_looping(true);
            player.set_volume(0.0);
        } else {
            player.set_volume(self.players.volume());
            player.set_rate(self.players.speed);
        }
        if start > 0.0 {
            player.seek(start);
        }
        player.play();
        self.viewer
            .clip
            .play_with_stream(item.message_id, player, stream);
        if !looping {
            self.create_viewer_sliders(duration, cx);
        }
        self.ensure_viewer_session_tick(cx);
        cx.notify();
    }

    fn drive_video_stream(
        &mut self,
        stream_weak: &Weak<StreamBuffer>,
        offset: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(stream) = stream_weak.upgrade() else {
            return;
        };
        if !stream.should_request_download(offset) {
            return;
        }
        let Ok(offset_i64) = i64::try_from(offset) else {
            return;
        };
        if let Some(live) = self.live.as_mut() {
            match live
                .driver
                .download_file_stream(stream.file_id(), offset_i64, 0)
            {
                Ok(Some(_)) => stream.note_download_requested(offset),
                Ok(None) => {}
                Err(_) => stream.fail(tr(keys::Q_OPS_COULD_NOT_DOWNLOAD_PLEASE_TRY)),
            }
        } else if let Some(session) = self.demo_session.as_mut()
            && session.wants_play_download(stream.file_id())
        {
            session.begin_user_download(stream.file_id());
            stream.note_download_requested(offset);
        }
        cx.notify();
    }

    /// Feed newly arrived `updateFile` states into any active progressive
    /// video streams.
    pub(in crate::ui) fn feed_active_video_streams(&mut self, cx: &mut Context<Self>) {
        if self.playback.active_streams.is_empty() {
            return;
        }
        let mut live_streams = Vec::new();
        self.playback.active_streams.retain(|weak| {
            if let Some(stream) = weak.upgrade() {
                live_streams.push(stream);
                true
            } else {
                false
            }
        });
        if live_streams.is_empty() {
            return;
        }
        let Some(session) = self.session() else {
            return;
        };
        let mut changed = false;
        for stream in live_streams {
            let file_id = stream.file_id().0;
            if session.media.downloads.is_failed(file_id) {
                stream.fail(tr(keys::Q_OPS_COULD_NOT_DOWNLOAD_PLEASE_TRY));
                changed = true;
            } else if let Some(file) = session.media.files.get(&file_id) {
                stream.on_file_update(file);
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// MED1: the seek and volume sliders of the player panel.
    pub(super) fn create_viewer_sliders(&mut self, duration: f64, cx: &mut Context<Self>) {
        self.create_viewer_seek_slider(duration, cx);
        // MED1: volume slider (0–100%); applies on release.
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(100.0)
                .default_value((self.players.volume() * 100.0).round())
                .label(tr(keys::Q_AV_VOLUME_2))
        });
        // The sliders are this viewer's: their events act on this window's.
        let scope = self.windows.scope;
        cx.subscribe(&volume, move |this, _, event, cx| {
            this.in_window_scope(scope, cx, |this, cx| this.on_viewer_volume_event(event, cx));
        })
        .detach();
        self.viewer.controls.volume = Some(volume);
    }

    /// The seek slider, in seconds over `0..=duration` (0.1 s steps): the
    /// scrubber's `Change` previews, `Release` seeks. Created once and updated
    /// in-place via `SliderState::set_max` when the player learns a different
    /// length (`sync_viewer_seek_slider`).
    pub(super) fn create_viewer_seek_slider(&mut self, duration: f64, cx: &mut Context<Self>) {
        let position = self
            .viewer_transport()
            .map_or(0.0, |transport| transport.position.max(0.0));
        let max = crate::ui::video_player::controls::seek_range(duration);
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(max as f32)
                .step(0.1)
                .default_value(position.min(max) as f32)
                .label(tr(keys::Q_AV_SEEK))
        });
        let scope = self.windows.scope;
        cx.subscribe(&slider, move |this, _, event, cx| {
            this.in_window_scope(scope, cx, |this, cx| this.on_viewer_seek_event(event, cx));
        })
        .detach();
        self.viewer.controls.seek = Some(slider);
    }

    /// Pause, keeping the item active so the controls stay and Play
    /// resumes where it stopped.
    pub(in crate::ui) fn pause_viewer_video(&mut self, cx: &mut Context<Self>) {
        if let Some(player) = self.viewer.clip.player() {
            player.pause();
        }
        cx.notify();
    }

    /// Resume where it paused (from the start once it ended).
    pub(in crate::ui) fn resume_viewer_video(&mut self, cx: &mut Context<Self>) {
        match self.viewer.clip.player() {
            Some(player) => player.play(),
            None if self.viewer.clip.gif().is_some() => {}
            None => self.stop_viewer_video(),
        }
        cx.notify();
    }

    /// The viewer Play/Pause button: playing → pause, paused → resume,
    /// never-started → begin from 0 (through `maybe_autoplay_viewer_video`).
    pub(in crate::ui) fn toggle_viewer_video(&mut self, cx: &mut Context<Self>) {
        let playing = self.viewer_video_playing();
        if self.viewer.clip.video().is_none() {
            self.maybe_autoplay_viewer_video(cx);
            return;
        }
        if playing {
            self.pause_viewer_video(cx);
        } else {
            self.resume_viewer_video(cx);
        }
    }

    /// Media keys and the OS Now Playing widget for the viewer's video.
    /// The audio player owns the session while a track is active.
    pub(super) fn drive_viewer_media_session(&mut self, cx: &mut Context<Self>) {
        use quill::viewer_extras::{ViewerMediaAction, viewer_media_action, viewer_now_playing};
        if self.active_playback_id().is_some() {
            return;
        }
        let Some(item) = self.viewer.state.current().cloned() else {
            return;
        };
        if item.kind != MediaViewerKind::Video {
            return;
        }
        let Some(transport) = self.viewer_transport() else {
            return;
        };
        let (playing, duration) = (transport.is_playing(), transport.total());
        for command in quill::media_session::take_commands() {
            match viewer_media_action(command, playing, duration) {
                Some(ViewerMediaAction::Toggle) => self.toggle_viewer_video(cx),
                Some(ViewerMediaAction::Stop) => {
                    self.stop_viewer_video();
                    quill::media_session::publish(None);
                    cx.notify();
                    return;
                }
                Some(ViewerMediaAction::SeekTo(secs)) => self.seek_viewer_to(secs, cx),
                None => {}
            }
        }
        let Some(transport) = self.viewer_transport() else {
            return;
        };
        let (sender, chat) = self.viewer_sender_line(&item).map_or_else(
            || (String::new(), String::new()),
            |(name, _)| {
                let chat = self
                    .session()
                    .and_then(|s| s.chats.get(&item.chat_id.0))
                    .map(|chat| chat.title.clone())
                    .unwrap_or_default();
                (name, chat)
            },
        );
        let info = viewer_now_playing(
            &sender,
            &chat,
            transport.total(),
            transport.position,
            transport.is_playing(),
            self.players.speed,
        );
        quill::media_session::publish(Some(&info));
    }

    /// Full stop: drop the player and clear all viewer-video state.
    /// Called on viewer close/step and when any other player starts.
    pub(in crate::ui) fn stop_viewer_video(&mut self) {
        let was_playing = self.viewer.clip.player().is_some();
        if let Some(stream) = self.viewer.clip.stream()
            && !stream.buffer.is_completed()
        {
            let file_id = stream.buffer.file_id();
            stream.buffer.cancel();
            if let Some(live) = self.live.as_mut() {
                let _ = live.driver.cancel_download(file_id);
            }
        }
        self.viewer.clip.stop();
        if was_playing && self.active_playback_id().is_none() {
            // The media-session tick that did this ends with the clip.
            quill::media_session::publish(None);
        }
        self.drop_viewer_play_intent_here();
        // The player is gone, so a boost has nothing to restore.
        let _ = self.viewer.controls.clear_clip();
    }
}

/// What the viewer says when a clip can't play (TGX distinguishes an
/// unsupported format from other failures): the format or the damage when
/// the decoder named it.
pub(super) fn viewer_error_message(
    item: &MediaViewerItem,
    error: &crate::ui::video_player::PlayerError,
) -> String {
    use crate::ui::video_player::ErrorKind;
    use quill::video_decode::{FailureCause, failure_cause};
    let (noun, noun_gen) = if item.loops() {
        (keys::Q_AV_NOUN_ANIMATION, keys::Q_AV_NOUN_ANIMATION_GEN)
    } else {
        (keys::Q_AV_NOUN_VIDEO, keys::Q_AV_NOUN_VIDEO_GEN)
    };
    match error.kind {
        ErrorKind::Download => error.detail.clone(),
        ErrorKind::Unsupported => {
            tr_with(keys::Q_AV_FORMAT_NOT_SUPPORTED, &[("noun", tr(noun_gen))])
        }
        ErrorKind::Open | ErrorKind::Decode => match failure_cause(&error.detail) {
            FailureCause::Format(codec) => {
                tr_with(keys::Q_AV_CODEC_NOT_SUPPORTED, &[("codec", &codec)])
            }
            FailureCause::Damaged => tr(keys::Q_AV_FILE_DAMAGED).into(),
            FailureCause::Other => tr_with(keys::Q_AV_COULDNT_PLAY_THIS, &[("noun", tr(noun))]),
        },
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "one_shot_tests.rs"]
mod one_shot_tests;
