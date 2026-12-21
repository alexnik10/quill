//! MED1: viewer seek, keyboard, full screen, speed and volume, media
//! preferences, the media-session tick, and zoom/pan.

use super::*;
use crate::ui::status_note::StatusNote;
use crate::ui::video_player::controls::SliderDrag;
use quill::clock::Instant;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// MED1: `SliderEvent` sink for the viewer video seek slider. Drag
    /// previews the position; release seeks the clock and restarts the sound
    /// at the new offset (the history-row `on_seek_event` pattern).
    pub(in crate::ui) fn on_viewer_seek_event(
        &mut self,
        event: &SliderEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            SliderEvent::Change(value) => {
                let secs = f64::from(value.end());
                self.viewer.controls.drag = SliderDrag::Seek(secs);
                if let Some(total) = self
                    .viewer_transport()
                    .map(|t| t.total())
                    .filter(|t| *t > 0.0)
                {
                    self.update_viewer_seek_preview(
                        PreviewInteraction::Scrub,
                        secs,
                        total,
                        2.0,
                        cx,
                    );
                }
                self.notify_viewer_panel(cx);
            }
            SliderEvent::Release(value) => {
                self.viewer.controls.drag = SliderDrag::None;
                if let Some(frac) = self.viewer.controls.hover {
                    if let Some(total) = self
                        .viewer_transport()
                        .map(|t| t.total())
                        .filter(|t| *t > 0.0)
                    {
                        self.update_viewer_seek_preview(
                            PreviewInteraction::Hover,
                            f64::from(frac.clamp(0.0, 1.0)) * total,
                            total,
                            2.0,
                            cx,
                        );
                    }
                } else {
                    self.hide_viewer_seek_preview();
                }
                self.viewer_note_activity(cx);
                self.seek_viewer_to(f64::from(value.end()), cx);
            }
        }
    }

    /// MED1: apply a finished viewer seek (paused or playing; the player
    /// keeps its sound in step).
    pub(in crate::ui) fn seek_viewer_to(&mut self, secs: f64, cx: &mut Context<Self>) {
        let Some(player) = self.viewer.clip.player() else {
            return;
        };
        player.seek(secs);
        cx.notify();
    }

    /// `J` / `L` and the full-screen arrows: seek `delta_secs` from the
    /// playhead, inside the clip.
    pub(in crate::ui) fn seek_viewer_by(&mut self, delta_secs: f64, cx: &mut Context<Self>) {
        let Some(transport) = self.viewer_transport() else {
            return;
        };
        let target = seek_target_secs(transport.position, transport.total(), delta_secs);
        self.seek_viewer_to(target, cx);
    }

    /// Full-screen digits: jump to `fraction` of the clip.
    fn seek_viewer_to_fraction(&mut self, fraction: f64, cx: &mut Context<Self>) {
        if let Some(transport) = self.viewer_transport() {
            let target = transport.total() * fraction.clamp(0.0, 1.0);
            self.seek_viewer_to(target, cx);
        }
    }

    /// A viewer playback key (see `quill::media_viewer::viewer_key_action`).
    /// `true` when the key was consumed.
    pub(in crate::ui) fn handle_viewer_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(kind) = self.viewer.state.current().map(|item| item.kind) else {
            return false;
        };
        let modifiers = &keystroke.modifiers;
        let mods = ViewerKeyMods {
            primary: if cfg!(target_os = "macos") {
                modifiers.platform
            } else {
                modifiers.control
            },
            alt: modifiers.alt,
            shift: modifiers.shift,
        };
        let paused = self
            .viewer_transport()
            .is_some_and(|transport| !transport.is_playing());
        let Some(action) = viewer_key_action(
            &keystroke.key,
            mods,
            kind,
            self.viewer.extra.video_fullscreen.is_on(),
            paused,
        ) else {
            return false;
        };
        self.viewer_note_activity(cx);
        match action {
            ViewerKeyAction::TogglePlayback => self.toggle_viewer_video(cx),
            ViewerKeyAction::HoldSpace => self.viewer_space_down(window, cx),
            ViewerKeyAction::StepFrame(forward) => {
                if let Some(player) = self.viewer.clip.player() {
                    player.step_frame(forward);
                }
                cx.notify();
            }
            ViewerKeyAction::SeekBy(secs) => self.seek_viewer_by(secs, cx),
            ViewerKeyAction::SeekToFraction(fraction) => self.seek_viewer_to_fraction(fraction, cx),
            ViewerKeyAction::ToggleFullscreen => self.viewer_toggle_fullscreen(window, cx),
            ViewerKeyAction::ResetZoom => self.viewer_toggle_natural_zoom(cx),
        }
        true
    }

    /// Video full screen (tdesktop `playbackToggleFullScreen`): the window
    /// goes full screen, the arrows seek instead of paging, Escape leaves.
    pub(in crate::ui) fn viewer_toggle_fullscreen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.viewer.extra.video_fullscreen.is_on() {
            self.viewer_leave_video_fullscreen();
        } else if !quill::agent::ui_driver::guard::refuse_hard_if_injecting(
            quill::agent::ui_driver::guard::HardSurface::Window,
        ) {
            let (mode, toggle) = self
                .viewer
                .extra
                .video_fullscreen
                .enter(window.is_fullscreen());
            if toggle {
                window.toggle_fullscreen();
            }
            self.viewer.extra.video_fullscreen = mode;
        }
        cx.notify();
    }

    /// Leave video full screen; the window returns to windowed on the next
    /// frame unless it was full screen before.
    pub(in crate::ui) fn viewer_leave_video_fullscreen(&mut self) {
        self.viewer.extra.video_fullscreen =
            self.viewer.extra.video_fullscreen.leave(Instant::now());
    }

    /// Keep video full screen and the window in step, once a frame: give
    /// the window back after the mode ended, and end the mode when the
    /// window left full screen some other way.
    pub(in crate::ui) fn viewer_follow_window_fullscreen(&mut self, window: &mut Window) {
        let (mode, toggle) = self
            .viewer
            .extra
            .video_fullscreen
            .follow_window(window.is_fullscreen(), Instant::now());
        self.viewer.extra.video_fullscreen = mode;
        if toggle {
            window.toggle_fullscreen();
        }
    }

    /// Looping clips play only while the window is active (tdesktop pauses
    /// them in the background): pause on deactivation, resume on return.
    pub(super) fn sync_viewer_window_activity(&mut self, active: bool, cx: &mut Context<Self>) {
        if !self.viewer_loops() || self.viewer.clip.player().is_none() {
            return;
        }
        let playing = self.viewer_video_playing();
        if !active && playing {
            self.viewer.clip.hold_for_window();
            self.pause_viewer_video(cx);
        } else if active && self.viewer.clip.release_window_hold() {
            self.resume_viewer_video(cx);
        }
    }

    /// Open the current clip with the system player (the fallback when
    /// in-viewer playback fails, e.g. ffmpeg is missing).
    pub(in crate::ui) fn open_viewer_clip_externally(&mut self, cx: &mut Context<Self>) {
        let path = self
            .viewer
            .state
            .current()
            .and_then(|item| self.viewer_clip_path(item));
        match path {
            Some(path) => self.open_file_guarded(path, cx),
            None => {
                self.set_note(StatusNote::silent(tr(
                    keys::Q_AV_DOWNLOAD_THE_MEDIA_FIRST_TO_2,
                )));
                cx.notify();
            }
        }
    }

    /// MED1: push the viewer clock into the seek slider so the thumb
    /// follows elapsed time. Called from the overlay render (the tick has
    /// no `&mut Window`, which `SliderState::set_value` needs). Skipped
    /// while scrubbing so the drag is never fought.
    pub(in crate::ui) fn sync_viewer_seek_slider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.viewer.controls.seek_preview().is_some() {
            return;
        }
        let Some(transport) = self.viewer_transport() else {
            return;
        };
        // Update the seek range in-place once the player reports its length.
        let total = transport.total();
        if let Some(slider) = self.viewer.controls.seek.as_ref() {
            let max = crate::ui::video_player::controls::seek_range(total) as f32;
            if crate::ui::video_player::controls::seek_range_stale(
                slider.read(cx).max_value(),
                total,
            ) {
                slider.update(cx, |state, cx| {
                    state.set_max(max, window, cx);
                });
            }
            let value = transport.position.clamp(0.0, total.max(0.0)) as f32;
            let changed = slider.read(cx).value() != SliderValue::Single(value);
            if changed {
                slider.update(cx, |state, cx| {
                    state.set_value(value, window, cx);
                });
            }
        }
    }

    /// MED1: `SliderEvent` sink for the viewer volume slider. The volume
    /// applies on release so a drag doesn't restart the sound per tick.
    pub(in crate::ui) fn on_viewer_volume_event(
        &mut self,
        event: &SliderEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            SliderEvent::Change(_) => {
                self.viewer.controls.drag = SliderDrag::Volume;
                self.notify_viewer_panel(cx);
            }
            SliderEvent::Release(value) => {
                self.viewer.controls.drag = SliderDrag::None;
                self.viewer_note_activity(cx);
                self.set_playback_volume(f64::from(value.end()) as f32 / 100.0, cx);
            }
        }
    }

    /// MED1: push `playback_volume` into the volume slider (e.g. after
    /// the mute toggle moved it). Skipped while dragging.
    pub(in crate::ui) fn sync_viewer_volume_slider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.viewer.controls.volume_dragging() {
            return;
        }
        if let Some(slider) = self.viewer.controls.volume.as_ref() {
            let value = (self.players.volume() * 100.0).round();
            let changed = slider.read(cx).value() != SliderValue::Single(value);
            if changed {
                slider.update(cx, |state, cx| {
                    state.set_value(value, window, cx);
                });
            }
        }
    }

    /// MED1: cycle playback speed through the TGX `PlaybackSpeedLayout`
    /// set (0.5x, 0.7x, 1x, 1.2x, 1.5x, 2x). Applies to the active
    /// voice/audio track and the viewer video: the clock rate moves the
    /// playhead and the sound restarts at the new tempo so audio stays in
    /// sync.
    pub(in crate::ui) fn cycle_playback_speed(&mut self, cx: &mut Context<Self>) {
        const SPEEDS: [f64; 6] = [0.5, 0.7, 1.0, 1.2, 1.5, 2.0];
        let next = SPEEDS
            .iter()
            .position(|s| (*s - self.players.speed).abs() < 0.01)
            .and_then(|i| SPEEDS.get((i + 1) % SPEEDS.len()).copied())
            .unwrap_or(1.0);
        self.set_playback_speed(next, cx);
    }

    /// Apply a playback speed from the speed dial (slider or preset) to the
    /// active track and the viewer video.
    pub(in crate::ui) fn set_playback_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        let next = quill::viewer_extras::clamp_speed(speed);
        self.players.speed = next;
        self.viewer.controls.end_speed_drag();
        // A chosen speed ends a Space hold (the rate is set below).
        let _ = self.viewer.controls.boost.cancel();
        let mut restarted = false;
        if self.playback.track_duration().is_some() {
            let was_playing = self.is_playing();
            // The tempo stretcher follows the new speed on the fly.
            self.players.audio.set_speed(next);
            restarted = was_playing;
        }
        // A round video message with sound takes the voice speed too
        // (tdesktop `voicePlaybackSpeed`); muted loops stay at 1×.
        if self.players.inline_videos.set_sound_rate(next) {
            restarted = true;
            // Its pill names the new speed, paused too.
            self.notify_conversations(cx);
        }
        // The speed is the app's: every window's viewer clip takes it.
        self.in_every_window(cx, |app, _| {
            if let Some(player) = app.viewer.clip.player().filter(|_| !app.viewer_loops()) {
                player.set_rate(next);
                restarted = true;
            }
        });
        if !restarted {
            // Nothing playing: the speed applies to the next play.
            self.set_note(StatusNote::silent(tr_with(
                keys::Q_AV_PLAYBACK_SPEED,
                &[("self_speed_label", &(Self::speed_label(next)).to_string())],
            )));
        }
        cx.notify();
    }

    /// The speed slider of the speed dial, created on first use.
    pub(in crate::ui) fn ensure_speed_slider(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Entity<SliderState> {
        if let Some(slider) = self.viewer.controls.speed.clone() {
            return slider;
        }
        let slider = cx.new(|_| {
            SliderState::new()
                .min(quill::viewer_extras::SPEED_MIN as f32)
                .max(quill::viewer_extras::SPEED_MAX as f32)
                .step(0.1)
                .default_value(self.players.speed as f32)
        });
        // The slider is this viewer's: its events act on this window's.
        let scope = self.windows.scope;
        cx.subscribe(&slider, move |this, _, event, cx| {
            this.in_window_scope(scope, cx, |this, cx| match event {
                SliderEvent::Change(value) => {
                    this.viewer.controls.drag =
                        SliderDrag::Speed(quill::viewer_extras::snap_speed(f64::from(value.end())));
                    cx.notify();
                }
                SliderEvent::Release(value) => {
                    let speed = quill::viewer_extras::snap_speed(f64::from(value.end()));
                    this.set_playback_speed(speed, cx);
                    this.viewer_note_activity(cx);
                }
            });
        })
        .detach();
        self.viewer.controls.speed = Some(slider.clone());
        slider
    }

    /// Move the speed dial's thumb to the current speed.
    fn sync_speed_slider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let speed = self.players.speed as f32;
        if let Some(slider) = self.viewer.controls.speed.as_ref() {
            slider.update(cx, |state, cx| state.set_value(speed, window, cx));
        }
    }

    /// Telegram Desktop's speed dial: `trigger`, pressed with `button`,
    /// opens a slider from 0.5x to 2.5x (sticking to the usual speeds)
    /// above the named presets (`video_player::controls::SpeedMenu`).
    /// Shared by the viewer's controller, the audio player bar and a round
    /// video message's speed pill (a right click; its click steps).
    pub(in crate::ui) fn speed_dial(
        &mut self,
        id: &'static str,
        trigger: Button,
        button: MouseButton,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slider = self.ensure_speed_slider(cx);
        let view = cx.entity_id();
        self.speed_dial_with(slider, id, trigger, button, view, cx)
    }

    /// [`Self::speed_dial`] over a `slider` made before
    /// ([`Self::ensure_speed_slider`]), for rows rendered without `&mut`;
    /// `drawn_in` draws it, and redraws as it opens or closes (Escape too).
    pub(in crate::ui) fn speed_dial_with(
        &self,
        slider: Entity<SliderState>,
        id: &'static str,
        trigger: Button,
        button: MouseButton,
        drawn_in: EntityId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::ui::video_player::controls::SpeedMenu;
        let dragging = self.viewer.controls.speed_preview().is_some();
        let current = self.players.speed;
        let shown = self.viewer.controls.speed_preview().unwrap_or(current);
        let view = cx.entity().downgrade();
        let scope = self.windows.scope;
        Popover::new((id, 1usize))
            .anchor(Anchor::BottomRight)
            .mouse_button(button)
            .on_open_change(move |_, _, cx| cx.notify(drawn_in))
            .default_open(self.viewer.controls.demo_speed_open)
            .trigger(trigger)
            .content(move |_state, window, cx| {
                // Another control (a row's speed link) may have moved the
                // speed since the thumb was last set.
                if !dragging {
                    let want = current as f32;
                    if slider.read(cx).value() != SliderValue::Single(want) {
                        slider.update(cx, |state, cx| state.set_value(want, window, cx));
                    }
                }
                let view = view.clone();
                let popover = cx.entity();
                // A pick (click or keys) acts on the window the dial is in,
                // as the slider's events do (`ensure_speed_slider`).
                SpeedMenu::new(
                    id,
                    slider.clone(),
                    shown,
                    std::rc::Rc::new(move |speed, window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.in_window_scope(scope, cx, |this, cx| {
                                this.set_playback_speed(speed, cx);
                                this.sync_speed_slider(window, cx);
                            });
                        });
                        popover.update(cx, |state, cx| state.dismiss(window, cx));
                    }),
                )
            })
            .into_any_element()
    }

    /// The player bar's speed button: the speed as text.
    pub(in crate::ui) fn speed_label_trigger(&self, id: &'static str) -> Button {
        let shown = self
            .viewer
            .controls
            .speed_preview()
            .unwrap_or(self.players.speed);
        Button::new((id, 0usize))
            .label(Self::speed_label(shown))
            .ghost()
            .text_color(gpui_kit::white())
            .tooltip(tr(keys::Q_AV_PLAYBACK_SPEED_2))
            .accessibility_label(tr(keys::Q_AV_PLAYBACK_SPEED_2))
    }

    /// MED1: short "1.5×" style label for the speed button.
    pub(in crate::ui) fn speed_label(speed: f64) -> String {
        quill::viewer_extras::speed_label(speed)
    }

    /// MED1: mute toggle — 0 volume remembers the previous level and
    /// restores it on unmute; the sound restarts at the new volume.
    pub(in crate::ui) fn toggle_playback_mute(&mut self, cx: &mut Context<Self>) {
        self.players.volume = self.players.volume.toggled();
        self.apply_playback_volume(cx);
    }

    /// MED1: set playback volume 0.0–1.0 and restart any active player so
    /// the sound picks up the new volume.
    pub(in crate::ui) fn set_playback_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.players.volume = self.players.volume.set(volume);
        self.apply_playback_volume(cx);
    }

    /// Push the volume in `players` to the engine, the stream and every
    /// window's clip player.
    fn apply_playback_volume(&mut self, cx: &mut Context<Self>) {
        self.players.audio.set_volume(self.players.volume());
        if let Some(live) = self.live.as_mut() {
            live.driver.set_stream_volume(self.players.volume());
        }
        let volume = self.players.volume();
        self.in_every_window(cx, |app, _| {
            if let Some(player) = app.viewer.clip.player().filter(|_| !app.viewer_loops()) {
                player.set_volume(volume);
            }
        });
        cx.notify();
    }

    /// MED1: update one media pref in the session and persist it
    /// (the `set_call_pref` pattern).
    pub(in crate::ui) fn set_media_pref(
        &mut self,
        update: impl FnOnce(&mut MediaPrefs),
        cx: &mut Context<Self>,
    ) {
        let mut prefs = self
            .session()
            .map(|session| session.settings.media_prefs.clone())
            .unwrap_or_default();
        update(&mut prefs);
        if let Some(live) = self.live.as_mut() {
            live.driver.session.settings.media_prefs = prefs;
            live.driver.save_media_prefs();
        } else if let Some(demo) = self.demo_session.as_mut() {
            demo.settings.media_prefs = prefs;
        }
        cx.notify();
    }

    /// MED1: effective composer grouping — the user's toggle when set,
    /// else the remembered pref (grouped when remembering is off).
    pub(in crate::ui) fn composer_group_media_effective(&self) -> bool {
        self.pending_send().group_media.unwrap_or_else(|| {
            self.session()
                .map(|s| s.settings.media_prefs.default_grouping())
                .unwrap_or(true)
        })
    }

    /// MED1: flip the composer "group media" choice for 2+ attachments;
    /// persisted when "remember grouping" is on (TGX `RememberAlbumSetting`).
    pub(in crate::ui) fn toggle_composer_group_media(&mut self, cx: &mut Context<Self>) {
        let next = !self.composer_group_media_effective();
        self.set_composer_group_media(Some(next));
        if self
            .session()
            .is_some_and(|s| s.settings.media_prefs.media_grouping.is_remembered())
        {
            self.set_media_pref(|prefs| prefs.media_grouping.choose(next), cx);
        } else {
            cx.notify();
        }
    }

    /// MED1: the open slot's "group media" choice (`None`: the pref).
    pub(in crate::ui) fn set_composer_group_media(&mut self, choice: Option<bool>) {
        self.update_pending_send(|send| send.group_media = choice);
    }

    /// MED1: flip the "remember media grouping" setting itself.
    pub(in crate::ui) fn toggle_remember_media_grouping(&mut self, cx: &mut Context<Self>) {
        let next = !self
            .session()
            .map(|s| s.settings.media_prefs.media_grouping.is_remembered())
            .unwrap_or(false);
        // Turning it on snapshots the current grouping choice.
        let current = self.composer_group_media_effective();
        self.set_media_pref(|prefs| prefs.media_grouping.remember(next, current), cx);
    }

    /// While a viewer clip is open: media keys and the OS Now Playing
    /// widget, and the player's error once it fails. The picture and the
    /// controls redraw themselves (`video_player`), so this never redraws
    /// the window on its own.
    pub(in crate::ui) fn ensure_viewer_session_tick(&mut self, cx: &mut Context<Self>) {
        if !self.viewer.clip.has_tick() {
            self.spawn_viewer_session_tick(cx);
        }
    }

    /// One tick after 250 ms; a tick that finds the clip still playing arms
    /// the next. The clip stage holds the one task, so each tick replaces the
    /// task that ran it and leaving the stage ends the chain.
    fn spawn_viewer_session_tick(&mut self, cx: &mut Context<Self>) {
        let tick = self.spawn_scoped(cx, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let updated = this.update(cx, |this, cx| {
                if this.viewer.clip.player().is_none() {
                    if this.active_playback_id().is_none() {
                        quill::media_session::publish(None);
                    }
                    return;
                }
                this.drive_viewer_media_session(cx);
                let failed = this
                    .viewer
                    .clip
                    .player()
                    .and_then(|player| player.take_error());
                let line = failed.and_then(|error| {
                    let item = this.viewer.state.current()?;
                    Some(video::viewer_error_message(item, &error))
                });
                if let Some(line) = line {
                    this.viewer.clip.player_failed(line);
                    cx.notify();
                }
                if this.viewer.clip.player().is_some() {
                    this.spawn_viewer_session_tick(cx);
                }
            });
            if updated.is_err() {
                // The clip's window closed: the OS widget must not
                // keep showing it, unless something else plays.
                let _ = this.main().update(cx, |this, _| {
                    if this.viewer.clip.player().is_none() && this.active_playback_id().is_none() {
                        quill::media_session::publish(None);
                    }
                });
            }
        });
        self.viewer.clip.set_tick(tick);
    }

    /// Scroll-zoom the viewer visual around the pointer (`anchor`, px from
    /// the visual's top-left): the point under it stays put and the step
    /// scales with the scroll distance (positive y zooms in).
    pub(in crate::ui) fn viewer_zoom_scroll(
        &mut self,
        delta_y: f32,
        anchor: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if delta_y == 0.0 {
            return;
        }
        self.screen.viewer.zoom.zoom_at(
            wheel_zoom_factor(delta_y),
            anchor,
            self.screen.viewer.frame,
        );
        cx.notify();
    }

    /// Parity slice 5: drag-pan the zoomed visual by a mouse delta in px.
    pub(in crate::ui) fn viewer_pan_drag(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !self.viewer.zoom.is_zoomed() {
            return;
        }
        self.screen
            .viewer
            .zoom
            .pan_by(dx, dy, self.screen.viewer.frame);
        cx.notify();
    }

    /// Parity slice 5: step the viewer zoom in or out one notch.
    pub(in crate::ui) fn viewer_zoom_step(&mut self, zoom_in: bool, cx: &mut Context<Self>) {
        self.screen
            .viewer
            .zoom
            .step(zoom_in, self.screen.viewer.frame);
        cx.notify();
    }

    /// `0` and Ctrl+0 (tdesktop `zoomReset`): natural size, or back to fit
    /// from it. Video full screen keeps its zoom, as in tdesktop.
    pub(in crate::ui) fn viewer_toggle_natural_zoom(&mut self, cx: &mut Context<Self>) {
        if self.viewer.extra.video_fullscreen.is_on() {
            return;
        }
        self.screen
            .viewer
            .zoom
            .toggle_natural(self.screen.viewer.frame);
        self.viewer.pointer.end_pan();
        cx.notify();
    }

    /// Parity slice 5: reset zoom/pan to fit (double-click, Reset button).
    pub(in crate::ui) fn viewer_reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.viewer.zoom.reset();
        self.viewer.pointer.end_pan();
        cx.notify();
    }
}
