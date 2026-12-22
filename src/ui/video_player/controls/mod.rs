//! The viewer's video controller (`docs/decisions/video-player-controls.md`):
//! one 480 × 72 dark panel with the scrubber and its time labels on top
//! and the buttons under it: volume on the left, play / pause in the
//! middle, speed, quality, Picture-in-Picture and full screen on the
//! right. Geometry is tdesktop's `media_view.style` ([`metrics`]); colors
//! are kit tokens and the viewer's dark overlay.
//!
//! [`VideoController`] is a `RenderOnce` built at render time from the
//! player's [`Transport`], the slider entities in [`VideoControlsState`]
//! (on `ViewerUi`) and callbacks into `QuillApp`, so it never holds state
//! of its own.
//!
//! Live pictures (streams, live stories) use its live mode,
//! [`VideoController::live`] (`live.rs`): no timeline, the LIVE badge,
//! mute and full screen; their states over the picture come from
//! `live_overlay.rs` through [`PictureState`], and their full-screen fade
//! and cursor from [`ControlsFade`] (`fade.rs`).
#![deny(clippy::indexing_slicing)]

mod fade;
mod gesture;
mod live;
mod live_overlay;
mod metrics;
mod overlay;
pub(crate) mod pip;
mod scrubber;
mod speed;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(crate) use fade::cursor_hides;
pub(crate) use fade::{ControlsFade, hide_cursor};
pub(crate) use gesture::WaitingGate;
pub(crate) use live::{
    BADGE_GAP, BAR_HEIGHT, CONTROLS_BG, LiveActions, LiveFacts, LiveKeyAction, VolumeHoverHandler,
    VolumePart, bar_disc, live_badge, live_key_action, live_label, live_pill, live_pill_text_size,
    live_pill_width,
};
pub(crate) use live_overlay::{LiveInput, LiveOverlayClock};
pub(crate) use overlay::{LiveOverlayParts, PictureOverlay, PictureState, stream_label_box};
pub(crate) use scrubber::{HoverHandler, VideoScrubber, elapsed_label, remaining_label};
pub(crate) use speed::{SpeedMenu, speed_pill, speed_pill_trigger, speed_trigger};

use super::Transport;
use crate::ui::glass::{GlassRole, GlassSurface as _};
use crate::ui::media_viewer::{SeekPreview, SeekPreviewDraw};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use metrics::{
    BUTTON_ROW_TOP, BUTTONS_RIGHT, BUTTONS_SKIP, PANEL_OPACITY, PLAY_BUTTON, PROGRESS_INSET,
    PROGRESS_SKIP, SCRUBBER_ROW_TOP, SIDE_BUTTON, VOLUME_LEFT, VOLUME_MIN_WIDTH, VOLUME_SKIP,
    VOLUME_WIDTH,
};
pub(crate) use metrics::{PANEL_HEIGHT, PANEL_WIDTH};
use quill::lang::{keys, tr};
use quill::media_viewer::BoostState;
use quill::media_viewer::seek_preview::PreviewClampBounds;
use std::rc::Rc;

/// The controller's per-viewer state on `ViewerUi`: the slider entities,
/// what a drag previews, the pointer over the scrubber and the Space-hold
/// boost.
#[derive(Default)]
pub(crate) struct VideoControlsState {
    /// The seek slider, in seconds (`0..=duration`). Created when a clip
    /// starts, cleared when it stops.
    pub(crate) seek: Option<Entity<SliderState>>,
    /// The volume slider, 0–100.
    pub(crate) volume: Option<Entity<SliderState>>,
    /// The slider held right now, if any: one pointer holds one thumb.
    pub(crate) drag: SliderDrag,
    /// The speed popover's slider (created on first use, kept).
    pub(crate) speed: Option<Entity<SliderState>>,
    /// Screenshot demo: open the speed popover on the first frame.
    pub(crate) demo_speed_open: bool,
    /// The pointer's fraction over the scrubber while it hovers.
    pub(crate) hover: Option<f32>,
    /// Space held to play at 2×; an armed press holds its 200 ms hold check.
    pub(crate) boost: BoostState<Task<()>>,
    /// The view the controller was last drawn in (the cached viewer slice,
    /// or a chat window), so a hover redraws only that view.
    pub(crate) panel_view: Option<EntityId>,
    /// Focused while Space is held with nothing else focused, so the
    /// key-up reaches the window's listeners.
    pub(crate) focus: Option<FocusHandle>,
    /// The waiting spinner's delay, for chat windows (the main window's
    /// video layer keeps its own).
    pub(crate) waiting: WaitingGate,
    /// Dedicated seek preview thumbnail session and LRU cache for the open clip.
    pub(crate) seek_preview: SeekPreview,
}

