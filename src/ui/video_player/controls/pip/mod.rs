//! Picture-in-Picture: the viewer's own [`VideoPlayer`] in a borderless
//! window that floats above the others, with tdesktop's PiP chrome
//! (`Telegram/SourceFiles/media/view/media_view_pip.cpp`):
//!
//! - the picture fills the window, which keeps the clip's aspect; it opens
//!   320 px on its longer side, snapped to the top-left of the screen the
//!   main window is on, or where the last one was left;
//! - dragging moves it and snaps it 20 px inside a screen edge it comes
//!   within 16 px of; the 10 px band along each free edge resizes it, the
//!   aspect kept, between 120 px and the screen less 60 px;
//! - the controls fade in over 200 ms while the pointer is over the
//!   window: close and back-to-viewer in the title-controls corner, the
//!   volume toggle and line in the other, play / pause in the middle and a
//!   2 px progress line at the bottom that grows to 4 px under the
//!   pointer, with the elapsed and remaining times above it;
//! - a click on the picture pauses or resumes, a double click goes back to
//!   the viewer, Escape closes and Space pauses or resumes.
//!
//! A live picture (a stream or a live story, [`LivePip`]) gets the live
//! controller's PiP form instead ([`live`]): the LIVE badge with the
//! viewers, mute, enlarge and close; no progress line, no times, no play
//! button and no volume line, and nothing to pause. tdesktop has no live
//! PiP; the window, its placement and its moves are the file PiP's.
//!
//! The pure geometry and press rules live in `quill::media_viewer::pip`;
//! [`open`] opens the window, [`input`] handles the pointer, [`place`]
//! moves the native window and [`chrome`] draws. The window owns the
//! player: closing it drops the player (the sound stops); "back to the
//! viewer" asks the owner to reopen the viewer, which takes the same
//! player and then [`VideoPip::detach`]es the window.
#![deny(clippy::indexing_slicing)]

mod chrome;
mod input;
mod live;
mod open;
mod place;

pub(crate) use open::open_pip_window;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(crate) use place::tests::{set_system_frame, take_frames};

use super::super::{PlayState, VideoPlayer, WeakVideoPlayer};
use super::WaitingGate;
use gpui_kit::component::Root;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::*;
use quill::clock::Instant;
use quill::lang::{keys, tr};
use quill::media_viewer::pip::layout::{OverState, PipKey, PressAction, Presses, pip_key};
use quill::media_viewer::pip::panel::{
    PipRect, PipSize, Placement, RectPart, Sides, count_position,
};
use std::rc::Rc;

/// What the window tells its owner. Each runs after the window's own
/// event returned (deferred), so the owner may touch the window again.
#[derive(Clone)]
pub(crate) struct PipHooks {
    /// The window closed and its player was dropped.
    pub(crate) closed: Rc<dyn Fn(&mut App)>,
    /// "Back to the viewer": reopen the viewer on the clip; it takes the
    /// window's player (and detaches the window) when it can.
    pub(crate) enlarge: Rc<dyn Fn(&mut App)>,
    /// The volume changed (0–1).
    pub(crate) volume: Rc<dyn Fn(f32, &mut App)>,
}

/// A live picture's PiP (see the module docs).
#[derive(Clone)]
pub(crate) struct LivePip {
    /// The badge's viewers and the mute state, read on each draw (each
    /// frame redraws the window).
    pub(crate) facts: Rc<dyn Fn(&App) -> LivePipFacts>,
    /// Mute or unmute the picture's sound: the call's playback, for you.
    pub(crate) toggle_mute: Rc<dyn Fn(&mut App)>,
    /// The enlarge button's label: back to the stream window, or to the
    /// story.
    pub(crate) back_label: &'static str,
    /// The player's feed was left (a rejoin or a restart replaced it):
    /// the owner swaps in a player on the new feed
    /// ([`PipWindow::replace_player`]) or closes the window when the
    /// picture's source is gone. Asked once per player, deferred.
    pub(crate) feed_left: Rc<dyn Fn(&mut App)>,
}

/// What the live PiP shows besides the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LivePipFacts {
    /// After the LIVE pill; 0 hides the count.
    pub(crate) viewers: u32,
    pub(crate) muted: bool,
}

/// What [`open_pip_window`] needs.
pub(crate) struct PipOpen {
    pub(crate) player: VideoPlayer,
    /// The video's size from the message, for the aspect until the first
    /// picture is known.
    pub(crate) dimensions: Option<(u32, u32)>,
    pub(crate) hooks: PipHooks,
    /// The volume the toggle brings back after a mute.
    pub(crate) last_volume: f32,
    /// The screen to open on (the main window's), else the primary one.
    pub(crate) display: Option<DisplayId>,
    /// A live picture: the live controls (see the module docs).
    pub(crate) live: Option<LivePip>,
}

