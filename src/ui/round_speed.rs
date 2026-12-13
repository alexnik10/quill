//! The speed pill on a round video message playing with sound (#1586).
//!
//! The speed is the app's voice speed (`PlayersUi::speed`), as in Telegram
//! Desktop, where a video message plays at `voicePlaybackSpeed`, the one
//! voice messages use: picked on a round video it carries to the next one,
//! to voice messages and to the viewer, and back. Only a note playing with
//! sound shows the pill and runs at that speed; the muted autoplay loop
//! always plays at 1× and shows none (tdesktop starts it with no speed).
//! A click steps through `PILL_SPEEDS`; a right click opens the shared
//! speed dial (`QuillApp::speed_dial`), which goes with the pill when the
//! note stops playing with sound or its row leaves the history.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::inline_video::InlineFrame;
use super::video_player::controls::{speed_pill, speed_pill_trigger};
use gpui_kit::*;

/// The pill's id: one round video plays with sound at a time.
pub(super) const SPEED_PILL: &str = "video-note-speed";

impl QuillApp {
    /// Before a history pass: the dial's speed slider, which the rows
    /// (rendered without `&mut`) take for a pill.
    pub(super) fn prepare_speed_pill(&mut self, cx: &mut Context<Self>) {
        self.ensure_speed_slider(cx);
    }

    /// `frame` with its speed pill when it plays with sound (a round video
    /// message clicked, playing or paused); a muted loop gets none.
    pub(super) fn with_speed_pill(
        &self,
        frame: InlineFrame,
        cx: &mut Context<Self>,
    ) -> InlineFrame {
        let Some(slider) = self.viewer.controls.speed.clone().filter(|_| frame.sound) else {
            return frame;
        };
        let shown = self
            .viewer
            .controls
            .speed_preview()
            .unwrap_or(self.players.speed);
        let trigger = speed_pill_trigger((SPEED_PILL, 0usize), shown, cx)
            .on_click(cx.listener(|this, _, _, cx| this.step_round_speed(cx)));
        // The history draws the pill: it redraws as the dial opens or
        // closes, paused too (no frames redraw it then).
        let view = self
            .history_redraw_target()
            .unwrap_or_else(|| cx.entity_id());
        let dial = self.speed_dial_with(slider, SPEED_PILL, trigger, MouseButton::Right, view, cx);
        InlineFrame {
            speed_pill: Some(speed_pill((SPEED_PILL, 2usize), dial).into_any_element()),
            ..frame
        }
    }

    /// A click on the pill: the next of `PILL_SPEEDS`.
    pub(super) fn step_round_speed(&mut self, cx: &mut Context<Self>) {
        let next = quill::viewer_extras::next_pill_speed(self.players.speed);
        self.set_playback_speed(next, cx);
    }
}