/// The slider whose thumb is held: none, the seek thumb (with the position
/// it previews), the volume thumb, or the speed thumb (with the speed
/// shown). A new drag replaces the one before, and the clip stopping ends
/// it, so no flag is left behind.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(crate) enum SliderDrag {
    #[default]
    None,
    Seek(f64),
    Volume,
    Speed(f64),
}

impl VideoControlsState {
    /// A slider is being dragged: the controls must not hide.
    pub(crate) fn dragging(&self) -> bool {
        self.drag != SliderDrag::None
    }

    /// The dragged position while the seek thumb is held.
    pub(crate) fn seek_preview(&self) -> Option<f64> {
        match self.drag {
            SliderDrag::Seek(at) => Some(at),
            _ => None,
        }
    }

    /// The volume thumb is held.
    pub(crate) fn volume_dragging(&self) -> bool {
        self.drag == SliderDrag::Volume
    }

    /// The speed shown while its slider is dragged.
    pub(crate) fn speed_preview(&self) -> Option<f64> {
        match self.drag {
            SliderDrag::Speed(speed) => Some(speed),
            _ => None,
        }
    }

    /// The speed slider's drag ended (a speed was chosen); another
    /// slider's drag goes on.
    pub(crate) fn end_speed_drag(&mut self) {
        if self.speed_preview().is_some() {
            self.drag = SliderDrag::None;
        }
    }

    /// The clip stopped: drop its sliders and any pending gesture. Returns
    /// `true` when a boost was on.
    pub(crate) fn clear_clip(&mut self) -> bool {
        self.seek = None;
        self.volume = None;
        // A drag cut off by the clip's end never gets its Release.
        self.drag = SliderDrag::None;
        self.hover = None;
        self.waiting = WaitingGate::default();
        self.seek_preview = SeekPreview::default();
        self.boost.cancel()
    }
}

/// The seek slider's range: the clip length, at least one second (a
/// zero-width range has no drag).
pub(crate) fn seek_range(total: f64) -> f64 {
    total.max(1.0)
}

/// The seek slider was built for another length: its range has no setter,
/// so it is made again. Compared against [`seek_range`], so a clip under a
/// second keeps its one slider.
pub(crate) fn seek_range_stale(max: f32, total: f64) -> bool {
    total > 0.0 && (f64::from(max) - seek_range(total)).abs() > 0.5
}

/// The volume icon's tier (tdesktop `VolumeController`: off at 0, the
/// small speaker under half, the full one above).
pub(crate) fn volume_icon(level: f32) -> IconName {
    if level.is_nan() || level <= 0.0 {
        IconName::VolumeX
    } else if level < 0.5 {
        IconName::Volume1
    } else {
        IconName::Volume2
    }
}

/// The panel's background: black at `mediaviewSaveMsgBg`'s 0.75 in both
/// themes (the viewer is dark in both, as in tdesktop).
pub(crate) fn panel_background() -> Hsla {
    gpui_kit::black().opacity(PANEL_OPACITY)
}

/// The controller's buttons: white on the dark panel in both themes, with
/// a white wash on hover and press (a ghost button's light-theme wash
/// would leave white icons on light gray).
pub(crate) fn overlay_button(cx: &App) -> ButtonCustomVariant {
    let white = gpui_kit::white();
    ButtonCustomVariant::new(cx)
        .color(gpui_kit::transparent_black())
        .foreground(white)
        .hover(white.opacity(0.14))
        .active(white.opacity(0.22))
}

