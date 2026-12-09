//! The background video's trim strip in Paint's top bar (tdesktop
//! `VideoItemTimeline` with `trimOnly`): the clip's frames, the kept range
//! between two handles, the playhead, and the range as text. Dragging a
//! handle trims (the picture holds on that edge), dragging inside scrubs,
//! a press outside moves the whole window there. The pointer rules are
//! `quill::video_timeline::Timeline`'s.
#![deny(clippy::indexing_slicing)]

use super::video::{Playback, StripDrag};
use crate::ui::app::QuillApp;
use crate::ui::video_editor_timeline::{Frames, StripFrame};
use gpui_kit::*;
use quill::story_video::{MAX_LENGTH_MS, VideoTrim};
use quill::video_edit::{VideoEdits, format_clock};
use quill::video_timeline::{GRIP_HEIGHT, GRIP_WIDTH, Grab, HANDLE_WIDTH, Moved, Timeline};

/// The strip with its handles (tdesktop's story timeline is 48 high with a
/// 32 px strip).
pub(super) const STRIP_WIDTH: f32 = 280.0;
const STRIP_HEIGHT: f32 = 32.0;
const RADIUS: f32 = 6.0;
const PLAYHEAD: f32 = 3.0;
/// tdesktop `kMinSelection`.
const MIN_SELECTION_MS: i64 = 100;
/// The strip's pictures are cut twice as tall, for HiDPI screens.
const FRAME_HEIGHT: u32 = 64;

/// The timeline for a trim on a clip of `duration` ms.
fn timeline(duration: i64, trim: VideoTrim) -> Timeline {
    let edits = VideoEdits {
        from_ms: trim.from_ms,
        till_ms: trim.till_ms,
        cover_ms: trim.from_ms,
        ..VideoEdits::full(duration)
    };
    Timeline {
        width: STRIP_WIDTH,
        ..Timeline::new(duration, MAX_LENGTH_MS, MIN_SELECTION_MS, &edits)
    }
}

/// When to cut the strip's frames: as many as fit at the strip's height.
fn frame_times(duration: i64, width: u32, height: u32) -> Vec<i64> {
    let strip = STRIP_WIDTH - HANDLE_WIDTH * 2.0;
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let each = (STRIP_HEIGHT * width as f32 / height as f32).max(1.0);
    let count = ((strip / each).ceil() as usize).clamp(1, quill::video_timeline::MAX_FRAMES);
    (0..count)
        .map(|i| ((i as f64 + 0.5) * duration as f64 / count as f64).round() as i64)
        .collect()
}

impl QuillApp {
    /// Cut the strip's frames once, when the strip first shows.
    pub(super) fn story_strip_reload(&mut self, cx: &mut Context<Self>) {
        let Some(video) = self
            .stories
            .editor
            .as_deref()
            .and_then(|editor| editor.video.as_ref())
        else {
            return;
        };
        if !matches!(video.frames, Frames::Idle) {
            return;
        }
        let times = frame_times(video.info.duration_ms, video.info.width, video.info.height);
        let source = video.path.clone();
        let count = times.len();
        let task = self.spawn_scoped(cx, async move |this, cx| {
            for (index, at) in times.into_iter().enumerate() {
                let source = source.clone();
                let frame = cx
                    .background_spawn(async move {
                        let path = quill::video_edit::render_strip_frame(&source, at, FRAME_HEIGHT)
                            .ok()?;
                        let still = crate::ui::video_editor::load_still(&path);
                        let _ = std::fs::remove_file(path);
                        still
                    })
                    .await;
                let landed = this.update(cx, |this, cx| {
                    let Some(video) = this
                        .stories
                        .editor
                        .as_deref_mut()
                        .and_then(|editor| editor.video.as_mut())
                    else {
                        return false;
                    };
                    let frame =
                        frame.map_or(StripFrame::Failed, |image| StripFrame::Cut(image.into()));
                    video.frames.land(index, frame, index + 1 == count);
                    cx.notify();
                    true
                });
                if !matches!(landed, Ok(true)) {
                    return;
                }
            }
        });
        if let Some(video) = self
            .stories
            .editor
            .as_deref_mut()
            .and_then(|editor| editor.video.as_mut())
        {
            video.frames = Frames::Cutting {
                width: STRIP_WIDTH,
                frames: (0..count).map(|_| StripFrame::Empty).collect(),
                task,
            };
        }
    }

