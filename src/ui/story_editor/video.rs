//! A video story in the editor (tdesktop's background `ItemVideo`): the
//! picked clip plays in a loop over its still frame, inside its kept range,
//! turned and flipped with the Transform edits. In Paint it is locked under
//! everything; the lock button beside the canvas unlocks it, which selects
//! it: a drag then moves it, Ctrl+wheel zooms it, and the paint bar shows
//! its trim strip (`video_strip.rs`). A press anywhere else locks it again.
//!
//! The range and volume live in the scene's edits (`MediaEdits::video`),
//! so they are in the draft and the fingerprint; the player and the strip's
//! frames live here, and go with the editor.
#![deny(clippy::indexing_slicing)]

use super::StoryEditor;
use crate::ui::app::QuillApp;
use crate::ui::status_note::StatusNote;
use crate::ui::video_editor_timeline::Frames;
use crate::ui::video_player::{PlayState, Purpose, VideoPlayer, supported};
use gpui_kit::component::button::*;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::story_video::VideoTrim;
use quill::video_edit::VideoSource;
use std::path::PathBuf;

/// Decoded pictures are kept at most this large on their longer side
/// (tdesktop draws story video at 512; the canvas is larger on screen).
const PLAYER_EDGE: u32 = 1280;
/// tdesktop's lock button beside the canvas.
const LOCK_SIZE: f32 = 48.0;

/// Whether the background video takes the pointer in Paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VideoLock {
    Locked,
    /// Unlocked and selected: drags move it, the strip trims it.
    Unlocked,
}

/// The preview loop: none (it could not open or it failed; the still
/// shows), playing, or held still while a trim handle is dragged.
pub(super) enum Playback {
    Off,
    Playing { player: VideoPlayer },
    Held { player: VideoPlayer },
}

impl Playback {
    pub(super) fn player(&self) -> Option<&VideoPlayer> {
        match self {
            Playback::Off => None,
            Playback::Playing { player } | Playback::Held { player } => Some(player),
        }
    }
}

/// A trim strip drag: what the press grabbed and the pointer's offset from
/// it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum StripDrag {
    Idle,
    Holding {
        grab: quill::video_timeline::Grab,
        shift: f32,
    },
}

pub(super) struct StoryVideo {
    pub(super) path: PathBuf,
    pub(super) info: VideoSource,
    pub(super) lock: VideoLock,
    pub(super) playback: Playback,
    /// Where the playhead is, in ms of the clip.
    pub(super) at_ms: i64,
    pub(super) frames: Frames,
    pub(super) drag: StripDrag,
}

impl StoryVideo {
    pub(super) fn new(path: PathBuf, info: VideoSource) -> Self {
        Self {
            path,
            info,
            lock: VideoLock::Locked,
            playback: Playback::Off,
            at_ms: 0,
            frames: Frames::Idle,
            drag: StripDrag::Idle,
        }
    }
}

/// What opening a picked clip read off the UI thread: its probe and the
/// still frame at its start.
pub(super) struct OpenedVideo {
    pub(super) info: VideoSource,
    pub(super) still: image::RgbaImage,
}

/// Probe `path` and cut its first frame. Blocks; call it off the UI thread.
pub(super) fn open_video(path: &std::path::Path) -> Option<OpenedVideo> {
    let info = quill::video_edit::probe_source(path)?;
    let frame = quill::video_edit::render_frame(path, 0, 0, false).ok()?;
    let still = image::open(&frame).ok().map(|image| image.to_rgba8());
    let _ = std::fs::remove_file(&frame);
    Some(OpenedVideo {
        info,
        still: still?,
    })
}

impl StoryEditor {
    /// The kept range, once this is a video story.
    pub(super) fn trim(&self) -> Option<VideoTrim> {
        self.scene.edits.video
    }

    /// The background video is unlocked (and so selected).
    pub(super) fn video_unlocked(&self) -> bool {
        self.video
            .as_ref()
            .is_some_and(|video| video.lock == VideoLock::Unlocked)
    }

    /// The lock button: unlock selects the video (and only it), lock lets
    /// it go.
    pub(super) fn toggle_video_lock(&mut self) {
        let Some(video) = self.video.as_mut() else {
            return;
        };
        video.lock = match video.lock {
            VideoLock::Locked => {
                self.selection.clear();
                VideoLock::Unlocked
            }
            VideoLock::Unlocked => VideoLock::Locked,
        };
    }

    /// A press that did not land on the video locks it again (tdesktop
    /// relocks on deselect).
    pub(super) fn lock_video(&mut self) {
        if let Some(video) = self.video.as_mut() {
            video.lock = VideoLock::Locked;
        }
    }

    /// Turns and mirror for the player, from the Transform edits.
    pub(super) fn video_orientation(&self) -> (u8, bool) {
        (
            (self.scene.edits.angle / 90 % 4) as u8,
            self.scene.edits.flipped,
        )
    }

    /// The player follows a turn or flip.
    pub(super) fn orient_video(&self) {
        let (turns, flipped) = self.video_orientation();
        if let Some(player) = self.video.as_ref().and_then(|v| v.playback.player()) {
            player.set_orientation(turns, flipped);
        }
    }
}