/// A press handler from the controller into `QuillApp`.
pub(crate) type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A press on the panel itself, off its buttons and sliders: the pointer
/// in window coordinates and the click count. The viewer drags the panel
/// with it and puts it back home on a double-click.
pub(crate) type PanelPress = Rc<dyn Fn(Point<Pixels>, usize, &mut Window, &mut App)>;

/// What the controller's buttons do.
pub(crate) struct ControllerActions {
    pub(crate) toggle_play: Handler,
    pub(crate) toggle_mute: Handler,
    pub(crate) fullscreen: Handler,
    /// `None` hides the button (no clip playing yet).
    pub(crate) pip: Option<Handler>,
    pub(crate) hover: HoverHandler,
}

/// The viewer's controller panel (see the module docs).
#[derive(IntoElement)]
pub(crate) struct VideoController {
    row_id: u64,
    transport: Transport,
    seek: Option<Entity<SliderState>>,
    seek_preview: Option<f64>,
    seek_preview_draw: Option<SeekPreviewDraw>,
    clamp_bounds: Option<PreviewClampBounds>,
    hover: Option<f32>,
    volume: Option<Entity<SliderState>>,
    level: f32,
    fullscreen: bool,
    shown: bool,
    speed_dial: Option<AnyElement>,
    quality: Option<AnyElement>,
    actions: ControllerActions,
    press: Option<PanelPress>,
    grabbed: bool,
    bare: bool,
    width: Pixels,
    snap_back: Option<Handler>,
}

impl VideoController {
    /// `row_id` keys the element ids (the viewed message).
    pub(crate) fn new(
        row_id: u64,
        transport: &Transport,
        state: &VideoControlsState,
        actions: ControllerActions,
    ) -> Self {
        Self {
            row_id,
            transport: transport.clone(),
            seek: state.seek.clone(),
            seek_preview: state.seek_preview(),
            seek_preview_draw: None,
            clamp_bounds: None,
            hover: state.hover,
            volume: state.volume.clone(),
            level: transport.volume,
            fullscreen: false,
            shown: true,
            speed_dial: None,
            quality: None,
            actions,
            press: None,
            grabbed: false,
            bare: false,
            width: PANEL_WIDTH,
            snap_back: None,
        }
    }

    /// The volume the icon tier shows (0–1).
    pub(crate) fn level(mut self, level: f32) -> Self {
        self.level = level;
        self
    }

    /// The viewer is in video full screen.
    pub(crate) fn fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }

    /// The controls are faded out: the scrubber's time bubble, drawn
    /// above everything, goes with them.
    pub(crate) fn shown(mut self, shown: bool) -> Self {
        self.shown = shown;
        self
    }

    /// Live seek preview thumbnail frame and box to show above the timestamp pill.
    pub(crate) fn seek_preview_draw(mut self, draw: Option<SeekPreviewDraw>) -> Self {
        self.seek_preview_draw = draw;
        self
    }

    /// Window-space bounds of the controller panel and safe area for clamping
    /// the unified seek preview column.
    pub(crate) fn clamp_bounds(mut self, bounds: Option<PreviewClampBounds>) -> Self {
        self.clamp_bounds = bounds;
        self
    }

    /// The speed popover (its trigger is the speed button).
    pub(crate) fn speed_dial(mut self, speed_dial: AnyElement) -> Self {
        self.speed_dial = Some(speed_dial);
        self
    }

    /// The quality picker, for clips with alternative qualities.
    pub(crate) fn quality(mut self, quality: Option<AnyElement>) -> Self {
        self.quality = quality;
        self
    }

    /// A button that puts the dragged panel back in its spot; `None`
    /// while it is there.
    pub(crate) fn snap_back(mut self, snap_back: Option<Handler>) -> Self {
        self.snap_back = snap_back;
        self
    }

    /// The panel's width in a window too narrow for [`PANEL_WIDTH`]
    /// (the viewer's `controller_width`).
    pub(crate) fn width(mut self, width: Pixels) -> Self {
        self.width = width;
        self
    }

    /// No plate of its own: it sits in a bar that draws one (the viewer's
    /// caption and controller, docked together).
    pub(crate) fn bare(mut self, bare: bool) -> Self {
        self.bare = bare;
        self
    }

    /// Presses on the panel's background go here (see [`PanelPress`]);
    /// `grabbed` while the panel is held, for the grabbing cursor.
    pub(crate) fn on_press(mut self, press: PanelPress, grabbed: bool) -> Self {
        self.press = Some(press);
        self.grabbed = grabbed;
        self
    }
}

