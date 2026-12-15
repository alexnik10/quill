// Modified by the Quill project (2026) from gpui-pre-macos 0.3.11 (Apache-2.0):
// a window's link runs only while frames are wanted, and the latest present time per
// display is kept for video pacing. See third_party/gpui-platform-macos/QUILL-CHANGES.md.
//! Frame pacing for macOS windows.
//!
//! Each window is paced by its view's `CADisplayLink` on the main run loop.
//! The link only paces: every frame takes its drawable from the layer and
//! presents it at once. Quill runs the link only while the display should
//! pace frames (`link_pace`) and pauses it in between, so an idle window gets
//! no callbacks. A lone draw comes from the frame waker through this module's
//! dispatch source, with the link paused.

use core_graphics::display::CGDirectDisplayID;
use dispatch2::{
    _dispatch_source_type_data_add, DispatchObject, DispatchQueue, DispatchRetained, DispatchSource,
};
use gpui_platform_apple::display_link::DisplayLink;
use objc2::MainThreadMarker;
use objc2_app_kit::NSView;
use objc2_quartz_core::CACurrentMediaTime;
use gpui_scheduler::Instant;
use std::{
    collections::BTreeMap,
    ffi::c_void,
    sync::{Mutex, PoisonError},
    time::Duration,
};

/// The latest present time per display, as an `Instant` and in host ticks,
/// and the display's refresh period.
type Timing = ((Instant, u64), Option<Duration>);

static TIMINGS: Mutex<BTreeMap<CGDirectDisplayID, Timing>> = Mutex::new(BTreeMap::new());

/// Quill: when the latest frame paced on `display_id` is shown, as an
/// `Instant` and in Mach host ticks, and the display's refresh period, read
/// under one lock so they belong together (`None` before a link first ran
/// there). Video players pull the picture due then; draw spacing can't tell
/// the refresh period apart from a player that skips frames on purpose.
pub fn present_timing(
    display_id: CGDirectDisplayID,
) -> (Option<(Instant, u64)>, Option<Duration>) {
    TIMINGS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&display_id)
        .map_or((None, None), |(present, period)| (Some(*present), *period))
}

/// Quill: record the present time of a link tick on `display_id`: `target`
/// is the tick's `targetTimestamp`.
pub(crate) fn note_present(display_id: CGDirectDisplayID, target: f64, period: Option<Duration>) {
    // The vsync the frame must be ready for, one refresh ahead: what the
    // clock and players time a frame against. The presentation time adds
    // the compositor's latency, which no draw can shorten.
    let ahead = target - CACurrentMediaTime();
    let Some(present) = present_instant(Instant::now(), ahead) else {
        return;
    };
    let frequency = objc2_core_video::CVGetHostClockFrequency();
    let ticks = (target * frequency) as u64;
    TIMINGS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(display_id, ((present, ticks), period));
}

fn present_instant(now: Instant, ahead_secs: f64) -> Option<Instant> {
    let offset = Duration::try_from_secs_f64(ahead_secs.abs()).ok()?;
    if ahead_secs >= 0.0 {
        now.checked_add(offset)
    } else {
        now.checked_sub(offset)
    }
}

/// A window's frame requests: its view's display link while it runs, and a
/// dispatch source that asks for a step on the main queue from any thread.
pub struct WindowFrameSource {
    frame_requests: DispatchRetained<DispatchSource>,
    /// Made on the first start and paused between bursts; it lives as long
    /// as the window.
    link: Option<DisplayLink>,
}

impl WindowFrameSource {
    pub fn new(data: *mut c_void, callback: extern "C" fn(*mut c_void)) -> Self {
        let frame_requests = unsafe {
            let frame_requests = DispatchSource::new(
                &raw const _dispatch_source_type_data_add as *mut _,
                0,
                0,
                Some(DispatchQueue::main()),
            );
            frame_requests.set_context(data);
            frame_requests.set_event_handler_f(callback);
            // Resume before this source can ever be dropped: destroying a
            // suspended dispatch source is undefined behavior (#50875).
            frame_requests.resume();
            frame_requests
        };
        Self {
            frame_requests,
            link: None,
        }
    }

    /// Runs `view`'s display link, making it on the first start. Only the
    /// first start's `callback` is kept.
    pub fn start(
        &mut self,
        view: &NSView,
        main_thread: MainThreadMarker,
        callback: impl Fn() + 'static,
    ) {
        let link = self.link.get_or_insert_with(|| {
            DisplayLink::new_paused(
                main_thread,
                // SAFETY: `DisplayLink` supplies a target implementing `selector`.
                |target, selector| unsafe { view.displayLinkWithTarget_selector(target, selector) },
                callback,
            )
        });
        link.set_paused(false);
    }

    pub fn stop(&mut self) {
        if let Some(link) = &self.link {
            link.set_paused(true);
        }
    }

    /// Drops the view's `CADisplayLink` so the next [`Self::start`] creates a
    /// fresh link bound to the live display after occlusion/sleep/reconnect.
    pub(crate) fn invalidate_link(&mut self) {
        self.link = None;
    }

    /// Quill: whether the display is pacing this window's frames.
    pub fn is_running(&self) -> bool {
        self.link.as_ref().is_some_and(|link| !link.is_paused())
    }

    /// Quill: when the current tick's frame is due on screen, in
    /// `CACurrentMediaTime` seconds.
    pub fn target_timestamp(&self) -> Option<f64> {
        self.link.as_ref().map(DisplayLink::target_timestamp)
    }

    /// Quill: the dispatch source that delivers this window's steps on the
    /// main queue; `merge_data(1)` on it requests one step now, from any
    /// thread.
    pub fn requests(&self) -> DispatchRetained<DispatchSource> {
        self.frame_requests.clone()
    }
}

impl Drop for WindowFrameSource {
    fn drop(&mut self) {
        // Dropping the link invalidates it.
        self.link = None;
        // Cancelling guarantees the event handler never runs again; its
        // context points at the window's native view, which may be
        // deallocated after this.
        self.frame_requests.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_times_can_fall_on_either_side_of_now() {
        let now = Instant::now();
        let ms = Duration::from_millis(8);
        assert_eq!(present_instant(now, 0.008), now.checked_add(ms));
        assert_eq!(present_instant(now, -0.008), now.checked_sub(ms));
        assert_eq!(present_instant(now, f64::NAN), None);
    }
}