impl QuillApp {
    /// Start the loop of the kept range, from its start, at its volume.
    pub(super) fn start_story_video(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        let (Some(trim), (turns, flipped)) = (editor.trim(), editor.video_orientation()) else {
            return;
        };
        let Some(video) = editor.video.as_mut() else {
            return;
        };
        if !supported() {
            return;
        }
        let duration = Some(video.info.duration_ms as f64 / 1000.0);
        match VideoPlayer::open(
            &video.path,
            Purpose::Inline {
                max_edge: PLAYER_EDGE,
            },
            duration,
            cx,
        ) {
            Ok(player) => {
                player.set_volume(trim.volume as f32);
                player.set_orientation(turns, flipped);
                player.seek(trim.from_ms as f64 / 1000.0);
                player.play();
                player.watch(cx.entity_id());
                video.at_ms = trim.from_ms;
                video.playback = Playback::Playing { player };
            }
            Err(_) => {
                video.playback = Playback::Off;
                self.set_note(StatusNote::error(tr(keys::Q_AV_QUILL_CANT_PLAY_THIS_VIDEO)));
            }
        }
        cx.notify();
    }

    /// Each frame: keep the loop inside the range and the playhead on the
    /// player; ask for the next frame while it plays. A send box in front
    /// pauses it.
    pub(in crate::ui) fn story_video_upkeep(&mut self, cx: &mut Context<Self>) {
        let in_front = self.story_editor_in_front();
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        let Some(trim) = editor.trim() else {
            return;
        };
        let Some(video) = editor.video.as_mut() else {
            return;
        };
        let Playback::Playing { player } = &video.playback else {
            return;
        };
        let player = player.clone();
        if !in_front {
            if player.wants_play() {
                player.pause();
            }
            return;
        }
        match player.state() {
            PlayState::Failed => {
                video.playback = Playback::Off;
                return;
            }
            PlayState::NotOpen => {}
            PlayState::Ended => {
                player.seek(trim.from_ms as f64 / 1000.0);
                video.at_ms = trim.from_ms;
                player.play();
            }
            _ => {
                let at = (player.transport().position * 1000.0).round() as i64;
                if at >= trim.till_ms || at < trim.from_ms.saturating_sub(250) {
                    player.seek(trim.from_ms as f64 / 1000.0);
                    video.at_ms = trim.from_ms;
                } else {
                    video.at_ms = at.clamp(trim.from_ms, trim.till_ms);
                }
                if !player.wants_play() {
                    player.play();
                }
            }
        }
        self.request_animation_tick(30, cx);
    }

    /// The lock button beside the canvas.
    pub(super) fn toggle_story_video_lock(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            editor.toggle_video_lock();
        }
        self.story_strip_reload(cx);
        cx.notify();
    }
}

impl QuillApp {
    /// The playing clip at its place on the canvas, clipped to the canvas
    /// (under the items), and in Paint the lock button beside the canvas's
    /// top-right corner (over them). `area` is the size the canvas is
    /// fitted in; positions are from its top-left.
    pub(super) fn story_video_layer(
        &self,
        area: gpui_kit::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>) {
        let Some(editor) = self.stories.editor.as_deref() else {
            return (None, None);
        };
        let Some(video) = editor.video.as_ref() else {
            return (None, None);
        };
        let view = super::canvas::CanvasView::fit(Bounds::new(Point::default(), area));
        let canvas = view.bounds;
        let media = view.rect(editor.media_rect());
        let picture = video.playback.player().map(|player| {
            div()
                .absolute()
                .left(media.origin.x - canvas.origin.x)
                .top(media.origin.y - canvas.origin.y)
                .w(media.size.width)
                .h(media.size.height)
                .child(
                    crate::ui::video_player::video_frame(player)
                        .object_fit(ObjectFit::Fill)
                        .keep_alive(true),
                )
        });
        let lock = editor.mode.is_paint().then(|| {
            let unlocked = video.lock == VideoLock::Unlocked;
            let label = if unlocked {
                tr(keys::PHOTO_EDITOR_VIDEO_LOCK)
            } else {
                tr(keys::PHOTO_EDITOR_VIDEO_UNLOCK)
            };
            div()
                .absolute()
                .left(canvas.origin.x + canvas.size.width + px(12.))
                .top(canvas.origin.y)
                .size(px(LOCK_SIZE))
                .rounded_full()
                .bg(gpui_kit::black().opacity(0.45))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Button::new("story-editor-video-lock")
                        .icon(if unlocked {
                            gpui_kit::assets::IconName::LockOpen
                        } else {
                            gpui_kit::assets::IconName::Lock
                        })
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(gpui_kit::white())
                                .hover(gpui_kit::white().opacity(0.12))
                                .active(gpui_kit::white().opacity(0.2))
                                .shadow(false),
                        )
                        .tooltip(label)
                        .accessibility_label(label)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_story_video_lock(cx))),
                )
                .into_any_element()
        });
        let picture = div()
            .absolute()
            .left(canvas.origin.x)
            .top(canvas.origin.y)
            .w(canvas.size.width)
            .h(canvas.size.height)
            .rounded(px(12.))
            .overflow_hidden()
            .children(picture)
            .into_any_element();
        (Some(picture), lock)
    }
}
