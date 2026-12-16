//! Media viewer: zoom, video, controls and the photo editor.
#![deny(clippy::indexing_slicing)]

use gpui_kit::*;
use quill::ids::ChatMessage;
use quill::media_viewer::MediaViewer;
use quill::media_viewer::SwipeNav;
use quill::media_viewer::ViewerZoom;
use quill::media_viewer::WheelNav;

/// The editor opens on the photo of render `render` once it lands, unless
/// the user has left the chat view `view` it was asked for in.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct DeferredOpen {
    pub(super) render: quill::composer::RenderToken,
    pub(super) view: quill::ids::ViewGeneration,
}

pub(crate) struct ViewerUi {
    /// Phase 4.5: fullscreen media viewer (photo/video overlay).
    pub(super) state: MediaViewer,
    /// Shared Media paging, video full screen and inactive-window state of
    /// the viewer.
    pub(super) extra: super::media_viewer::ViewerExtra,
    /// The photo editor over a pending photo attachment, when open, or the
    /// open asked for while the photo still renders (so its pending edit
    /// shows, not the original).
    pub(super) photo_editor: super::viewer_parts::PhotoEditorSlot,
    /// Parity slice 5: zoom/pan of the viewer visual (reset on open/step).
    pub(super) zoom: ViewerZoom,
    /// The viewer's media frame for the current window size (zoom/pan
    /// math works in it).
    pub(super) frame: (f32, f32),
    /// The pointer over the viewer: panning the zoomed picture (the anchor
    /// is the last mouse position), resting on a control (they must not
    /// auto-hide), or elsewhere.
    pub(super) pointer: super::viewer_parts::Pointer,
    /// Wheel and trackpad scrolling toward the next item.
    pub(super) wheel: WheelNav,
    /// A horizontal trackpad swipe pulling the next or previous arrow in.
    pub(super) swipe: SwipeNav,
    /// The wait that ends a swipe the platform sends no end phase for.
    pub(super) swipe_timer: super::viewer_parts::SwipeTimer,
    /// Parity slice 5: the clip of the shown item, playing (sound playing)
    /// or paused (clock frozen, sound paused), a GIF animating as an image,
    /// or the line saying why it could not play. The controls read the
    /// player's transport at render time.
    pub(super) clip: super::viewer_parts::ViewerClip,
    /// The Picture-in-Picture window playing the viewer's clip, while
    /// one is open (the viewer itself is closed then).
    pub(super) pip: Option<super::media_viewer::PipLink>,
    /// Draws the viewer's picture above the cached viewer slice, so a new
    /// video frame redraws only the picture (`media_viewer::layer`).
    pub(super) video_layer: Option<Entity<super::media_viewer::ViewerVideoLayer>>,
    /// MED1: photo rotation and mirror flips (reset on open/step) with the
    /// re-oriented render of the viewer photo; decoded eagerly by
    /// Rotate/Flip so the overlay render stays allocation-free. A decode of
    /// a new orientation replaces the one shown when it lands; a late one
    /// is dropped.
    pub(super) reorient: super::viewer_parts::Reorient,
    /// HDR rendition of the current picture file (macOS).
    pub(super) hdr: super::hdr_image::HdrViewer,
    /// The header's album Pin or Unpin, kept while the history is unchanged.
    pub(super) album_pin: quill::album_pin::AlbumPins,
    /// A media-timestamp link opened this message's video; the viewer
    /// starts it at the given second once the clip is ready.
    /// Keyed by chat and message: a bare id matched a later clip of
    /// another chat with the same id.
    pub(super) pending_seek: Option<(ChatMessage, f64)>,
    /// Last mouse movement over the viewer (controls auto-hide clock).
    pub(super) last_activity: quill::clock::Instant,
    /// Toolbar, arrows and caption: up, or faded out after the idle wait.
    pub(super) visibility: super::viewer_parts::ControlsVisibility,
    /// The video controller's sliders, drag previews, scrubber hover and
    /// the Space-hold boost (`video_player::controls`).
    pub(super) controls: super::video_player::controls::VideoControlsState,
    /// Where the video controller rests and the drag moving it; kept
    /// from one open to the next, so a moved controller stays moved.
    pub(super) controller: quill::media_viewer::ControllerPlace,
}

