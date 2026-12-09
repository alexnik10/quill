//! A round video recorded into the story (tdesktop's caption-bar round
//! button): the camera records like a video message, the circle shows
//! where the clip lands, and the finished clip becomes a round video item
//! at the canvas's top right that loops with its sound.
#![deny(clippy::indexing_slicing)]

use super::StoryEditor;
use super::clips::{CutClip, cut_clip};
use crate::ui::app::QuillApp;
use crate::ui::recording_state::CaptureFor;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::*;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::story_scene::{CANVAS_WIDTH, Item, ItemKind, Placement, SceneFile, VideoItem};
use std::path::PathBuf;

/// tdesktop's round item: 43 % of the canvas wide, 16 dp from the right
/// and 72 dp from the top, a dp being a 360th of the canvas width.
const ROUND_SHARE: f64 = 0.43;
const ROUND_RIGHT_DP: f64 = 16.0;
const ROUND_TOP_DP: f64 = 72.0;

/// Where a new round video sits: its centre and side, in canvas pixels.
pub(super) fn round_spot() -> ((f64, f64), f64) {
    let side = (CANVAS_WIDTH * ROUND_SHARE).floor();
    let dp = CANVAS_WIDTH / 360.0;
    (
        (
            CANVAS_WIDTH - side / 2.0 - ROUND_RIGHT_DP * dp,
            ROUND_TOP_DP * dp + side / 2.0,
        ),
        side,
    )
}

impl StoryEditor {
    /// The round button shows on a photo story only (a video story has
    /// its own sound and picture).
    pub(super) fn takes_round(&self) -> bool {
        self.video.is_none()
    }

    /// A recorded round video placed at the top right.
    pub(super) fn place_round(&mut self, path: PathBuf, clip: CutClip) {
        let file = SceneFile(path.to_string_lossy().into_owned());
        let duration_ms = clip.info().duration_ms;
        let has_audio = clip.info().has_audio;
        let ((x, y), side) = round_spot();
        let kind = ItemKind::Video(VideoItem {
            file: file.clone(),
            duration_ms,
            round: true,
            background: false,
            locked: false,
            has_audio,
            from_ms: 0,
            till_ms: duration_ms,
            volume: 1.0,
        });
        self.enter_paint();
        let number = self.scene.add(Item {
            placement: Placement::centered(x, y, side, 1.0, 0.0),
            kind,
        });
        self.select(number);
        self.keep_clip(file, clip);
        self.trim_cache();
    }
}

impl QuillApp {
    /// A round video for the story is recording, or its camera opening.
    pub(super) fn story_round_recording(&self) -> bool {
        self.recording.purpose() == Some(CaptureFor::StoryEditor)
            || self.recording.opening_for(CaptureFor::StoryEditor)
    }

    /// The round button: start the camera.
    pub(super) fn start_story_round(&mut self, cx: &mut Context<Self>) {
        let takes = self
            .stories
            .editor
            .as_deref()
            .is_some_and(StoryEditor::takes_round);
        if !takes || self.recording_busy() {
            return;
        }
        self.with_capture_access(
            true,
            |this, cx| this.start_video_capture(CaptureFor::StoryEditor, false, cx),
            cx,
        );
    }

    /// The editor or its composer went: a round recording for it stops.
    pub(in crate::ui) fn end_story_round(&mut self, cx: &mut Context<Self>) {
        if self.story_round_recording() {
            self.cancel_recording(cx);
        }
    }

    /// Done, or the 60 s limit: finish the clip and put it on the canvas.
    /// `true` when the recording was the story's.
    pub(in crate::ui) fn finish_story_round(&mut self, cx: &mut Context<Self>) -> bool {
        if self.recording.purpose() != Some(CaptureFor::StoryEditor) {
            return false;
        }
        let Some(capture) = self.recording.take_video() else {
            return true;
        };
        self.sync_voice_action();
        let asked = self.stories.composer.id;
        self.run_off_ui_scoped_then(
            move || {
                let draft = capture.finish().ok()?;
                let clip = cut_clip(&draft.path)?;
                Some((draft.path, clip))
            },
            move |this, finished, cx| {
                let editor = this
                    .stories
                    .editor
                    .as_deref_mut()
                    .filter(|editor| editor.composer_id == asked);
                match (editor, finished) {
                    (Some(editor), Some((path, clip))) => editor.place_round(path, clip),
                    (Some(_), None) => {
                        this.set_note(StatusNote::error(tr(keys::STORY_ROUND_FAILED)))
                    }
                    (None, Some((path, _))) => {
                        let _ = std::fs::remove_file(path);
                    }
                    (None, None) => {}
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
        true
    }

    /// While the round video records: the camera circle where the clip
    /// will land, over the canvas.
    pub(super) fn story_round_preview(
        &mut self,
        area: gpui_kit::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.story_round_recording() {
            return None;
        }
        let circle = self.round_record_overlay(cx)?;
        let view = super::canvas::CanvasView::fit(Bounds::new(Point::default(), area));
        let ((x, y), _) = round_spot();
        let center = view.at((x, y));
        Some(
            div()
                .absolute()
                .left(center.x)
                .top(center.y)
                .child(
                    div()
                        .absolute()
                        .left(px(-crate::ui::round_record::EXTENT_SIDE / 2.))
                        .top(px(-crate::ui::round_record::EXTENT_SIDE / 2.))
                        .child(circle),
                )
                .into_any_element(),
        )
    }

    /// The bar while the round video records: Cancel and Done.
    pub(super) fn story_round_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .h(px(48.))
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .rounded(px(24.))
            .bg(gpui_kit::black().opacity(0.55))
            .child(
                Button::new("story-round-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.end_story_round(cx))),
            )
            .child(div().text_sm().child(tr(keys::IN_DLG_VIDEO_MESSAGE)))
            .child(
                Button::new("story-round-done")
                    .label(tr(keys::BOX_DONE))
                    .primary()
                    .disabled(self.recording.video().is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.finish_story_round(cx);
                    })),
            )
            .into_any_element()
    }
}
