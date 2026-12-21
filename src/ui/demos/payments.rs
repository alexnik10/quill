//! Screenshot demos: payments.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::demo::seed_ready_media_session;
use crate::ui::demos::video_fixtures::apply_ready_video_viewer;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use std::sync::atomic::Ordering;

register_demos![
    DemoSpec::ready(
        "ready-video-pip",
        seed_ready_media_session,
        "screenshot demo — in-viewer video playback"
    )
    .setup(|app, window, cx| app.demo_video_playback(VideoPlaybackDemo::VideoPip, window, cx)),
    DemoSpec::ready(
        "ready-video-controls",
        seed_ready_media_session,
        "screenshot demo — the viewer's video controller"
    )
    .setup(|app, window, cx| app.demo_video_playback(VideoPlaybackDemo::Controls, window, cx)),
    DemoSpec::ready(
        "ready-video-speed",
        seed_ready_media_session,
        "screenshot demo — the viewer's speed popover"
    )
    .setup(|app, window, cx| app.demo_video_playback(VideoPlaybackDemo::Speed, window, cx)),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum VideoPlaybackDemo {
    VideoPip,
    /// The controller with the pointer over the scrubber (thumb and time
    /// bubble) at 1.5×.
    Controls,
    /// The speed popover open.
    Speed,
}

impl QuillApp {
    fn demo_video_playback(
        &mut self,
        demo: VideoPlaybackDemo,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_demo_matrix_env(cx);
        if let Some(session) = self.demo_session.as_mut() {
            self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
            apply_ready_video_viewer(session, &self.demo_ui.sink, &self.demo_ui.seq);
            // `QUILL_DEMO_SECRET_CHAT=1`: the clip's chat is a secret chat,
            // whose clips never go to Picture-in-Picture.
            if std::env::var("QUILL_DEMO_SECRET_CHAT").is_ok_and(|v| v == "1")
                && let Some(chat) = session.chats.get_mut(&11)
            {
                chat.kind = quill::telegram::envelope::ChatKind::Secret {
                    secret_chat_id: 9,
                    user_id: quill::ids::UserId(11),
                };
            }
        }
        // The Media seed plus a downloaded 12 s video (204, "Demo clip",
        // file 96), played by the viewer's player. Under
        // `QUILL_DEMO_CAPTURE` the player shows a still first picture
        // decoded synchronously (at most 2 s), so the capture is
        // deterministic; otherwise (or with `QUILL_DEMO_REAL_PLAYER=1`,
        // to capture real playback and seeks) it really plays (with sound).
        self.open_media_viewer(ChatId(11), MessageId(204), cx);
        if let Some(player) = self.viewer.clip.player() {
            // A seek there and back: the picture shown is the decoded
            // first one, after the seek path ran.
            player.seek(5.0);
            player.seek(0.0);
        }
        self.set_note(StatusNote::silent(
            "screenshot demo — in-viewer video playback",
        ));
        match demo {
            VideoPlaybackDemo::VideoPip => {
                let scope = self.windows.scope;
                self.defer_screen(cx, move |this, cx| {
                    this.in_window_scope(scope, cx, |this, cx| this.open_video_pip(cx));
                });
            }
            VideoPlaybackDemo::Controls => {
                self.set_playback_speed(1.5, cx);
                let hover = std::env::var("QUILL_DEMO_HOVER_FRACTION")
                    .ok()
                    .and_then(|v| v.parse::<f32>().ok())
                    .map_or(0.42, |f| f.clamp(0.0, 1.0));
                self.viewer.controls.hover = Some(hover);
            }
            VideoPlaybackDemo::Speed => {
                self.set_playback_speed(1.5, cx);
                self.viewer.controls.demo_speed_open = true;
            }
        }
    }
}