/// The scrubber and the volume slider keep their presses: a drag there
/// seeks or sets the volume, it does not move the panel.
fn keep_press<E: InteractiveElement>(element: E) -> E {
    element.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// A kit tooltip naming the button and its key.
fn tooltip_with_key(
    label: &'static str,
    key: &'static str,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        Tooltip::new(label)
            .key_binding(Keystroke::parse(key).ok().map(Kbd::new))
            .build(window, cx)
    }
}

impl RenderOnce for VideoController {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let row_id = self.row_id;
        let variant = overlay_button(cx);
        let transport = &self.transport;
        let total = transport.total();
        let playing = transport.is_playing();
        let elapsed = self.seek_preview.unwrap_or(transport.position);
        let white = gpui_kit::white();
        let label_color = white.opacity(0.9);
        let time = |text: String| {
            div()
                .flex_none()
                .text_xs()
                .font_semibold()
                .text_color(label_color)
                .child(text)
        };
        let actions = self.actions;
        let show_preview = self.shown || self.seek_preview.is_some();
        let scrubber = self.seek.as_ref().map(|seek| {
            VideoScrubber::new(
                ("viewer-scrubber", row_id),
                seek,
                total,
                actions.hover.clone(),
            )
            .buffered(&transport.buffered)
            .hover(self.hover.filter(|_| self.shown))
            .preview(self.seek_preview)
            .seek_preview(self.seek_preview_draw.filter(|_| show_preview))
            .clamp_bounds(self.clamp_bounds)
        });
        let scrubber_row = keep_press(div())
            .absolute()
            .top(SCRUBBER_ROW_TOP)
            .left(PROGRESS_INSET)
            .right(PROGRESS_INSET)
            .flex()
            .items_center()
            .gap(PROGRESS_SKIP)
            .child(time(elapsed_label(elapsed)).debug_selector(|| "viewer-elapsed".into()))
            .child(
                div()
                    .debug_selector(|| "viewer-timeline".into())
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .children(scrubber),
            )
            .child(
                time(remaining_label(elapsed, total)).debug_selector(|| "viewer-remaining".into()),
            );

        let toggle_play = actions.toggle_play.clone();
        let (play_icon, play_label) = if playing {
            (IconName::Pause, tr(keys::MAC_MENU_PLAYER_PAUSE))
        } else {
            (IconName::Play, tr(keys::Q_AV_PLAY))
        };
        let play = div()
            .id(("viewer-play-tip", row_id))
            .tooltip(tooltip_with_key(play_label, "space"))
            .child(
                Button::new(("media-viewer-play", row_id))
                    .icon(play_icon)
                    .custom(variant)
                    .with_size(PLAY_BUTTON)
                    .accessibility_label(play_label)
                    .on_click(move |_, window, cx| toggle_play(window, cx)),
            );

        let toggle_mute = actions.toggle_mute.clone();
        let muted = self.level <= 0.0;
        let mute_label = if muted {
            tr(keys::Q_AV_UNMUTE)
        } else {
            tr(keys::GROUP_CALL_CONTEXT_MUTE)
        };
        // The slider is what gives way in a narrow panel.
        let volume = div()
            .w_full()
            .pl(VOLUME_LEFT)
            .flex()
            .items_center()
            .gap(VOLUME_SKIP)
            .child(
                Button::new(("media-viewer-mute", row_id))
                    .icon(volume_icon(self.level))
                    .custom(variant)
                    .with_size(SIDE_BUTTON)
                    .flex_none()
                    .tooltip(mute_label)
                    .accessibility_label(mute_label)
                    .on_click(move |_, window, cx| toggle_mute(window, cx)),
            )
            .when_some(self.volume, |this, slider| {
                this.child(
                    keep_press(div())
                        .debug_selector(|| "viewer-volume-slider".into())
                        .flex_1()
                        .min_w_0()
                        .max_w(VOLUME_WIDTH)
                        .child(
                            Slider::new(&slider)
                                .bg(crate::ui::chat_theme::accent())
                                .text_color(crate::ui::chat_theme::text_on_fill()),
                        ),
                )
            });

