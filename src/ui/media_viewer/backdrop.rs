//! What the viewer paints behind the media: tdesktop `mediaviewBg`, a dark
//! grey the window shows through a little, and `mediaviewVideoBg`, opaque
//! black, under a video in full screen (`RendererSW::paintBackground`).

use crate::ui::app::QuillApp;
use gpui_kit::{Hsla, black, rgba};

/// tdesktop `mediaviewBg: #222222eb`.
pub(super) const BACKDROP_RGBA: u32 = 0x222222eb;

impl QuillApp {
    pub(in crate::ui) fn viewer_backdrop_color(&self) -> Hsla {
        if self.viewer.extra.video_fullscreen.is_on() {
            black()
        } else {
            rgba(BACKDROP_RGBA).into()
        }
    }
}
