//! The slices each window owns: its conversation, its composer and the
//! media panel's layer, as a chat window hosts the same history widget the
//! main window does. `Slices::window` holds those of the window whose state
//! is in place (`chat_window::slot`), so the code that reads them serves
//! every window.

use super::super::anim_layer::{AnimationLayer, Layer};
use super::super::app::QuillApp;
use super::super::media_viewer::ViewerCover;
use super::{AppSlice, SliceKind, SliceParts};
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::ChatId;
use quill::style::{Shape, Situation, Style};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// The header slice's height before its first measure: one bar.
const FIRST_TOP_HEIGHT: f32 = 48.;

/// A value kept between frames that is handed out by clone (a shared
/// pointer): a `Cell`, so no borrow can be held.
#[derive(Default)]
pub(in crate::ui) struct Kept<T>(Cell<T>);

impl<T: Default + Clone + PartialEq> Kept<T> {
    pub(in crate::ui) fn peek(&self) -> T {
        let value = self.0.take();
        self.0.set(value.clone());
        value
    }

    /// Keep `value`; whether it differs from the one before.
    pub(in crate::ui) fn changed_to(&self, value: T) -> bool {
        self.0.replace(value.clone()) != value
    }
}

/// What a window's render did with its conversation since the last
/// `history_drawn`.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ConversationFrame {
    /// The conversation slot was not part of the render.
    #[default]
    Absent,
    /// The slot was drawn from its cached slice.
    Replayed,
    /// The conversation slice rendered.
    Rendered,
}

#[derive(Default)]
pub(in crate::ui) struct WindowSlices {
    pub(super) conversation: Option<SliceParts>,
    /// The header and the bars above the history, when they float over it
    /// (Floating): its own slice and layer, so a typing peer's dots or a
    /// title's emoji status redraw the header and not the history.
    pub(super) header: Option<SliceParts>,
    pub(super) composer: Option<Entity<AppSlice>>,
    /// The media panel's layer: over the composer, whose slice draws the
    /// panel, or the selector, which the window draws.
    pub(super) panel: Option<SliceParts>,
    /// The composer's height as laid out last time: a cached slice's box
    /// is sized before its content renders, so the slot takes the measured
    /// height (a change redraws the slot next frame).
    pub(super) composer_height: Rc<Cell<Pixels>>,
    /// The header slice's height as laid out last time, as
    /// `composer_height` is the composer's.
    pub(super) top_height: Rc<Cell<Pixels>>,
    /// The window's content width as its last render measured it: what
    /// `QuillApp::chrome` reads for this window (a measurement cache, as
    /// `composer_height` is).
    pub(in crate::ui) width: Cell<Pixels>,
    /// Device pixels to one of the window's, as its last render had it; 0
    /// before that. A style file's lengths are rounded for it.
    pub(in crate::ui) scale: Cell<f32>,
    /// The last shape [`Self::scaled_shape`] made.
    scaled: Kept<Option<ScaledShape>>,
    /// The chrome the window's frame resolved (`note_window_width`); every
    /// part of the frame reads this one.
    pub(in crate::ui) chrome: Kept<quill::layout_style::Chrome>,
    /// What the window's last render did with the conversation.
    conversation_frame: Cell<ConversationFrame>,
    /// The composer height the rows are drawn against (`composer_glide`);
    /// `None` until the column first follows it.
    composer_glide: Cell<Option<super::composer_glide::ComposerGlide>>,
    /// Floating's chat switch (`chat_switch`).
    pub(super) chat_switch: super::super::page_cross::PageStage<ChatId>,
    /// A screen reader (or another accessibility client) reads this window:
    /// its history rows report the accessibility focus. Each window's
    /// frame writes its own (`per_window_upkeep`).
    pub(in crate::ui) a11y_active: Cell<bool>,
    /// The window's media viewer as it fades in over these views
    /// (`media_viewer::cover`).
    pub(in crate::ui) viewer_cover: Cell<ViewerCover>,
}

/// A style's values in whole device pixels of one window.
#[derive(Clone, PartialEq)]
struct ScaledShape {
    style: u64,
    at: Situation,
    scale: f32,
    shape: Arc<Shape>,
}

impl WindowSlices {
    /// `style`'s values for `at` in this window's device pixels. Made once
    /// for a style, situation and scale; after that it is a comparison and
    /// a shared pointer.
    pub(in crate::ui) fn scaled_shape(&self, style: &Style, at: Situation) -> Arc<Shape> {
        let scale = self.scale.get();
        if let Some(made) = self.scaled.peek()
            && (made.style, made.at, made.scale) == (style.number(), at, scale)
        {
            return made.shape;
        }
        let shape = style.shape_at_scale(at, scale);
        self.scaled.changed_to(Some(ScaledShape {
            style: style.number(),
            at,
            scale,
            shape: shape.clone(),
        }));
        shape
    }