        let fullscreen = actions.fullscreen.clone();
        let (fs_icon, fs_label, fs_key) = if self.fullscreen {
            (
                IconName::Minimize,
                tr(keys::Q_AV_EXIT_FULL_SCREEN),
                "escape",
            )
        } else {
            (IconName::Maximize, tr(keys::Q_AV_FULL_SCREEN), "alt-enter")
        };
        let pip = actions.pip.clone().map(|pip| {
            Button::new(("media-viewer-pip", row_id))
                .icon(IconName::PictureInPicture2)
                .custom(variant)
                .with_size(SIDE_BUTTON)
                .tooltip(tr(keys::Q_AV_PICTURE_IN_PICTURE))
                .accessibility_label(tr(keys::Q_AV_PICTURE_IN_PICTURE))
                .on_click(move |_, window, cx| pip(window, cx))
        });
        let snap_back = self.snap_back.map(|snap_back| {
            let label = tr(keys::Q_AV_CONTROLS_SNAP_BACK);
            Button::new(("media-viewer-snap-back", row_id))
                .icon(IconName::PanelBottom)
                .custom(variant)
                .with_size(SIDE_BUTTON)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(move |_, window, cx| snap_back(window, cx))
        });
        let right = div()
            .flex_none()
            .mr(BUTTONS_RIGHT)
            .flex()
            .items_center()
            .gap(BUTTONS_SKIP)
            .children(snap_back)
            .children(self.speed_dial)
            .children(self.quality)
            .children(pip)
            .child(
                div()
                    .id(("viewer-fullscreen-tip", row_id))
                    .tooltip(tooltip_with_key(fs_label, fs_key))
                    .child(
                        Button::new(("media-viewer-fullscreen", row_id))
                            .icon(fs_icon)
                            .custom(variant)
                            .with_size(SIDE_BUTTON)
                            .accessibility_label(fs_label)
                            .on_click(move |_, window, cx| fullscreen(window, cx)),
                    ),
            );
        // Play sits in the middle while both sides fit in half the panel
        // each (the sides carry no padding, which would count against the
        // other). A wider side takes what it needs: play moves over and the
        // volume slider shrinks, so nothing overlaps.
        let side = || div().flex_1().flex().items_center();
        let button_row = div()
            .absolute()
            .top(BUTTON_ROW_TOP)
            .left_0()
            .right_0()
            .h(PLAY_BUTTON)
            .flex()
            .child(
                side()
                    .min_w(VOLUME_LEFT + SIDE_BUTTON + VOLUME_SKIP + VOLUME_MIN_WIDTH)
                    .child(volume),
            )
            .child(div().flex_none().flex().child(play))
            .child(side().justify_end().child(right));
        div()
            .id(("media-viewer-player", row_id))
            .test_support()
            .role(Role::Group)
            .aria_label(tr(keys::Q_AV_VIDEO_CONTROLS))
            .relative()
            .w(self.width)
            .max_w_full()
            .h(PANEL_HEIGHT)
            .when(!self.bare, |panel| {
                panel
                    .rounded(cx.theme().radius_lg)
                    .glass_or(GlassRole::MediaText, cx, |panel| {
                        panel.bg(panel_background())
                    })
            })
            .when(self.grabbed, |panel| panel.cursor_grabbing())
            .when_some(self.press, |panel, press| {
                // Buttons claim their presses with `prevent_default`.
                panel.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    if !window.default_prevented() {
                        press(event.position, event.click_count, window, cx);
                    }
                })
            })
            .child(scrubber_row)
            .child(button_row)
    }
}