/// An open Picture-in-Picture window.
#[derive(Clone)]
pub(crate) struct PipWindow {
    pub(crate) window: WindowHandle<Root>,
    pub(crate) view: WeakEntity<VideoPip>,
}

/// The PiP window's lifecycle stage: queued asynchronously (`Opening`) or
/// live (`Open`). Dropping `Opening` cancels the pending open task.
pub(crate) enum PipWindowStage {
    Opening { _open: Task<()> },
    Open(PipWindow),
}

impl PipWindowStage {
    pub(crate) fn window(&self) -> Option<&PipWindow> {
        match self {
            Self::Opening { .. } => None,
            Self::Open(window) => Some(window),
        }
    }

    pub(crate) fn into_window(self) -> Option<PipWindow> {
        match self {
            Self::Opening { .. } => None,
            Self::Open(window) => Some(window),
        }
    }
}

impl PipWindow {
    /// Play `player` in this window instead (a live picture's new feed),
    /// keeping the window, its place and size, the controls' state and
    /// their fade. Returns the old player for the caller to release;
    /// `None` when the window is gone or has let go of its player, and
    /// then nothing changed (`player` is dropped).
    pub(crate) fn replace_player(&self, player: VideoPlayer, cx: &mut App) -> Option<VideoPlayer> {
        self.view
            .update(cx, |pip, cx| pip.replace_player(player, cx))
            .ok()
            .flatten()
    }
}

/// A press in progress: where it went down and, once it moved far enough,
/// the drag (tdesktop `_pressState`, `_pressPoint`, `_dragState`,
/// `_dragStartGeometry`).
#[derive(Clone, Copy, Debug)]
struct Press {
    part: RectPart,
    cursor: quill::media_viewer::pip::panel::PipPoint,
    start: PipRect,
}

/// The window's pointer gesture: nothing held, a press that has not moved
/// far enough, or a drag. `Idle` remembers whether the last press moved
/// the window, so a button under its release does nothing.
#[derive(Clone, Copy, Debug)]
enum Gesture {
    Idle { dragged: bool },
    Pressed(Press),
    Dragging(Press),
}

impl Gesture {
    fn press(&self) -> Option<Press> {
        match self {
            Self::Idle { .. } => None,
            Self::Pressed(press) | Self::Dragging(press) => Some(*press),
        }
    }

    fn is_dragging(&self) -> bool {
        matches!(self, Self::Dragging(_))
    }

    /// The press in progress, or the last one, moved the window; a last
    /// one is read once (the click that ends it) and then forgotten.
    fn take_dragged(&mut self) -> bool {
        match self {
            Self::Dragging(_) => true,
            Self::Idle { dragged } => std::mem::take(dragged),
            Self::Pressed(_) => false,
        }
    }

    /// The press in progress, or the last one, moved the window.
    fn dragged(&self) -> bool {
        matches!(self, Self::Dragging(_) | Self::Idle { dragged: true })
    }
}

/// The progress line: following the clip, or being dragged. `synced` is
/// the value the window last gave the slider (anything else came from the
/// keyboard or a screen reader).
#[derive(Clone, Copy, Debug, PartialEq)]
enum SeekLine {
    Following {
        synced: f32,
    },
    /// The time previewed, and whether the drag paused a playing clip (the
    /// release resumes it).
    Dragging {
        preview: f64,
        paused_by_seek: bool,
    },
}

/// The volume line, like [`SeekLine`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum VolumeLine {
    Following { synced: f32 },
    Dragging,
}

/// The window sliding to a snap position (`moveAnimated`).
#[derive(Clone, Copy, Debug)]
struct Slide {
    from: quill::media_viewer::pip::panel::PipPoint,
    to: quill::media_viewer::pip::panel::PipPoint,
    size: PipSize,
    started: Instant,
}