    fn story_strip_timeline(&self) -> Option<Timeline> {
        let editor = self.stories.editor.as_deref()?;
        Some(timeline(
            editor.video.as_ref()?.info.duration_ms,
            editor.trim()?,
        ))
    }

    fn story_strip_press(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(line) = self.story_strip_timeline() else {
            return;
        };
        let grab = line.grab_at(x);
        let shift = line.grab_shift(grab, x);
        let Some(video) = self
            .stories
            .editor
            .as_deref_mut()
            .and_then(|editor| editor.video.as_mut())
        else {
            return;
        };
        video.drag = StripDrag::Holding { grab, shift };
        if let Playback::Playing { player } = &video.playback {
            let player = player.clone();
            player.pause();
            video.playback = Playback::Held { player };
        }
        self.story_strip_drag(x, cx);
    }

    fn story_strip_drag(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(mut line) = self.story_strip_timeline() else {
            return;
        };
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        let Some(video) = editor.video.as_mut() else {
            return;
        };
        let StripDrag::Holding { grab, shift } = video.drag else {
            return;
        };
        // Inside the range a drag scrubs; tdesktop's cover pick is a seek
        // here (a story has no cover).
        let moved = line.drag(grab, x - shift);
        let show = match moved {
            Moved::Nothing => return,
            Moved::Trim(edge) => edge,
            Moved::Cover(at) => at,
        };
        if let Some(trim) = editor.scene.edits.video.as_mut() {
            trim.from_ms = line.from;
            trim.till_ms = line.till;
        }
        video.at_ms = show;
        if let Some(player) = video.playback.player() {
            player.seek(show as f64 / 1000.0);
        }
        cx.notify();
    }

    /// The press ended: the loop plays again, from the scrubbed spot or
    /// the range's start.
    fn story_strip_release(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        let Some(trim) = editor.trim() else {
            return;
        };
        let Some(video) = editor.video.as_mut() else {
            return;
        };
        let StripDrag::Holding { grab, .. } = video.drag else {
            return;
        };
        video.drag = StripDrag::Idle;
        let resume = match grab {
            Grab::Head => video.at_ms.clamp(trim.from_ms, trim.till_ms),
            Grab::Left | Grab::Right | Grab::Window => trim.from_ms,
        };
        if let Playback::Held { player } = &video.playback {
            let player = player.clone();
            player.seek(resume as f64 / 1000.0);
            player.play();
            video.at_ms = resume;
            video.playback = Playback::Playing { player };
        }
        cx.notify();
    }

    /// The strip, when the video is unlocked in Paint.
    pub(super) fn story_editor_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.stories.editor.as_deref()?;
        if !editor.video_unlocked() || !editor.mode.is_paint() {
            return None;
        }
        let video = editor.video.as_ref()?;
        let trim = editor.trim()?;
        let line = timeline(video.info.duration_ms, trim);
        let pictures = video.frames.pictures();
        let at = video.at_ms;
        let label = if trim.length_ms() >= video.info.duration_ms {
            format_clock(trim.length_ms())
        } else {
            format!(
                "{} – {}",
                format_clock(trim.from_ms),
                format_clock(trim.till_ms)
            )
        };
        let app = cx.entity().downgrade();
        let strip = canvas(
            move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                paint_strip(bounds, &line, &pictures, at, window);
                window.set_cursor_style(CursorStyle::ResizeLeftRight, &hitbox);
                let origin = bounds.origin.x;
                let down = app.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        let x = f32::from(event.position.x - origin);
                        let _ = down.update(cx, |this, cx| this.story_strip_press(x, cx));
                    }
                });
                let moved = app.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.pressed_button == Some(MouseButton::Left)
                    {
                        let x = f32::from(event.position.x - origin);
                        let _ = moved.update(cx, |this, cx| this.story_strip_drag(x, cx));
                    }
                });
                let up = app.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        let _ = up.update(cx, |this, cx| this.story_strip_release(cx));
                    }
                });
            },
        )
        .w(px(STRIP_WIDTH))
        .h(px(STRIP_HEIGHT));
        Some(
            div()
                .debug_selector(|| "story-editor-trim".into())
                .flex()
                .items_center()
                .gap_2()
                .child(strip)
                .child(
                    div()
                        .text_xs()
                        .text_color(gpui_kit::white().opacity(0.8))
                        .child(label),
                )
                .into_any_element(),
        )
    }
}