/// The PiP window plays the old account's video: it closes. A window
/// the viewer made full screen for a video goes back: the next screen's
/// viewer starts `Off` and would never give it back. The OS Now Playing
/// widget lets go of the old account's clip, and media keys pressed for
/// it are dropped: the viewer's media-session tick is the old screen's,
/// so it never runs again to clear them.
impl super::on_screen::Farewell for ViewerUi {
    fn farewell(
        app: &mut super::app::QuillApp,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<super::app::QuillApp>,
    ) {
        app.close_video_pip(cx);
        app.viewer_leave_video_fullscreen();
        app.viewer_follow_window_fullscreen(window);
        app.leave_viewer_edr(window);
        quill::media_session::clear();
    }
}

impl ViewerUi {
    /// Another item is on screen: what belongs to the item before it goes,
    /// and `orientation` is the turn the new one starts with. Open, step
    /// and "the current item was deleted" all come here; what outlives the
    /// item (the open's own state) is [`Self::closed`]'s.
    ///
    /// Every field is named, so one added to [`ViewerUi`] does not compile
    /// here until it is decided. The window's pause of a looping clip is
    /// the clip's own (`ViewerClip::Playing`), so it needs no reset.
    pub(super) fn new_item(&mut self, orientation: quill::media_viewer::ViewerOrientation) {
        let Self {
            state: _,
            extra,
            photo_editor: _,
            zoom,
            frame: _,
            pointer,
            wheel,
            swipe,
            swipe_timer: _,
            clip,
            pip: _,
            video_layer: _,
            reorient,
            hdr,
            album_pin: _,
            pending_seek: _,
            last_activity: _,
            visibility: _,
            controls: _,
            controller: _,
        } = self;
        zoom.reset();
        pointer.end_pan();
        wheel.new_item();
        swipe.new_item();
        hdr.reset();
        clip.clear_error();
        reorient.reset(orientation);
        // The caption's expand state and a photo copy under way are the
        // item's: the item leaving ends both.
        extra.caption.reset();
        extra.copy = Default::default();
    }

    /// The viewer closed: everything that belongs to this open goes (the
    /// per-item state is reset by the next open's [`Self::new_item`]).
    /// Every field is named here too, for the same reason.
    pub(super) fn closed(&mut self) {
        let Self {
            state,
            extra,
            photo_editor: _,
            zoom: _,
            frame: _,
            pointer,
            wheel: _,
            swipe: _,
            swipe_timer,
            clip: _,
            pip: _,
            video_layer: _,
            reorient,
            hdr,
            album_pin: _,
            pending_seek,
            last_activity: _,
            visibility: _,
            controls: _,
            controller,
        } = self;
        // A timestamp link's start belongs to this open: a clip that never
        // played here must not start there the next time it opens.
        *pending_seek = None;
        extra.saved_toast = Default::default();
        // Reopening the same item starts with its caption collapsed, and a
        // photo copy under way is dropped.
        extra.caption = Default::default();
        extra.copy = Default::default();
        state.close();
        // A turned photo is a full-size picture of its own (up to about
        // 20 MB, and as much again on the GPU); opening the next item
        // replaced it, but nothing did until then.
        reorient.reset(Default::default());
        hdr.reset();
        // A pan held or a control rested on when the viewer closed ends
        // with it, and so does the wait for a swipe's end.
        *pointer = Default::default();
        *swipe_timer = Default::default();
        // A controller drag held when the viewer closed ends with it; where
        // the controller rests is kept for the next open.
        controller.release();
    }

    pub(super) fn new() -> Self {
        Self {
            state: MediaViewer::closed(),
            extra: Default::default(),
            photo_editor: Default::default(),
            zoom: ViewerZoom::new(),
            frame: (720.0, 480.0),
            pointer: Default::default(),
            wheel: WheelNav::default(),
            swipe: SwipeNav::default(),
            swipe_timer: Default::default(),
            clip: Default::default(),
            pip: None,
            video_layer: None,
            reorient: Default::default(),
            hdr: Default::default(),
            pending_seek: None,
            last_activity: quill::clock::Instant::now(),
            visibility: Default::default(),
            album_pin: Default::default(),
            controls: Default::default(),
            controller: Default::default(),
        }
    }
}
