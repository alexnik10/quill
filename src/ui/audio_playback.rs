//! shared audio/voice player.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::demo::{demo_file_json, demo_media_allowlist, demo_thumb_png_path};
use super::play_intent::PlayTarget;
use super::playback_state::{
    ActiveTrack, ChatMessage, PlaybackTick, Scrub, SeekHover, SeekSite, Track,
};
use super::players_state::BuildsWatch;
use super::playlist_source::PlaylistSource;
use super::*;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, FileId, MessageId};

/// How often the progress tick runs while a track plays.
const PLAYBACK_TICK: Duration = Duration::from_millis(250);

#[cfg(test)]
thread_local! {
    /// Passes of the progress tick on this thread, for tests.
    pub(super) static TICK_PASSES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Runs once right after a pass drained the media commands, for tests:
    /// stands in for the poke of a key pushed at that moment.
    #[cfg(test)]
    pub(super) static AFTER_DRAIN: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::state::Session;
use quill::telegram::client::copy_and_parse;
use quill::voice::{self, format_voice_duration};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

static AUDIO_BUILT: quill::wake::Signal = quill::wake::Signal::new();

pub(super) fn apply_ready_audio(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let cover_path = demo_thumb_png_path();
    let track_path = demo_media_allowlist()
        .join("demo-voice.ogg")
        .to_string_lossy()
        .into_owned();
    let cover = demo_file_json(101, &cover_path, true);
    let track = demo_file_json(102, &track_path, true);
    let pending = demo_file_json(103, "", false);
    let playing = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":801,"chat_id":11,"is_outgoing":false,"content":{{"@type":"messageAudio","audio":{{"@type":"audio","duration":214,"title":"Night Drive","performer":"Ada Lovelace","file_name":"night.mp3","mime_type":"audio/mpeg","album_cover_minithumbnail":null,"album_cover_thumbnail":{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":90,"height":90,"file":{cover}}},"external_album_covers":[],"audio":{track}}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}}}}}"#
    );
    let waiting = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":802,"chat_id":11,"is_outgoing":true,"content":{{"@type":"messageAudio","audio":{{"@type":"audio","duration":45,"title":"Untitled","performer":"","file_name":"pending.mp3","mime_type":"audio/mpeg","album_cover_minithumbnail":null,"album_cover_thumbnail":null,"external_album_covers":[],"audio":{pending}}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}}}}}"#
    );
    let drop_seed = r#"{"@type":"updateDeleteMessages","chat_id":11,"message_ids":[101,102,103],"is_permanent":true,"from_cache":false}"#;
    for json in [playing, waiting, drop_seed.to_string()] {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

pub(super) fn apply_ready_voice(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let path = demo_media_allowlist()
        .join("demo-voice.ogg")
        .to_string_lossy()
        .into_owned();
    let wave = voice::waveform_base64(&[4, 16, 28, 12, 8, 20, 6, 18, 10, 24, 8, 14]);
    let incoming_file = demo_file_json(81, &path, true);
    let outgoing_file = demo_file_json(82, &path, true);
    let wave_json = serde_json::to_string(&wave).unwrap_or_else(|_| "\"\"".into());
    // MED2: the incoming note carries a real transcript so the demo
    // shows the transcription row.
    let incoming = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":90,"chat_id":11,"is_outgoing":false,"content":{{"@type":"messageVoiceNote","voice_note":{{"@type":"voiceNote","duration":12,"waveform":{wave_json},"mime_type":"audio/ogg","speech_recognition_result":{{"@type":"speechRecognitionResultText","text":"don't forget the milk"}},"voice":{incoming_file}}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"is_listened":false}}}}}}"#
    );
    let outgoing = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":91,"chat_id":11,"is_outgoing":true,"content":{{"@type":"messageVoiceNote","voice_note":{{"@type":"voiceNote","duration":3,"waveform":{wave_json},"mime_type":"audio/ogg","speech_recognition_result":null,"voice":{outgoing_file}}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"is_listened":true}}}}}}"#
    );
    let drop_seed = r#"{"@type":"updateDeleteMessages","chat_id":11,"message_ids":[101,102,103],"is_permanent":true,"from_cache":false}"#;
    for json in [incoming, outgoing, drop_seed.to_string()] {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

impl QuillApp {
    pub(super) fn kill_shared_player(&mut self) {
        self.players.audio.stop();
    }

    /// Stop the voice note, if one is the active track. Nothing else is
    /// touched: a music file that is active stays so.
    pub(super) fn stop_voice_playback(&mut self) {
        let Some(message) = self.playback.active.voice() else {
            return;
        };
        self.kill_shared_player();
        // Save the position before the track goes: it reads the active one.
        self.remember_active_position();
        self.playback.active.take_voice();
        self.drop_play_intent_for_message(message);
    }

    /// Stop the music file, if one is the active track.
    pub(super) fn stop_audio_playback(&mut self) {
        let Some(message) = self.playback.active.audio() else {
            return;
        };
        self.kill_shared_player();
        self.remember_active_position();
        self.playback.active.take_audio();
        self.drop_play_intent_for_message(message);
    }

    /// The active track is ending: its position is kept (the remembered
    /// per-message position in `playback.positions` lets a stopped row show
    /// where it got to), and the bars' own sliders go with it. The track's
    /// seek slider, scrub, hover, length, chat and bar text are the track's
    /// own and go when it is dropped; with its chat goes the claim that
    /// keeps that chat's history whole (`sync_history_holds`).
    fn remember_active_position(&mut self) {
        if let (Some(key), Some(position)) =
            (self.active_playback_key(), self.active_position_secs())
        {
            self.playback.positions.insert(key, position);
        }
        quill::wake::CHROME.poke();
        self.playback.player.sliders.clear();
    }

    /// Message id of the active (playing or paused) track, if any.
    pub(super) fn active_playback_id(&self) -> Option<MessageId> {
        self.playback.active.id()
    }

    /// The active track with its chat, the key of its remembered position.
    pub(super) fn active_playback_key(&self) -> Option<ChatMessage> {
        Some(ChatMessage::new(
            self.playback.active.chat()?,
            self.active_playback_id()?,
        ))
    }

    /// Kind of the active track, for status notes.
    pub(super) fn active_playback_kind(&self) -> PlaybackKind {
        if self.playback.active.voice().is_some() {
            PlaybackKind::Voice
        } else {
            PlaybackKind::Audio
        }
    }

    /// Make the given row the active track and start its sound at
    /// `offset_secs`: builds the seek slider entity and starts the progress
    /// tick. The row becomes active even when the sound can't start; the
    /// engine then reports `Failed` and the UI shows exactly that. Returns
    /// whether the sound is on its way.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_track_playback(
        &mut self,
        kind: PlaybackKind,
        chat_id: ChatId,
        message_id: MessageId,
        duration_secs: f64,
        offset_secs: f64,
        path: &std::path::Path,
        source: PlaylistSource,
        cx: &mut Context<Self>,
    ) -> bool {
        self.stop_voice_playback();
        self.stop_audio_playback();
        self.stop_viewer_video();
        self.sound_starts(cx);
        // The sound was replaced, so a recording preview is over.
        let _ = self.recording.take_preview();
        self.viewer.clip.clear_error();
        let playing = self.start_player(path, offset_secs, duration_secs, cx);
        quill::wake::CHROME.poke();
        let slider = cx.new(|_| {
            SliderState::new()
                .label(tr(keys::Q_AV_PLAYBACK_POSITION))
                .min(0.0)
                .max(duration_secs.max(0.1) as f32)
                .step(0.1)
                .default_value(offset_secs.clamp(0.0, duration_secs.max(0.0)) as f32)
        });
        cx.subscribe(&slider, |this, entity, event: &SliderEvent, cx| {
            // A slider the element still holds from before the track
            // changed (a drag in progress) is not this track's.
            if this.playback.seek_slider() == Some(&entity) {
                this.on_seek_event(event, cx);
            }
        })
        .detach();
        // The track and all that is about it arrive as one value.
        let meta = self.track_meta_for(chat_id, message_id, kind);
        let track = Track {
            id: message_id,
            chat: Some(chat_id),
            source,
            meta: Some(meta),
            length: Some(duration_secs.max(0.0)),
            slider: Some(slider),
            scrub: Scrub::Idle,
            hover: None,
        };
        self.playback.active = match kind {
            PlaybackKind::Voice => ActiveTrack::Voice(track),
            PlaybackKind::Audio => ActiveTrack::Audio(track),
        };
        self.note_track_started(cx);
        self.spawn_playback_tick(cx);
        playing
    }

    /// Start the in-process player on `path` at `offset_secs` with the
    /// current volume and speed. Returns true when the sound is on its way;
    /// on false the engine is `Failed` and `audio.error()` says why. A file
    /// that turns out unreadable says so when its build lands. The screenshot
    /// demos have no audio device and use the engine's explicit simulation,
    /// which keeps the app's time (the test clock in tests).
    pub(super) fn start_player(
        &mut self,
        path: &std::path::Path,
        offset_secs: f64,
        duration_secs: f64,
        cx: &mut Context<Self>,
    ) -> bool {
        let simulation = self
            .demo_session
            .is_some()
            .then(|| super::audio::Simulation {
                fail: std::env::var_os("QUILL_DEMO_AUDIO_FAIL").is_some(),
                stall: std::env::var_os("QUILL_DEMO_AUDIO_STALL").is_some(),
            });
        if simulation.is_none() {
            self.watch_audio_builds(cx);
        }
        self.players.audio.set_simulation(simulation);
        let executor = cx.background_executor().clone();
        self.players.audio.set_sim_time(move || executor.now());
        match self.players.audio.start(
            path,
            offset_secs,
            self.players.volume(),
            self.players.speed,
            duration_secs,
        ) {
            Ok(()) => true,
            // The engine keeps the reason (`audio.error()`).
            Err(_) => false,
        }
    }

    fn watch_audio_builds(&mut self, cx: &mut Context<Self>) {
        if self.players.builds.is_watching() {
            return;
        }
        self.players.audio.set_on_built(|| AUDIO_BUILT.poke());
        let mut seen = AUDIO_BUILT.epoch();
        // screen-scope: the player is the app's; its builds land for whichever account is on screen.
        let task = Self::spawn_app(cx, async move |this, cx| {
            loop {
                AUDIO_BUILT.wait_since(seen).await;
                seen = AUDIO_BUILT.epoch();
                let landed = this.update(cx, |this, cx| this.land_audio_build(cx));
                if landed.is_err() {
                    break;
                }
            }
        });
        self.players.builds = BuildsWatch::Watching { _task: task };
    }

    fn land_audio_build(&mut self, cx: &mut Context<Self>) {
        self.players.audio.settle();
        if !self.players.audio.take_start_failed() {
            self.notify_playback_position(cx);
            return;
        }
        let note = if self.recording.take_preview().is_some() {
            keys::Q_MISC_COULDNT_PLAY_THE_RECORDING
        } else {
            match self.active_playback_kind() {
                PlaybackKind::Voice => keys::Q_AV_VOICE_NOTE_CANT_BE_PLAYED,
                PlaybackKind::Audio => keys::Q_AV_AUDIO_CANT_BE_PLAYED,
            }
        };
        self.set_note(StatusNote::error(tr(note)));
        cx.notify();
    }

    /// Pause the active track: hold the sound, keep the row active so the
    /// seek bar stays interactive and Play resumes from here.
    pub(super) fn pause_active_playback(&mut self) {
        self.players.audio.pause();
        if let (Some(key), Some(position)) =
            (self.active_playback_key(), self.active_position_secs())
        {
            self.playback.positions.insert(key, position);
        }
        quill::wake::CHROME.poke();
    }

    /// Resume the active track from where the sound is. A failure leaves the
    /// engine in the state it reports (still paused, or failed), with the
    /// reason in `audio.error()`.
    pub(super) fn resume_active_playback(&mut self, cx: &mut Context<Self>) {
        let Some(position) = self.active_position_secs() else {
            self.stop_voice_playback();
            self.stop_audio_playback();
            return;
        };
        self.sound_starts(cx);
        // A failure is kept by the engine (`audio.error()`).
        let _ = self.players.audio.resume(position);
        // The progress tick sleeps while the track is paused.
        quill::wake::CHROME.poke();
    }

    /// `SliderEvent` sink for the active row's seek slider.
    pub(super) fn on_seek_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        match event {
            SliderEvent::Change(value) => {
                // Drag (or track click) in progress: show the preview in the
                // time label, but don't touch the player until Release.
                if let Some(track) = self.playback.active.track_mut() {
                    track.scrub = Scrub::Dragging(f64::from(value.end()));
                }
                cx.notify();
            }
            SliderEvent::Release(value) => {
                if let Some(track) = self.playback.active.track_mut() {
                    track.scrub = Scrub::Idle;
                    // A drag released off the scrubber gets no leave event;
                    // the next move over it sets the hover again.
                    track.hover = None;
                }
                self.seek_active_to(f64::from(value.end()), cx);
            }
        }
    }

    /// Apply a finished seek: clamp it and move the sound. Seeking while
    /// not playing just moves the held position; the sound catches up on
    /// resume.
    pub(super) fn seek_active_to(&mut self, secs: f64, cx: &mut Context<Self>) {
        let Some(duration) = self.playback.track_duration() else {
            return;
        };
        let offset = secs.clamp(0.0, duration.max(0.0));
        let was_playing = self.is_playing();
        if let Some(key) = self.active_playback_key() {
            self.playback.positions.insert(key, offset);
        }
        // A failure is kept by the engine (`audio.error()`).
        let _ = self.players.audio.seek(offset, was_playing);
        quill::wake::CHROME.poke();
        if was_playing {
            self.set_note(StatusNote::silent(format!(
                "{} — seek {}",
                match self.active_playback_kind() {
                    PlaybackKind::Voice => tr(keys::Q_AV_PLAYING_VOICE_NOTE),
                    PlaybackKind::Audio => tr(keys::Q_AV_PLAYING_AUDIO),
                },
                format_voice_duration(offset as i32)
            )));
        }
        cx.notify();
    }

    /// Progress tick while a track is active: every 250 ms while it plays,
    /// so the seek bar follows the sound and the track ends when the sound
    /// ran out. A paused track waits for `wake::CHROME` alone: a media key
    /// (`media_session`), a change to the chat list that may move Previous
    /// or Next, or a resume or seek.
    pub(super) fn spawn_playback_tick(&mut self, cx: &mut Context<Self>) {
        if self.playback.tick.is_running() {
            // A new track on a paused tick: it plays now.
            quill::wake::CHROME.poke();
            return;
        }
        // window-scope: the track is the screen's; the bar it moves is redrawn in every window.
        let task = self.spawn_screen(cx, async move |this, cx| {
            let mut wait = Some(PLAYBACK_TICK);
            let mut seen = quill::wake::CHROME.epoch();
            loop {
                match wait {
                    Some(wait) => {
                        super::wake_wait::sleep_or_wake(
                            cx.background_executor(),
                            &quill::wake::CHROME,
                            seen,
                            wait,
                        )
                        .await
                    }
                    None => {
                        let _ = quill::wake::CHROME.wait_since(seen).await;
                    }
                }
                // Read before the pass drains the media commands, so a key
                // pushed after the drain still ends the next wait.
                seen = quill::wake::CHROME.epoch();
                let next = this
                    .update(cx, |this, cx| {
                        #[cfg(test)]
                        TICK_PASSES.with(|passes| passes.set(passes.get() + 1));
                        let active = this.active_playback_id().is_some();
                        if !active {
                            quill::media_session::publish(None);
                            return None;
                        }
                        // Media keys and the OS Now Playing widget.
                        this.drain_media_commands(cx);
                        #[cfg(test)]
                        if let Some(hook) = AFTER_DRAIN.with(|hook| hook.borrow_mut().take()) {
                            hook();
                        }
                        if this.active_playback_id().is_none() {
                            quill::media_session::publish(None);
                            return None;
                        }
                        // The sound is the authority on where the track
                        // ends (its real length can differ from TDLib's
                        // rounded duration).
                        this.players.audio.settle();
                        let finished = this.players.audio.is_ended();
                        if finished && !this.playback.scrub().is_dragging() {
                            // Capture the id first: the stops below save the
                            // (now end-of-track) position via remember_active_position,
                            // then reset to 0.0 so replay-after-finish starts at the top.
                            let finished_id = this.active_playback_key();
                            // What the playlist continues with (voice note
                            // chain, next song, repeat) is decided while
                            // the finished track is still the active one.
                            let next = this.next_after_finish();
                            this.stop_voice_playback();
                            this.stop_audio_playback();
                            if let Some(id) = finished_id {
                                this.playback.positions.insert(id, 0.0);
                            }
                            this.set_note(StatusNote::silent(tr(keys::Q_AV_PLAYBACK_FINISHED)));
                            if let Some((chat, id, source)) = next {
                                this.play_from(chat, id, source, cx);
                            }
                        }
                        this.publish_now_playing();
                        // A paused track shows the same every tick: only
                        // the media keys need the tick then, not a redraw.
                        // Unless its chat gains or loses a song: a message
                        // in a chat not on screen redraws only the chat
                        // list, so the tick watches Previous / Next too.
                        let shown = this.track_shown(this.playlist_can_move());
                        let moved = this.playback.tick.note_shown(shown);
                        if finished {
                            cx.notify();
                        } else if moved {
                            this.notify_playback_position(cx);
                        }
                        Some((!this.held_paused()).then_some(PLAYBACK_TICK))
                    })
                    .ok()
                    .flatten();
                let Some(next) = next else {
                    break;
                };
                wait = next;
            }
            let _ = this.update(cx, |this, _| {
                this.playback.tick = PlaybackTick::Idle;
            });
        });
        self.playback.tick = PlaybackTick::Running {
            shown: None,
            _task: task,
        };
    }

    /// The position moved: redraw the seek bars, the player bar and the
    /// Touch Bar scrubber, not the whole app.
    fn notify_playback_position(&self, cx: &mut Context<Self>) {
        self.notify_conversations(cx);
        #[cfg(target_os = "macos")]
        super::touch_bar::request_sync(cx);
    }

    /// Push the sound's position into the seek slider entity so the thumb
    /// follows it. Called at the top of `render` (the tick has no
    /// `&mut Window`, which `SliderState::set_value` needs). Skipped while
    /// scrubbing so the user's drag is never fought.
    pub(super) fn sync_seek_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.playback.scrub().is_dragging() {
            return;
        }
        if let (Some(slider), Some(position)) =
            (self.playback.seek_slider(), self.active_position_secs())
        {
            let value = position as f32;
            // `set_value` calls `cx.notify()` unconditionally — only push when
            // the value actually changed, otherwise this render-triggered sync
            // loops at frame rate instead of the tick cadence.
            let changed = slider.read(cx).value() != SliderValue::Single(value);
            if changed {
                slider.update(cx, |state, cx| {
                    state.set_value(value, window, cx);
                });
            }
            // The player bar's own sliders, one per window, follow the
            // same position.
            for bar in self.playback.player.sliders.values() {
                if bar.read(cx).value() != SliderValue::Single(value) {
                    bar.update(cx, |state, cx| {
                        state.set_value(value, window, cx);
                    });
                }
            }
        }
    }

    /// Where the pointer is over `site`'s scrubber (`None`: it left).
    /// Redraws only when that changes.
    pub(super) fn set_seek_hover(
        &mut self,
        site: SeekSite,
        at: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let next = match at {
            Some(at) => Some(SeekHover { site, at }),
            // A late leave from one control never clears the other's hover.
            None => self
                .playback
                .seek_hover()
                .filter(|hover| hover.site != site),
        };
        // Only the active track has a seek control to be over.
        if let Some(track) = self.playback.active.track_mut()
            && next != track.hover
        {
            track.hover = next;
            cx.notify();
        }
    }

    /// The scrubber hover handler for `site`.
    pub(super) fn seek_hover_handler(
        site: SeekSite,
        cx: &Context<Self>,
    ) -> super::message_media::HoverHandler {
        let app = cx.weak_entity();
        std::rc::Rc::new(move |at, _, cx| {
            let _ = app.update(cx, |this, cx| this.set_seek_hover(site, at, cx));
        })
    }

    /// View model for one audio/voice row's seek bar.
    pub(super) fn seek_bar_view(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        duration_secs: f64,
    ) -> SeekBarView {
        // Playback continues across chats, and message ids repeat between
        // them: a row is the active one only in the track's own chat.
        let active = self.active_playback_id() == Some(message_id)
            && self
                .playback
                .active
                .chat()
                .is_none_or(|chat| chat == chat_id);
        if active {
            let display = self
                .playback
                .scrub()
                .preview()
                .or_else(|| self.active_position_secs());
            SeekBarView {
                slider: self.playback.seek_slider().cloned(),
                display_secs: display.unwrap_or(0.0),
                duration_secs,
                is_playing: self.is_playing(),
                // Speed, mute and the engine's error show on the active row.
                speed: self.players.speed,
                muted: self.players.volume.is_muted(),
                error: self.players.audio.error().map(audio_error_text),
                hover: self
                    .playback
                    .seek_hover()
                    .filter(|hover| hover.site == SeekSite::Row)
                    .map(|hover| hover.at),
                dragging: self.playback.scrub().is_dragging(),
            }
        } else {
            SeekBarView {
                slider: None,
                display_secs: self
                    .playback
                    .positions
                    .get(&ChatMessage::new(chat_id, message_id))
                    .copied()
                    .unwrap_or(0.0),
                duration_secs,
                is_playing: false,
                speed: self.players.speed,
                muted: false,
                error: None,
                hover: None,
                dragging: false,
            }
        }
    }

    pub(super) fn toggle_voice_playback(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        file_id: FileId,
        listened: bool,
        duration_secs: f64,
        cx: &mut Context<Self>,
    ) {
        let source = self.playlist_source_in_view(chat_id, message_id);
        self.voice_playback_from(
            source,
            chat_id,
            message_id,
            file_id,
            listened,
            duration_secs,
            cx,
        );
    }

    /// [`Self::toggle_voice_playback`] as a step of, or a press in, the list
    /// `source`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn voice_playback_from(
        &mut self,
        source: PlaylistSource,
        chat_id: ChatId,
        message_id: MessageId,
        file_id: FileId,
        listened: bool,
        duration_secs: f64,
        cx: &mut Context<Self>,
    ) {
        if self.playback.active.voice() == Some(message_id)
            && self
                .playback
                .active
                .chat()
                .is_none_or(|chat| chat == chat_id)
        {
            // Active row: pause ↔ resume (the row stays active so the seek
            // bar keeps working and Play resumes from the frozen position).
            if self.is_playing() {
                self.pause_active_playback();
                self.set_note(StatusNote::silent(tr(keys::Q_AV_VOICE_NOTE_PAUSED)));
            } else {
                self.resume_active_playback(cx);
                self.set_note(if self.is_playing() {
                    StatusNote::silent(tr(keys::Q_AV_PLAYING_VOICE_NOTE))
                } else {
                    StatusNote::error(tr(keys::Q_AV_VOICE_NOTE_CANT_BE_PLAYED))
                });
            }
            cx.notify();
            return;
        }
        let path = self.session().and_then(|session| {
            session
                .media
                .files
                .get(&file_id.0)
                .and_then(|file| file.usable_path())
                .map(str::to_string)
        });
        let Some(path) = path else {
            let target = PlayTarget::Voice {
                chat: chat_id,
                message: message_id,
                listened,
                duration: duration_secs,
                source,
            };
            self.play_when_ready(file_id, target, cx);
            return;
        };
        self.playback.intent = None;
        let roots = self.media_display_roots();
        let Some(safe) = sandboxed_display_path(&path, &roots) else {
            self.set_note(StatusNote::silent(tr(keys::Q_AV_VOICE_FILE_IS_OUTSIDE_THE)));
            cx.notify();
            return;
        };
        let offset = self
            .playback
            .positions
            .get(&ChatMessage::new(chat_id, message_id))
            .copied()
            .unwrap_or(0.0);
        let playing = self.begin_track_playback(
            PlaybackKind::Voice,
            chat_id,
            message_id,
            duration_secs,
            offset,
            &safe,
            source,
            cx,
        );
        if !listened {
            self.mark_voice_opened(chat_id, message_id);
        }
        self.set_note(if playing {
            StatusNote::silent(tr(keys::Q_AV_PLAYING_VOICE_NOTE))
        } else {
            StatusNote::error(tr(keys::Q_AV_VOICE_NOTE_CANT_BE_PLAYED))
        });
        cx.notify();
    }

    pub(super) fn toggle_audio_playback(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        file_id: FileId,
        duration_secs: f64,
        cx: &mut Context<Self>,
    ) {
        let source = self.playlist_source_in_view(chat_id, message_id);
        self.audio_playback_from(source, chat_id, message_id, file_id, duration_secs, cx);
    }

    /// [`Self::toggle_audio_playback`] as a step of, or a press in, the list
    /// `source`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn audio_playback_from(
        &mut self,
        source: PlaylistSource,
        chat_id: ChatId,
        message_id: MessageId,
        file_id: FileId,
        duration_secs: f64,
        cx: &mut Context<Self>,
    ) {
        // A saved track (negative id) is the same row from any chat's
        // profile; a message's row is active only in its own chat.
        if self.playback.active.audio() == Some(message_id)
            && (message_id.0 < 0
                || self
                    .playback
                    .active
                    .chat()
                    .is_none_or(|chat| chat == chat_id))
        {
            // Active row: pause ↔ resume (see voice toggle).
            if self.is_playing() {
                self.pause_active_playback();
                self.set_note(StatusNote::silent(tr(keys::Q_AV_AUDIO_PAUSED)));
            } else {
                self.resume_active_playback(cx);
                self.set_note(if self.is_playing() {
                    StatusNote::silent(tr(keys::Q_AV_PLAYING_AUDIO))
                } else {
                    StatusNote::error(tr(keys::Q_AV_AUDIO_CANT_BE_PLAYED))
                });
            }
            cx.notify();
            return;
        }
        let path = self.session().and_then(|session| {
            session
                .media
                .files
                .get(&file_id.0)
                .and_then(|file| file.usable_path())
                .map(str::to_string)
        });
        let Some(path) = path else {
            let target = PlayTarget::Audio {
                chat: chat_id,
                message: message_id,
                duration: duration_secs,
                source,
            };
            self.play_when_ready(file_id, target, cx);
            return;
        };
        self.playback.intent = None;
        let roots = self.media_display_roots();
        let Some(safe) = sandboxed_display_path(&path, &roots) else {
            self.set_note(StatusNote::silent(tr(keys::Q_AV_AUDIO_FILE_IS_OUTSIDE_THE)));
            cx.notify();
            return;
        };
        self.stop_animation_playback();
        let offset = self
            .playback
            .positions
            .get(&ChatMessage::new(chat_id, message_id))
            .copied()
            .unwrap_or(0.0);
        let playing = self.begin_track_playback(
            PlaybackKind::Audio,
            chat_id,
            message_id,
            duration_secs,
            offset,
            &safe,
            source,
            cx,
        );
        self.set_note(if playing {
            StatusNote::silent(tr(keys::Q_AV_PLAYING_AUDIO))
        } else {
            StatusNote::error(tr(keys::Q_AV_AUDIO_CANT_BE_PLAYED))
        });
        cx.notify();
    }

    pub(super) fn mark_voice_opened(&mut self, chat_id: ChatId, message_id: MessageId) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.open_voice_content(chat_id, message_id);
            return;
        }
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        let dyn_sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
        let json = format!(
            r#"{{"@type":"updateMessageContentOpened","chat_id":{},"message_id":{}}}"#,
            chat_id.0, message_id.0
        );
        if let Some(owned) = copy_and_parse(&json, &self.demo_ui.seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "audio_playback_tests.rs"]
mod tests;

/// What the row says for an engine error (sentence case, localized).
fn audio_error_text(error: super::audio::AudioError) -> String {
    use super::audio::AudioError;
    match error {
        AudioError::Open => tr(keys::Q_AV_COULDNT_OPEN_THE_AUDIO_FILE),
        AudioError::Unsupported => tr(keys::Q_AV_THIS_AUDIO_FORMAT_CANT_BE_PLAYED),
        AudioError::NoOutput => tr(keys::Q_AV_NO_AUDIO_OUTPUT_DEVICE),
        AudioError::DeviceStalled => tr(keys::Q_AV_THE_AUDIO_DEVICE_ISNT_RESPONDING),
    }
    .to_string()
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "audio_playback_tick_tests.rs"]
mod tick_tests;
