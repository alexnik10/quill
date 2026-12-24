//! A view of a clip: one place it shows, with its own play head.
#![deny(clippy::indexing_slicing)]

use super::super::frame_clock::TickDraw;
use super::{ClipSpec, HeadId, OPENING_FPS, Player, display_of, high_rate, open_gave_up};
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::ChatId;
use quill::sticker_playback::player::{PlayMode, edge_for};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Where a view's clip and head stand.
enum ViewState {
    /// Its clip failed, or none is open.
    Gone,
    /// Its clip's open was asked at `since`.
    Opening {
        since: Instant,
    },
    Open(Open),
}

struct Open {
    head: quill::sticker_playback::player::PlayHead,
    /// The frame it showed last.
    shown: Option<u32>,
    timeline: quill::sticker_playback::player::Timeline,
    /// The display may play the fine grid.
    display_high: bool,
    /// The view plays the fine grid.
    high: bool,
}

/// One place a clip shows, with its own play head.
#[derive(Clone)]
pub(in crate::ui) struct StickerView {
    pub(super) player: Rc<Player>,
    pub(super) spec: Rc<ClipSpec>,
    pub(super) head: HeadId,
    pub(super) mode: PlayMode,
    /// The edge resolved while rendering (box × last scale factor), for
    /// [`Self::frame_now`].
    pub(super) edge: u32,
    /// Frames a second at most.
    pub(super) max_fps: u32,
    /// The window was active when the view was made.
    pub(super) active: bool,
    /// The window it shows in (`None`: the main window).
    pub(super) window: Option<ChatId>,
}

impl StickerView {
    /// The square of `bounds`' longer side, centred on it: frames are
    /// square, and a WebM sticker's square holds its video letterboxed to
    /// the box's shape.
    fn square(bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let side = bounds.size.width.max(bounds.size.height);
        Bounds::new(
            point(
                bounds.origin.x + (bounds.size.width - side) / 2.,
                bounds.origin.y + (bounds.size.height - side) / 2.,
            ),
            size(side, side),
        )
    }