fn paint_strip(
    bounds: Bounds<Pixels>,
    line: &Timeline,
    pictures: &[Option<std::sync::Arc<RenderImage>>],
    at: i64,
    window: &mut Window,
) {
    let (left, width) = line.strip();
    let top = bounds.origin.y;
    let height = bounds.size.height;
    let x = |value: f32| bounds.origin.x + px(value);
    let inner = Bounds::new(point(x(left), top), size(px(width), height));
    window.paint_quad(fill(inner, gpui_kit::white().opacity(0.1)));
    let each = width / pictures.len().max(1) as f32;
    window.with_content_mask(Some(ContentMask::rect(inner)), |window| {
        for (index, picture) in pictures.iter().enumerate() {
            let Some(picture) = picture else {
                continue;
            };
            let slot = Bounds::new(
                point(x(left + each * index as f32), top),
                size(px(each.ceil()), height),
            );
            let _ = window.paint_image(slot, slot, Corners::default(), picture.clone(), 0, false);
        }
    });
    let (from, till) = (line.x_at(line.from), line.x_at(line.till));
    let dim = gpui_kit::black().opacity(0.6);
    window.paint_quad(fill(
        Bounds::new(
            point(x(left), top),
            size(px((from - left).max(0.0)), height),
        ),
        dim,
    ));
    window.paint_quad(fill(
        Bounds::new(
            point(x(till), top),
            size(px((left + width - till).max(0.0)), height),
        ),
        dim,
    ));
    let frame = Bounds::new(
        point(x(from - HANDLE_WIDTH), top),
        size(px(till - from + HANDLE_WIDTH * 2.0), height),
    );
    window.paint_quad(quad(
        frame,
        Corners::all(px(RADIUS)),
        transparent_black(),
        Edges {
            top: px(GRIP_WIDTH),
            bottom: px(GRIP_WIDTH),
            left: px(HANDLE_WIDTH),
            right: px(HANDLE_WIDTH),
        },
        gpui_kit::white(),
        BorderStyle::Solid,
    ));
    let middle = top + (height - px(GRIP_HEIGHT)) / 2.0;
    for grip in [from - HANDLE_WIDTH / 2.0, till + HANDLE_WIDTH / 2.0] {
        window.paint_quad(fill(
            Bounds::new(
                point(x(grip - GRIP_WIDTH / 2.0), middle),
                size(px(GRIP_WIDTH), px(GRIP_HEIGHT)),
            ),
            gpui_kit::black().opacity(0.5),
        ));
    }
    let head = line.x_at(at).clamp(from, (till - PLAYHEAD).max(from));
    window.paint_quad(quad(
        Bounds::new(
            point(x(head), top - px(2.0)),
            size(px(PLAYHEAD), height + px(4.0)),
        ),
        Corners::all(px(PLAYHEAD / 2.0)),
        gpui_kit::white(),
        px(1.0),
        gpui_kit::black().opacity(0.3),
        BorderStyle::Solid,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_strip_keeps_at_most_a_minute_and_at_least_a_tenth_of_a_second() {
        let long = timeline(
            120_000,
            VideoTrim {
                from_ms: 0,
                till_ms: 120_000,
                volume: 1.0,
            },
        );
        assert_eq!(long.till - long.from, MAX_LENGTH_MS);
        let mut short = timeline(5_000, VideoTrim::opening(5_000));
        short.drag(Grab::Right, 0.0);
        assert!(short.till - short.from >= MIN_SELECTION_MS);
    }

    #[test]
    fn frames_fill_the_strip_at_the_clip_aspect() {
        let wide = frame_times(10_000, 1920, 1080);
        let tall = frame_times(10_000, 1080, 1920);
        assert!(tall.len() > wide.len());
        assert!(wide.iter().all(|at| (0..10_000).contains(at)));
    }
}