/// The Picture-in-Picture window's view (see the module docs).
pub(crate) struct VideoPip {
    player: Option<VideoPlayer>,
    dimensions: Option<(u32, u32)>,
    hooks: PipHooks,
    focus: FocusHandle,
    ratio: PipSize,
    /// The frame last set, in screen coordinates.
    frame: PipRect,
    attached: Sides,
    snapped: Sides,
    controls_on_left: bool,
    wayland: bool,
    over: OverState,
    /// The resize part under the pointer (its cursor).
    edge: RectPart,
    presses: Presses,
    gesture: Gesture,
    slide: Option<Slide>,
    /// The progress line, 0–1 of the clip.
    seek: Entity<SliderState>,
    /// The progress line's own value, or its drag.
    seek_line: SeekLine,
    /// The volume line, 0–1.
    volume: Entity<SliderState>,
    volume_line: VolumeLine,
    last_volume: f32,
    waiting: WaitingGate,
    live: Option<LivePip>,
    /// The player whose left feed the owner was told about
    /// (`LivePip::feed_left`): once per player, so a swapped-in player is a
    /// different one and is told again without anything resetting this.
    told_for: Option<WeakVideoPlayer>,
    _subscriptions: Vec<Subscription>,
}

impl VideoPip {
    /// The time the progress line previews while it is dragged.
    fn seek_preview(&self) -> Option<f64> {
        match self.seek_line {
            SeekLine::Dragging { preview, .. } => Some(preview),
            SeekLine::Following { .. } => None,
        }
    }