    /// Paint the frame due now into `bounds`, drawn at their size on
    /// this window.
    /// `false`: it has no frame to show yet.
    pub(in crate::ui) fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) -> bool {
        let square = Self::square(bounds);
        self.paint_sized(square, square.size.width, window)
    }

    /// Paint the frame drawn for a `side` wide square into `square`, which
    /// may be larger or smaller: a copy growing or shrinking asks for no
    /// clip of its own.
    pub(in crate::ui) fn paint_sized(
        &self,
        square: Bounds<Pixels>,
        side: Pixels,
        window: &mut Window,
    ) -> bool {
        let edge = edge_for(f32::from(side) * window.scale_factor());
        let active = window.is_window_active() || super::super::frame_clock::assume_active();
        let shown = self.player.frame(
            &self.spec,
            self.head,
            self.mode,
            edge,
            high_rate(self.window, active),
            self.window,
            self.player.now(),
        );
        let Some(image) = shown else {
            return false;
        };
        let _ = window.paint_image(square, square, Corners::default(), image, 0, false);
        true
    }

    /// The frame due now at the edge resolved while rendering, for views
    /// shown as an `img` (panels, the composer).
    pub(in crate::ui) fn frame_now(&self) -> Option<Arc<RenderImage>> {
        self.player.frame(
            &self.spec,
            self.head,
            self.mode,
            self.edge,
            high_rate(self.window, self.active),
            self.window,
            self.player.now(),
        )
    }

    /// The first frame of its clip at this size, exactly: `None` until that
    /// clip drew it. While it opens, [`Self::frame_now`] shows another
    /// size's picture, which must not be kept as this one's.
    pub(super) fn first_frame(&self) -> Option<Arc<RenderImage>> {
        let image = self.frame_now()?;
        let inner = self.player.inner.try_borrow().ok()?;
        let clip = inner.clips.get(&self.spec.key(self.edge))?;
        matches!(&clip.shown, Some((0, own)) if Arc::ptr_eq(own, &image)).then_some(image)
    }

    /// Whether its one-shot is over, by the head's own rule
    /// ([`head::over`]): the last paint showed the frame it rests on. `None`
    /// before its first frame, and while its clip is not open.
    pub(in crate::ui) fn ended(&self) -> Option<bool> {
        let inner = self.player.inner.try_borrow().ok()?;
        let ViewState::Open(open) = self.state(&inner) else {
            return None;
        };
        open.head.started().then(|| {
            let hz = display_of(self.window).hz;
            quill::sticker_playback::player::head::over(
                open.head.pos(),
                open.timeline,
                open.high,
                hz,
            )
        })
    }

    fn state(&self, inner: &super::Inner) -> ViewState {
        let key = self.spec.key(self.edge);
        // The clip drawn at the painted size, else the one asked for while
        // rendering.
        let clip = inner
            .clips
            .iter()
            .filter(|(other, _)| self.spec.same_file(other))
            .max_by_key(|(_, clip)| clip.used)
            .map(|(_, clip)| clip);
        let Some(timeline) = clip.and_then(|clip| clip.timeline()) else {
            return match clip.and_then(|clip| clip.pending_since()) {
                Some(since) => ViewState::Opening { since },
                None => ViewState::Gone,
            };
        };
        let head = inner.heads.get(&(self.head, key.file));
        // A clip held to its file's rate still ticks at the display's, so
        // each of its frames stays up for the same number of refreshes.
        let display_high = high_rate(self.window, self.active);
        ViewState::Open(Open {
            head: head.map(|head| head.state).unwrap_or_default(),
            shown: head.and_then(|head| head.shown),
            timeline,
            display_high,
            high: display_high && !self.player.engine.coarse(&key),
        })
    }

    /// Frames a second it needs now (0: it rests).
    pub(in crate::ui) fn fps(&self) -> u32 {
        let Ok(inner) = self.player.inner.try_borrow() else {
            return 0;
        };
        let open = match self.state(&inner) {
            ViewState::Gone => return 0,
            // An open that outlived its give-up is not ticked for: the pump
            // redraws when the engine answers it (`Player::settle_opens`).
            ViewState::Opening { since } if open_gave_up(since, self.player.now()) => return 0,
            ViewState::Opening { .. } => return OPENING_FPS.min(self.max_fps),
            ViewState::Open(open) => open,
        };
        let timeline = open.timeline;
        let hz = display_of(self.window).hz;
        let pick = match self.mode {
            PlayMode::At(_) => quill::sticker_playback::player::head::pick(
                Duration::ZERO,
                self.mode,
                timeline,
                open.high,
                hz,
            ),
            _ => {
                let mut head = open.head;
                head.advance(self.player.now(), self.mode, timeline, open.high, hz)
            }
        };
        match pick {
            Some(pick) if pick.animating => {
                (timeline.tick_fps(open.display_high).ceil() as u32).clamp(1, self.max_fps.max(1))
            }
            _ => 0,
        }
    }

    /// Whether painting it in `draw` would show another frame than it
    /// shows, so a frame clock tick needs to draw it.
    pub(in crate::ui) fn changes_in(&self, draw: TickDraw) -> bool {
        let Ok(inner) = self.player.inner.try_borrow() else {
            return true;
        };
        match self.state(&inner) {
            ViewState::Gone => false,
            ViewState::Opening { since } => !open_gave_up(since, self.player.now()),
            ViewState::Open(open) => self.open_changes(&open, draw),
        }
    }

    /// Whether its clip is open and it shows the same frame in `draw`, the
    /// one thing that lets a tick skip what is drawn with it: an opening
    /// or gone view needs its draws for what comes next.
    pub(in crate::ui) fn plays_on(&self, draw: TickDraw) -> bool {
        let Ok(inner) = self.player.inner.try_borrow() else {
            return false;
        };
        match self.state(&inner) {
            ViewState::Open(open) => !self.open_changes(&open, draw),
            _ => false,
        }
    }

    fn open_changes(&self, open: &Open, draw: TickDraw) -> bool {
        let at = match draw {
            TickDraw::On(at) => at,
            TickDraw::Within(ahead) => self.player.now() + ahead,
        };
        open.head.changes_at(
            at,
            open.shown,
            self.mode,
            open.timeline,
            open.high,
            display_of(self.window).hz,
        )
    }

    /// When its clip's first frame arrived (at any size), the clip's
    /// readiness for an effect that picks among ready clips.
    pub(in crate::ui) fn ready_at(&self) -> Option<Instant> {
        let inner = self.player.inner.try_borrow().ok()?;
        inner
            .clips
            .iter()
            .filter(|(key, _)| self.spec.same_file(key))
            .filter_map(|(_, clip)| clip.ready_at)
            .min()
    }

    /// How far its head played and the clip's length, once its first
    /// frame showed.
    pub(in crate::ui) fn progress(&self) -> Option<(Duration, Duration)> {
        let inner = self.player.inner.try_borrow().ok()?;
        let head = &inner.heads.get(&(self.head, self.spec.file.0))?.state;
        if !head.started() {
            return None;
        }
        let total = inner
            .clips
            .iter()
            .filter(|(key, _)| self.spec.same_file(key))
            .find_map(|(_, clip)| clip.timeline())?
            .duration();
        Some((head.pos(), total))
    }
}

#[cfg(test)]
impl super::Player {
    /// Take `file`'s frames away again (a test without the file).
    pub(in crate::ui) fn remove_fixture(&self, file: i32) {
        if let Ok(mut fixtures) = self.fixtures.try_borrow_mut() {
            fixtures.remove(&file);
        }
    }
}

#[cfg(test)]
impl super::Player {
    /// Close `file`'s clips, at every size, as a long rest would.
    pub(in crate::ui) fn close_file(&self, file: i32) {
        let Ok(mut inner) = self.inner.try_borrow_mut() else {
            return;
        };
        let keys: Vec<_> = inner
            .clips
            .keys()
            .filter(|k| k.file == file)
            .copied()
            .collect();
        for key in &keys {
            inner.clips.remove(key);
            self.engine.close(key);
        }
    }

    /// The frame `head` of `file` showed last.
    pub(in crate::ui) fn head_shown(&self, head: super::HeadId, file: i32) -> Option<u32> {
        let inner = self.inner.try_borrow().ok()?;
        inner.heads.get(&(head, file))?.shown
    }
}