    /// The slices of `window` (`None`: the main window).
    pub(in crate::ui) fn new(window: Option<ChatId>, cx: &mut Context<QuillApp>) -> Self {
        let app = cx.entity().downgrade();
        let layer = Layer::default();
        let conversation = SliceParts {
            slice: cx.new(|_| AppSlice::new(app.clone(), SliceKind::Conversation, window)),
            painter: cx.new(|_| AnimationLayer::new(layer.clone(), app.clone(), window)),
            layer,
        };
        let layer = Layer::default();
        let header = SliceParts {
            slice: cx.new(|_| AppSlice::new(app.clone(), SliceKind::Header, window)),
            painter: cx.new(|_| AnimationLayer::new(layer.clone(), app.clone(), window)),
            layer,
        };
        let composer = cx.new(|_| AppSlice::new(app.clone(), SliceKind::Composer, window));
        let layer = Layer::default();
        let panel = SliceParts {
            slice: composer.clone(),
            painter: cx.new(|_| AnimationLayer::new(layer.clone(), app.clone(), window)),
            layer,
        };
        let slices = Self {
            conversation: Some(conversation),
            header: Some(header),
            composer: Some(composer),
            panel: Some(panel),
            ..Self::default()
        };
        // A bar's height until the header is measured, so the first frame
        // does not jump.
        slices.top_height.set(px(FIRST_TOP_HEIGHT));
        slices
    }

    /// Start at `height`, as the composer's box until it is measured.
    pub(in crate::ui) fn with_composer_height(self, height: Pixels) -> Self {
        self.composer_height.set(height);
        self
    }

    /// As the window renders: whether the conversation rendered since its
    /// last render, or that render showed none. A conversation replayed
    /// from its cache still shows its clips: only one that rendered (or a
    /// frame without one) and swept no player orphans them.
    pub(in crate::ui) fn history_drawn(&self) -> bool {
        self.conversation_frame.take() != ConversationFrame::Replayed
    }

    /// The window's render laid out the conversation slot.
    pub(in crate::ui) fn mark_conversation_shown(&self) {
        if self.conversation_frame.get() == ConversationFrame::Absent {
            self.conversation_frame.set(ConversationFrame::Replayed);
        }
    }

    /// The conversation slice rendered.
    pub(in crate::ui) fn mark_conversation_rendered(&self) {
        self.conversation_frame.set(ConversationFrame::Rendered);
    }

    /// Whether the window's last render showed the conversation.
    pub(in crate::ui) fn conversation_shown(&self) -> bool {
        self.conversation_frame.get() != ConversationFrame::Absent
    }

    /// The header's and the composer's heights as last laid out.
    pub(in crate::ui) fn pill_heights(&self) -> (Pixels, Pixels) {
        (self.top_height.get(), self.composer_height.get())
    }

    /// The rows follow the composer's measured height at `now`, gliding
    /// over `ms` (0: at once): how far below their laid-out place they
    /// are drawn, and whether they are still on their way.
    pub(in crate::ui) fn follow_composer(&self, ms: u16, now: Instant) -> (Pixels, bool) {
        let measured = f32::from(self.composer_height.get());
        let mut glide = self
            .composer_glide
            .get()
            .unwrap_or_else(|| super::composer_glide::ComposerGlide::new(measured, now));
        let shown = glide.follow(measured, ms, now);
        self.composer_glide.set(Some(glide));
        (px(measured - shown), glide.moving(now))
    }

    /// A bar over the composer moved at `now`: its height follows at once.
    pub(in crate::ui) fn composer_bar_moved(&self, now: Instant) {
        if let Some(mut glide) = self.composer_glide.get() {
            glide.bar_moved(now);
            self.composer_glide.set(Some(glide));
        }
    }

    /// The slices that show the conversation.
    pub(in crate::ui) fn slice_ids(&self) -> impl Iterator<Item = EntityId> {
        let conversation = self.conversation.as_ref().map(|p| p.slice.entity_id());
        let header = self.header.as_ref().map(|p| p.slice.entity_id());
        let composer = self.composer.as_ref().map(Entity::entity_id);
        conversation.into_iter().chain(header).chain(composer)
    }

    /// Whether `id` is one of these views and the window's viewer has
    /// faded in over them.
    pub(in crate::ui) fn under_viewer(&self, id: EntityId, now: Instant) -> bool {
        self.viewer_cover.get().holds_still_at(now) && self.view_ids().any(|view| view == id)
    }

    /// The window's views: its slices and layer painters.
    pub(in crate::ui) fn view_ids(&self) -> impl Iterator<Item = EntityId> {
        let painters = [&self.conversation, &self.header, &self.panel]
            .into_iter()
            .flatten()
            .map(|parts| parts.painter.entity_id());
        self.slice_ids().chain(painters)
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "window_slices_tests.rs"]
mod tests;