    fn volume_dragging(&self) -> bool {
        self.volume_line == VolumeLine::Dragging
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        player: VideoPlayer,
        dimensions: Option<(u32, u32)>,
        hooks: PipHooks,
        last_volume: f32,
        live: Option<LivePip>,
        ratio: PipSize,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let transport = player.transport();
        let seek_value = position_fraction(transport.position, transport.total());
        let volume_value = transport.volume.clamp(0.0, 1.0);
        let seek = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.001)
                .default_value(seek_value)
                .label(tr(keys::Q_MEDIA_PIP_SEEK))
        });
        let volume = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(1.0)
                .step(0.01)
                .default_value(volume_value)
                .label(tr(keys::Q_MEDIA_PIP_VOLUME))
        });
        let subscriptions = vec![
            cx.subscribe(&seek, |this, _, event: &SliderEvent, cx| {
                this.on_seek_event(event, cx)
            }),
            cx.subscribe(&volume, |this, _, event: &SliderEvent, cx| {
                this.on_volume_event(event, cx)
            }),
            // Keyboard and screen-reader steps set the value without an
            // event.
            cx.observe(&seek, |this, seek, cx| {
                let value = seek.read(cx).value().end();
                this.on_seek_adjusted(value, cx);
            }),
            cx.observe(&volume, |this, volume, cx| {
                let value = volume.read(cx).value().end();
                this.on_volume_adjusted(value, cx);
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.on_bounds_changed(window, cx)
            }),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The player's transport changes redraw this window only.
        player.clear_watchers();
        player.watch(cx.entity_id());
        let wayland = place::is_wayland(window);
        let (attached, snapped) = match place::own_screen(window, cx) {
            Some(screen) => count_position(placement.geometry, screen, false, wayland),
            None => (Sides::NONE, Sides::NONE),
        };
        Self {
            player: Some(player),
            dimensions,
            hooks,
            focus,
            ratio,
            frame: placement.geometry,
            attached,
            snapped,
            controls_on_left: controls_on_left(cx),
            wayland,
            over: initial_over(),
            edge: RectPart::Center,
            presses: Presses::default(),
            gesture: Gesture::Idle { dragged: false },
            slide: None,
            seek,
            seek_line: SeekLine::Following { synced: seek_value },
            volume,
            volume_line: VolumeLine::Following {
                synced: volume_value,
            },
            last_volume: if last_volume > 0.0 { last_volume } else { 1.0 },
            waiting: WaitingGate::default(),
            live,
            told_for: None,
            _subscriptions: subscriptions,
        }
    }

    /// A live picture's window (see the module docs).
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(crate) fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// The player this window plays, until it closes or hands it back.
    pub(crate) fn player(&self) -> Option<&VideoPlayer> {
        self.player.as_ref()
    }

    /// See [`PipWindow::replace_player`]. Until the new player has a
    /// picture the window keeps the old picture's aspect.
    fn replace_player(
        &mut self,
        player: VideoPlayer,
        cx: &mut Context<Self>,
    ) -> Option<VideoPlayer> {
        let old = self.player.take()?;
        if let Some(size) = old.picture_size().filter(|(w, h)| *w > 0 && *h > 0) {
            self.dimensions = Some(size);
        }
        old.clear_watchers();
        player.clear_watchers();
        player.watch(cx.entity_id());
        self.player = Some(player);
        cx.notify();
        Some(old)
    }

    /// The window is closing: drop the player now (the sound stops at
    /// once, not when GPUI releases the view) and tell the owner.
    fn release_player(&mut self, cx: &mut Context<Self>) {
        if self.player.take().is_some() {
            let closed = self.hooks.closed.clone();
            cx.defer(move |cx| closed(cx));
        }
    }

    /// Close the window, dropping the player (tdesktop `handleClose`).
    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release_player(cx);
        window.remove_window();
    }

    /// The viewer took the player: let go of it (the sound goes on there)
    /// and close the window.
    pub(crate) fn detach(&mut self, window: &mut Window, _: &mut Context<Self>) {
        self.player = None;
        window.remove_window();
    }

    /// Back to the viewer with the same player (`closeAndContinue`). The
    /// owner reopens the viewer and detaches this window once the viewer
    /// holds the player; if it can't, the window keeps playing.
    pub(crate) fn enlarge(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.player.is_none() {
            return;
        }
        let enlarge = self.hooks.enlarge.clone();
        cx.defer(move |cx| enlarge(cx));
    }

    /// `playbackPauseResume`: a failed clip closes, an ended one starts
    /// over, otherwise pause or resume.
    pub(crate) fn toggle_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A live picture has nothing to pause.
        if self.live.is_some() {
            return;
        }
        let Some(player) = self.player.clone() else {
            return;
        };
        match player.state() {
            PlayState::Failed => self.close(window, cx),
            _ if player.wants_play() => player.pause(),
            _ => player.play(),
        }
        cx.notify();
    }

    /// `volumeToggled`: mute, or back to the last volume above zero.
    fn toggle_volume(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_ref() {
            self.toggle_live_mute(live.toggle_mute.clone(), cx);
            return;
        }
        let current = self
            .player
            .as_ref()
            .map_or(0.0, |player| player.transport().volume);
        let next = if current > 0.0 { 0.0 } else { self.last_volume };
        self.set_volume(next, cx);
    }

    /// `volumeChanged`: the player's volume, and the app's video volume.
    fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if volume > 0.0 {
            self.last_volume = volume;
        }
        if let Some(player) = &self.player {
            player.set_volume(volume);
        }
        let hook = self.hooks.volume.clone();
        cx.defer(move |cx| hook(volume, cx));
        cx.notify();
    }

    /// A button's press went down and up on it; a press that moved the
    /// window does nothing (`handleMouseRelease` with `dragging()`). A key
    /// activation has no press: the last drag says nothing about it.
    fn button(
        &mut self,
        action: PressAction,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dragged = self.gesture.take_dragged();
        if dragged && !keyboard {
            return;
        }
        self.run(action, window, cx);
    }

    fn run(&mut self, action: PressAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            PressAction::Close => self.close(window, cx),
            PressAction::Enlarge => self.enlarge(window, cx),
            PressAction::ToggleVolume => self.toggle_volume(cx),
            PressAction::TogglePause => self.toggle_pause(window, cx),
            PressAction::UndoToggleAndEnlarge => {
                // Un-click the first click, then go back.
                self.toggle_pause(window, cx);
                self.enlarge(window, cx);
            }
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_key_down(event, cx) {
            return;
        }
        let Some(key) = pip_key(&event.keystroke.key) else {
            return;
        };
        cx.stop_propagation();
        match key {
            PipKey::Close => self.close(window, cx),
            PipKey::TogglePause if !event.is_held => self.toggle_pause(window, cx),
            PipKey::TogglePause => {}
        }
    }

    /// `seekProgress` / `seekFinish`: dragging the line pauses a playing
    /// clip and previews the time; the release seeks and resumes it (an
    /// ended clip plays from there: `_startPaused = !_pausedBySeek &&
    /// !finished`).
    fn on_seek_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let Some(player) = self.player.clone() else {
            return;
        };
        match event {
            SliderEvent::Change(value) => {
                let mut paused_by_seek = match self.seek_line {
                    SeekLine::Dragging { paused_by_seek, .. } => paused_by_seek,
                    SeekLine::Following { .. } => false,
                };
                if self.seek_preview().is_none() && player.wants_play() {
                    paused_by_seek = true;
                    player.pause();
                }
                self.seek_line = SeekLine::Dragging {
                    preview: f64::from(value.end()),
                    paused_by_seek,
                };
            }
            SliderEvent::Release(value) => {
                let paused_by_seek = matches!(
                    self.seek_line,
                    SeekLine::Dragging {
                        paused_by_seek: true,
                        ..
                    }
                );
                self.seek_line = SeekLine::Following {
                    synced: value.end(),
                };
                let resume = paused_by_seek || player.state() == PlayState::Ended;
                self.seek_to(&player, value.end());
                if resume {
                    player.play();
                }
            }
        }
        cx.notify();
    }

    fn seek_to(&self, player: &VideoPlayer, fraction: f32) {
        let total = player.transport().total().max(0.0);
        player.seek(f64::from(fraction).clamp(0.0, 1.0) * total);
    }

    /// The line was stepped from the keyboard or a screen reader.
    fn on_seek_adjusted(&mut self, value: f32, cx: &mut Context<Self>) {
        let SeekLine::Following { synced } = self.seek_line else {
            return;
        };
        if (value - synced).abs() < f32::EPSILON {
            return;
        }
        self.seek_line = SeekLine::Following { synced: value };
        if let Some(player) = self.player.clone() {
            self.seek_to(&player, value);
        }
        cx.notify();
    }

    /// `volumeControllerUpdate`: the volume follows the line live.
    fn on_volume_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let (value, dragging) = match event {
            SliderEvent::Change(value) => (value.end(), true),
            SliderEvent::Release(value) => (value.end(), false),
        };
        self.volume_line = if dragging {
            VolumeLine::Dragging
        } else {
            VolumeLine::Following { synced: value }
        };
        self.set_volume(value, cx);
    }

    fn on_volume_adjusted(&mut self, value: f32, cx: &mut Context<Self>) {
        let VolumeLine::Following { synced } = self.volume_line else {
            return;
        };
        if (value - synced).abs() < f32::EPSILON {
            return;
        }
        self.volume_line = VolumeLine::Following { synced: value };
        self.set_volume(value, cx);
    }

    /// The clip's aspect: the picture's when there is one, else the
    /// message's.
    fn picture_ratio(&self) -> Option<PipSize> {
        let player = self.player.as_ref()?;
        Some(open::picture_ratio(player, self.dimensions))
    }

    /// Keep the lines on the transport while they are not dragged.
    fn sync_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(transport) = self.player.as_ref().map(VideoPlayer::transport) else {
            return;
        };
        if self.seek_preview().is_none() {
            // The drawn line reads the transport itself; the slider's value
            // (where a drag or a keyboard step starts, what a screen reader
            // says) follows in 1 % steps, so a playing clip does not redraw
            // the window on every display frame through the slider's
            // notify.
            let value = position_fraction(transport.position, transport.total());
            let current = self.seek.read(cx).value().end();
            if (current - value).abs() >= SEEK_SYNC_STEP || (value == 0.0 && current != 0.0) {
                self.seek_line = SeekLine::Following { synced: value };
                self.seek
                    .update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
        if !self.volume_dragging() {
            let value = transport.volume.clamp(0.0, 1.0);
            if self.volume.read(cx).value() != SliderValue::Single(value) {
                self.volume_line = VolumeLine::Following { synced: value };
                self.volume
                    .update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
    }
}

/// How far the progress slider's value may lag the transport (a fraction
/// of the clip).
const SEEK_SYNC_STEP: f32 = 0.01;

/// Close and enlarge sit where the window title controls are: on the left
/// on macOS, else on the side the system puts its close button.
fn controls_on_left(cx: &App) -> bool {
    if cfg!(target_os = "macos") {
        return true;
    }
    cx.button_layout()
        .is_some_and(|layout| layout.left.contains(&Some(WindowButton::Close)))
}

fn position_fraction(position: f64, total: f64) -> f32 {
    if total.is_nan() || total <= 0.0 || !position.is_finite() {
        return 0.0;
    }
    (position / total).clamp(0.0, 1.0) as f32
}

/// Where the pointer starts: nowhere, or over the window for a capture
/// with `QUILL_DEMO_PIP_CONTROLS=1`, which shows the controls.
fn initial_over() -> OverState {
    #[cfg(feature = "demo-capture")]
    if std::env::var_os("QUILL_DEMO_PIP_CONTROLS").is_some() {
        return OverState::Other;
    }
    OverState::None
}

#[cfg(test)]
mod gesture_tests {
    use super::Gesture;

    /// A drag's "the window moved" answer is read once, by the click that
    /// ends the press: a key activation afterwards is not swallowed by it.
    #[test]
    fn the_last_drag_is_read_once() {
        let mut gesture = Gesture::Idle { dragged: true };
        assert!(gesture.dragged());
        assert!(gesture.take_dragged(), "the click right after the drag");
        assert!(!gesture.take_dragged(), "a later key activation");
        assert!(!gesture.dragged());
    }
}
