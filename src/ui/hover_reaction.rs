//! The reaction button on the hovered message, as Telegram Desktop's
//! (`HistoryView::Reactions::Manager` and `Button`,
//! history_view_reactions_button.cpp): as the pointer comes onto a message,
//! the quick reaction shows on the bubble's lower outer corner, with the
//! reply arrow and the "…" button (the hovered row, `RowHover`);
//! under the pointer it grows into a column of every allowed reaction; a
//! click on one reacts. It is drawn over the window, clipped to what a
//! reader sees of the history, so it never covers the header or composer.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::menu_surface::MenuSurface;
use super::reaction_strip::{Centering, StripState};
use super::vanish::painted_now;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::{ChatId, ChatMessage, MessageId};
use quill::lang::{keys, tr, tr_with};
use quill::state::ReactionChoice;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

#[path = "hover_reaction_geometry.rs"]
mod geometry;
#[path = "hover_reaction_offer.rs"]
mod offer;
use geometry::{EXPANDED_SKIP, Geometry, HEIGHT, STEP, WIDTH};

/// How long the pointer rests on a message before its reactions are asked
/// for. Telegram Desktop also waits this long (`kButtonShowDelay`) before it
/// shows the button, and keeps it after the pointer left
/// (`kButtonHideDelay`); Quill differs on purpose: the button comes and goes
/// with the reply arrow beside the message. Only the request waits, so that
/// passing over messages asks nothing.
const ASK_DELAY: Duration = Duration::from_millis(300);
/// `kButtonExpandDelay`, counted from the pointer's last move on the button,
/// so that sweeping across it opens nothing.
const EXPAND_DELAY: Duration = Duration::from_millis(25);
/// `kToggleDuration`, `kExpandDuration`, `kCollapseDuration`.
const TOGGLE: Duration = Duration::from_millis(120);
const EXPAND: Duration = Duration::from_millis(300);
const COLLAPSE: Duration = Duration::from_millis(250);
/// The menu surface's border, which what it holds is laid out inside.
const RIM: f32 = 1.;
const IMAGE: f32 = 22.;
const GLYPH: f32 = 19.;
/// `reactionCornerActiveAreaPadding`.
const NEAR: f32 = 10.;
/// `reactionGradientSize`: the fade over an end with more beyond it.
const FADE: f32 = 24.;
/// The scale of a button the pointer is not near.
const SMALL: f32 = 2. / 3.;

/// Where the button of a `bubble` rests, for what keeps clear of it;
/// `readable` is what a reader sees of the history.
pub(super) fn resting_box(
    bubble: Bounds<Pixels>,
    readable: Bounds<Pixels>,
    right: bool,
    fast_share: bool,
) -> Bounds<Pixels> {
    Geometry::new(bubble, readable, right, fast_share, 1).base
}

/// What the button holds, in the order shown.
#[derive(Clone, Debug, PartialEq)]
enum Item {
    Reaction(ReactionChoice),
    /// The Star reaction, which opens its own box.
    Paid,
}

/// How tall the button is.
enum Shape {
    Collapsed,
    /// The pointer came onto it: it opens after `EXPAND_DELAY`.
    Opening {
        _due: Task<()>,
        /// Still closing from an earlier open while it waits: since when,
        /// and from how far open.
        closing: Option<(Instant, f32)>,
    },
    /// Opening from `from` of the way (not 0 when it turned back).
    Open {
        since: Instant,
        from: f32,
    },
    Closing {
        since: Instant,
        from: f32,
    },
}

pub(super) struct HoverButton {
    /// The message a pick reacts to.
    target: ChatMessage,
    /// The id its bubble is painted under (an album's is its album id).
    bubble: ChatMessage,
    /// The row it belongs to.
    row: MessageId,
    /// Whether its reactions were asked for.
    asked: Asked,
    /// Where the bubble was last painted.
    at: Bounds<Pixels>,
    shape: Shape,
    /// The pointer is on it or close to it, and since when that is so.
    near: Option<Instant>,
    /// How far the column is scrolled from the quick reaction.
    scroll: f32,
    /// The button and the room around it, as last painted: not hovered
    /// when something covers it.
    hit: Rc<Cell<Option<Hitbox>>>,
    strip: Rc<StripState>,
}

/// Whether the button's reactions were asked for.
enum Asked {
    /// Once the pointer has rested on the message, or neared the button.
    Waiting {
        _due: Task<()>,
    },
    Done,
}

/// Why a button that went stays away.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Away {
    /// A pick was made from it: until the pointer leaves this row.
    Picked(MessageId),
    /// A button was held down (a selection, a drag): until the pointer
    /// moves without one.
    Pressed,
}

/// Where one window's hover button stands.
#[derive(Default)]
pub(super) enum HoverReaction {
    #[default]
    Idle,
    Shown(Box<HoverButton>),
    /// The open column fading out.
    Leaving {
        button: Box<HoverButton>,
        since: Instant,
        then: Option<Away>,
    },
    Away(Away),
}

impl HoverReaction {
    /// The message of the button, while there is one.
    pub(super) fn target(&self) -> Option<ChatMessage> {
        match self {
            Self::Shown(button) | Self::Leaving { button, .. } => Some(button.target),
            Self::Idle | Self::Away(_) => None,
        }
    }
}

fn ease_out_circ(t: f32) -> f32 {
    (1. - (1. - t) * (1. - t)).max(0.).sqrt()
}

fn progress(since: Instant, over: Duration, now: Instant) -> f32 {
    (now.saturating_duration_since(since).as_secs_f32() / over.as_secs_f32()).min(1.)
}

impl HoverButton {
    /// How much of the column shows, and whether that still changes.
    fn open(&self, now: Instant) -> (f32, bool) {
        let closing = |since, from: f32| {
            let t = progress(since, COLLAPSE, now);
            (from * (1. - ease_out_circ(t)), t < 1.)
        };
        match self.shape {
            Shape::Collapsed => (0., false),
            Shape::Opening { closing: was, .. } => {
                was.map_or((0., false), |(since, from)| closing(since, from))
            }
            Shape::Open { since, from } => {
                let t = progress(since, EXPAND, now);
                (from + (1. - from) * ease_out_circ(t), t < 1.)
            }
            Shape::Closing { since, from } => closing(since, from),
        }
    }

    /// The pointer is not on it: it no longer waits to open (tdesktop
    /// cancels `_expandTimer`).
    fn cancel_opening(&mut self) {
        if let Shape::Opening { closing, .. } = self.shape {
            self.shape = closing.map_or(Shape::Collapsed, |(since, from)| Shape::Closing {
                since,
                from,
            });
        }
    }
}

/// The window's pointer, for the button: registered by each paint of the
/// history.
pub(super) fn listen(
    app: WeakEntity<QuillApp>,
    window_chat: Option<ChatId>,
    window: &mut Window,
    cx: &mut App,
) {
    let moved = app.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble() {
            let held = event.pressed_button.is_some();
            let _ = moved.update(cx, |this, cx| {
                this.in_window_scope(window_chat, cx, |this, cx| {
                    let covered = this.hover_reaction_covered(window);
                    this.hover_reaction_pointer(event.position, held, covered, cx);
                });
            });
        }
    });
    let left = app.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
        if phase.bubble() {
            let _ = left.update(cx, |this, cx| {
                this.in_window_scope(window_chat, cx, |this, cx| this.hover_reaction_away(cx));
            });
        }
    });
    // The bubbles just painted may have moved under the button.
    // screen-scope: follows whatever history this window has just painted.
    let pointer = window.mouse_position();
    cx.defer(move |cx| {
        let _ = app.update(cx, |this, cx| {
            this.in_window_scope(window_chat, cx, |this, cx| {
                this.hover_reaction_follow(pointer, cx)
            });
        });
    });
}

impl QuillApp {
    /// The chat of the row `first` of this window's history.
    fn hover_reaction_chat(&self, first: MessageId) -> Option<ChatId> {
        self.history
            .rows
            .iter()
            .find(|row| row.first_id() == Some(first))?
            .messages()
            .first()
            .map(|message| message.chat_id)
    }

    /// Whether this window's history still holds the button's message.
    fn hover_reaction_listed(&self, at: ChatMessage) -> bool {
        self.history.rows.iter().any(|row| {
            row.messages()
                .iter()
                .any(|m| m.chat_id == at.chat && m.id == at.message)
        })
    }

    fn hover_reaction_geometry(&self, button: &HoverButton, count: usize) -> Option<Geometry> {
        let view = self.history.viewport.get()?.readable;
        let session = self.session()?;
        let message = session.loaded_message(button.target.chat, button.target.message)?;
        let right = quill::chat_wide::has_right_layout(message.is_outgoing, self.chat_wide());
        let fast_share = crate::ui::history::fast_share_shown(message, session);
        Some(Geometry::new(button.at, view, right, fast_share, count))
    }

    /// Whether the pointer is off the button's own hitbox: elsewhere, or
    /// under something drawn over it.
    fn hover_reaction_covered(&self, window: &Window) -> bool {
        let HoverReaction::Shown(button) = &self.chat_ui.hover_reaction else {
            return false;
        };
        let hit = button.hit.take();
        let covered = hit.as_ref().is_some_and(|hit| !hit.is_hovered(window));
        button.hit.set(hit);
        covered
    }

    /// The pointer moved to `at`; `held` with a button down, `covered` when
    /// the button's hitbox does not have it.
    fn hover_reaction_pointer(
        &mut self,
        at: Point<Pixels>,
        held: bool,
        covered: bool,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        // On the button, or close enough to keep it.
        let (over, near) = match &self.chat_ui.hover_reaction {
            HoverReaction::Shown(button) => {
                let count = self.hover_reaction_items(button.target).len();
                let area = self
                    .hover_reaction_geometry(button, count)
                    .filter(|_| count > 0)
                    .map(|g| g.open_box(button.open(now).0));
                let inflated = area.map(|area| area.dilate(px(NEAR)));
                (
                    !covered && area.is_some_and(|area| area.contains(&at)),
                    !covered && inflated.is_some_and(|area| area.contains(&at)),
                )
            }
            _ => (false, false),
        };
        if held && !over {
            // A drag selects or moves: no button.
            self.history.row_hover.keep(None);
            self.hover_reaction_leave(Some(Away::Pressed), cx);
            return;
        }
        // At the button, or close to it, its row stays the hovered one.
        let keep = match &self.chat_ui.hover_reaction {
            HoverReaction::Shown(button) if near => Some(button.row),
            _ => None,
        };
        if self.history.row_hover.keep(keep) {
            cx.notify();
        }
        let readable = self
            .history
            .viewport
            .get()
            .is_some_and(|view| view.readable.contains(&at));
        let row = self.history.row_hover.under().filter(|_| near || readable);
        match self.chat_ui.hover_reaction {
            HoverReaction::Away(Away::Picked(picked))
            | HoverReaction::Leaving {
                then: Some(Away::Picked(picked)),
                ..
            } if row == Some(picked) => return,
            HoverReaction::Away(_) => self.chat_ui.hover_reaction = HoverReaction::Idle,
            _ => {}
        }
        let found = row.and_then(|row| Some((row, self.hover_reaction_message(row)?)));
        let same = matches!(
            (&self.chat_ui.hover_reaction, found),
            (HoverReaction::Shown(button), Some((_, (_, bubble)))) if bubble == button.bubble
        );
        if !(near || same) {
            self.hover_reaction_leave(None, cx);
            if let Some((row, (target, bubble))) = found {
                self.hover_reaction_show(row, target, bubble, cx);
            }
            return;
        }
        // The wait to open and the wait to ask start over at every move, so
        // both are for a pointer at rest.
        let opens = over
            && matches!(
                &self.chat_ui.hover_reaction,
                HoverReaction::Shown(button) if !matches!(button.shape, Shape::Open { .. })
            );
        let due = opens.then(|| self.hover_reaction_open_later(cx));
        let asks = matches!(
            &self.chat_ui.hover_reaction,
            HoverReaction::Shown(button) if matches!(button.asked, Asked::Waiting { .. })
        );
        let ask_later = (asks && !near).then(|| self.hover_reaction_ask_later(cx));
        if asks && near {
            self.hover_reaction_ask(cx);
        }
        let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction else {
            return;
        };
        if let Some(later) = ask_later {
            button.asked = Asked::Waiting { _due: later };
        }
        if near != button.near.is_some() {
            button.near = near.then_some(now);
            cx.notify();
        }
        if !over {
            button.cancel_opening();
        }
        if let Some(due) = due {
            let closing = match button.shape {
                Shape::Closing { since, from } => Some((since, from)),
                Shape::Opening { closing, .. } => closing,
                _ => None,
            };
            button.shape = Shape::Opening { _due: due, closing };
        } else if !near && matches!(button.shape, Shape::Open { .. }) {
            let from = button.open(now).0;
            button.shape = Shape::Closing { since: now, from };
            cx.notify();
        }
    }

    /// The pointer came onto a message: its button, at once.
    fn hover_reaction_show(
        &mut self,
        row: MessageId,
        target: ChatMessage,
        bubble: ChatMessage,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = painted_now(bubble).and_then(|painted| painted.1) else {
            return;
        };
        let asked = Asked::Waiting {
            _due: self.hover_reaction_ask_later(cx),
        };
        // The one fading out is gone as the next comes.
        if let HoverReaction::Leaving { button, .. } =
            std::mem::take(&mut self.chat_ui.hover_reaction)
        {
            self.hover_reaction_forget(button.target);
        }
        self.chat_ui.hover_reaction = HoverReaction::Shown(Box::new(HoverButton {
            target,
            bubble,
            row,
            asked,
            at,
            shape: Shape::Collapsed,
            near: None,
            scroll: 0.,
            hit: Rc::default(),
            strip: Default::default(),
        }));
        cx.notify();
    }

    fn hover_reaction_ask_later(&self, cx: &mut Context<Self>) -> Task<()> {
        self.spawn_scoped(cx, async move |app, cx| {
            cx.background_executor().timer(ASK_DELAY).await;
            let _ = app.update(cx, |this, cx| this.hover_reaction_ask(cx));
        })
    }

    /// Ask what the button's message offers, once.
    fn hover_reaction_ask(&mut self, cx: &mut Context<Self>) {
        let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction else {
            return;
        };
        if matches!(button.asked, Asked::Done) {
            return;
        }
        button.asked = Asked::Done;
        let target = button.target;
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .fetch_message_reactions(target.chat, target.message);
        }
        cx.notify();
    }

    fn hover_reaction_open_later(&self, cx: &mut Context<Self>) -> Task<()> {
        self.spawn_scoped(cx, async move |app, cx| {
            cx.background_executor().timer(EXPAND_DELAY).await;
            let _ = app.update(cx, |this, cx| {
                let now = cx.background_executor().now();
                if let HoverReaction::Shown(button) = &mut this.chat_ui.hover_reaction
                    && matches!(button.shape, Shape::Opening { .. })
                {
                    let from = button.open(now).0;
                    // Closed all the way: it starts from the quick reaction.
                    if from <= 0. {
                        button.scroll = 0.;
                    }
                    button.shape = Shape::Open { since: now, from };
                    cx.notify();
                }
            });
        })
    }

    /// The pointer left the window.
    fn hover_reaction_away(&mut self, cx: &mut Context<Self>) {
        if self.history.row_hover.keep(None) {
            cx.notify();
        }
        self.hover_reaction_leave(None, cx);
    }

    /// The button goes, as the reply arrow does: at once, but an open
    /// column fades. `then`: why the next one waits.
    fn hover_reaction_leave(&mut self, then: Option<Away>, cx: &mut Context<Self>) {
        let since = cx.background_executor().now();
        let open = matches!(
            &self.chat_ui.hover_reaction,
            HoverReaction::Shown(button) if matches!(button.shape, Shape::Open { .. })
        );
        let after = then.map_or(HoverReaction::Idle, HoverReaction::Away);
        match std::mem::take(&mut self.chat_ui.hover_reaction) {
            HoverReaction::Shown(button) if open => {
                self.chat_ui.hover_reaction = HoverReaction::Leaving {
                    button,
                    since,
                    then,
                };
            }
            HoverReaction::Shown(button) => {
                self.hover_reaction_forget(button.target);
                self.chat_ui.hover_reaction = after;
            }
            leaving @ HoverReaction::Leaving { .. } => {
                self.chat_ui.hover_reaction = leaving;
                return;
            }
            HoverReaction::Idle | HoverReaction::Away(_) => {
                self.chat_ui.hover_reaction = after;
                return;
            }
        }
        cx.notify();
    }

    /// Drop the button now.
    pub(super) fn hover_reaction_drop(&mut self, cx: &mut Context<Self>) {
        if self.history.row_hover.keep(None) {
            cx.notify();
        }
        match std::mem::take(&mut self.chat_ui.hover_reaction) {
            HoverReaction::Shown(button) => {
                self.hover_reaction_forget(button.target);
                cx.notify();
            }
            HoverReaction::Leaving { button, then, .. } => {
                self.hover_reaction_forget(button.target);
                self.chat_ui.hover_reaction = then.map_or(HoverReaction::Idle, HoverReaction::Away);
                cx.notify();
            }
            away @ HoverReaction::Away(_) => self.chat_ui.hover_reaction = away,
            HoverReaction::Idle => {}
        }
    }

    /// The options the button asked for go with it.
    pub(super) fn hover_reaction_forget(&mut self, at: ChatMessage) {
        // A demo's options are seeded once; only a driver can ask again
        // (the tests seed their own, and watch them go).
        if self.live.is_some() || cfg!(test) {
            self.forget_message_reactions(at.chat, at.message);
        }
    }

    /// The bubble carried the button away from a resting `pointer`: the row
    /// held hovered for it is let go.
    fn hover_reaction_release(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let HoverReaction::Shown(button) = &self.chat_ui.hover_reaction else {
            return;
        };
        if button.near.is_none() {
            return;
        }
        let count = self.hover_reaction_items(button.target).len();
        let open = button.open(cx.background_executor().now()).0;
        let near = self
            .hover_reaction_geometry(button, count)
            .is_some_and(|g| g.open_box(open).dilate(px(NEAR)).contains(&pointer));
        if near {
            return;
        }
        if let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction {
            button.near = None;
            button.cancel_opening();
        }
        self.history.row_hover.keep(None);
        cx.notify();
    }

    /// The history painted: keep the button on its bubble, or drop it with
    /// the message (another chat, scrolled away, a menu, the setting off).
    fn hover_reaction_follow(&mut self, pointer: Point<Pixels>, cx: &mut Context<Self>) {
        let HoverReaction::Shown(button) = &self.chat_ui.hover_reaction else {
            return;
        };
        let moved = painted_now(button.bubble)
            .and_then(|painted| painted.1)
            .filter(|at| *at != button.at);
        if let Some(at) = moved {
            if let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction {
                button.at = at;
                cx.notify();
            }
            self.hover_reaction_release(pointer, cx);
        }
        let HoverReaction::Shown(button) = &self.chat_ui.hover_reaction else {
            return;
        };
        let gone = !self.hover_reaction_listed(button.target)
            || self.message_ui.menu.is_open()
            || self.selecting_in(button.target.chat)
            || !self
                .session()
                .is_some_and(|s| s.settings.media_prefs.corner_reaction);
        // The history scrolled another row under a resting pointer: the
        // corner buttons moved there, and so does this.
        let row = self.history.row_hover.under();
        let (held, at) = (button.row, painted_now(button.bubble));
        if let Some(row) = row.filter(|row| *row != held && !gone) {
            let next = self.hover_reaction_message(row);
            self.hover_reaction_drop(cx);
            if let Some((target, bubble)) = next {
                self.hover_reaction_show(row, target, bubble, cx);
            }
            return;
        }
        if gone || at.and_then(|painted| painted.1).is_none() {
            self.hover_reaction_drop(cx);
        }
    }

    fn hover_reaction_pick(
        &mut self,
        at: ChatMessage,
        item: Item,
        from: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        match item {
            Item::Paid => self.open_paid_box(at.chat, at.message, cx),
            Item::Reaction(choice) => {
                self.pick_reaction(at.chat, at.message, choice, from, cx);
            }
        }
        let then = match &self.chat_ui.hover_reaction {
            HoverReaction::Shown(button) => Some(Away::Picked(button.row)),
            _ => None,
        };
        self.hover_reaction_leave(then, cx);
        cx.notify();
    }

    fn hover_reaction_wheel(&mut self, delta: f32, max: f32, cx: &mut Context<Self>) {
        if let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction
            && matches!(button.shape, Shape::Open { .. })
        {
            let toward = if delta > 0. { 1. } else { -1. };
            // At most two reactions a turn (`kMaxReactionsScrollAtOnce`).
            let step = delta.abs().min(2. * STEP) * toward;
            button.scroll = (button.scroll + step).clamp(0., max);
            cx.notify();
        }
    }

    /// The button over the window, when this window has one.
    pub(super) fn hover_reaction_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (button, leaving) = match &self.chat_ui.hover_reaction {
            HoverReaction::Shown(button) => (button, None),
            HoverReaction::Leaving { button, since, .. } => (button, Some(*since)),
            HoverReaction::Idle | HoverReaction::Away(_) => return None,
        };
        // Settings or another page in the conversation's place: the history
        // no longer paints under it, so it goes.
        if !self.slices.window.conversation_shown() {
            let window = self.windows.scope;
            self.defer_screen(cx, move |this, cx| {
                this.in_window_scope(window, cx, |this, cx| this.hover_reaction_drop(cx));
            });
            return None;
        }
        if !self.hover_reaction_listed(button.target) || self.message_ui.menu.is_open() {
            return None;
        }
        let items = self.hover_reaction_items(button.target);
        if items.is_empty() {
            return None;
        }
        let geometry = self.hover_reaction_geometry(button, items.len())?;
        let view = self.history.viewport.get()?.readable;
        let still = cx.reduce_motion()
            || quill::power_saving::on(quill::power_saving::Flag::EmojiChat)
            || quill::power_saving::on(quill::power_saving::Flag::EmojiReactions);
        // No ticks come to a window out of focus: everything is at its end.
        let ticking = self.frame.window_active.get() || crate::ui::frame_clock::assume_active();
        let animate = !still && ticking;
        let now = cx.background_executor().now();
        let target = button.target;
        let (open, opening) = match button.open(now) {
            (open, moving) if animate => (open, moving),
            _ => (
                match button.shape {
                    Shape::Open { .. } => 1.,
                    _ => 0.,
                },
                false,
            ),
        };
        // Fading out (an open column); it comes at once, as the arrow does.
        // A finished fade out draws nothing.
        let presence = match leaving {
            Some(since) if animate => 1. - progress(since, TOGGLE, now),
            Some(_) => 0.,
            None => 1.,
        };
        if leaving.is_some() && presence <= 0. {
            let window = self.windows.scope;
            self.defer_screen(cx, move |this, cx| {
                this.in_window_scope(window, cx, |this, cx| {
                    if matches!(this.chat_ui.hover_reaction, HoverReaction::Leaving { .. }) {
                        this.hover_reaction_drop(cx);
                    }
                });
            });
            return None;
        }
        // Small until the pointer is near (`ScaleForState`).
        let big = button.near.is_some() || open > 0. || still;
        let grown = match button.near {
            Some(since) if animate => progress(since, TOGGLE, now),
            _ => 1.,
        };
        let scale = if big {
            SMALL + (1. - SMALL) * if still { 1. } else { grown }
        } else {
            SMALL
        };
        let scale = if still {
            1.
        } else {
            scale * (0.5 + 0.5 * presence)
        };
        let moving = opening
            || (animate && leaving.is_some())
            || (animate && button.near.is_some() && grown < 1.);
        if moving {
            self.request_app_tick(60, cx);
        }

        let mut bounds = geometry.open_box(open);
        if open == 0. && scale < 1. {
            let inset = point(
                px(WIDTH * (1. - scale) / 2.),
                px(HEIGHT * (1. - scale) / 2.),
            );
            bounds = Bounds::new(
                bounds.origin + inset,
                size(px(WIDTH * scale), px(HEIGHT * scale)),
            );
        }
        let height = f32::from(bounds.size.height);
        let scroll = button.scroll.min(geometry.max_scroll());
        let mut column = div()
            .id("hover-reaction")
            .debug_selector(|| "hover-reaction".into())
            .absolute()
            .left(bounds.origin.x - view.origin.x)
            .top(bounds.origin.y - view.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .overflow_hidden()
            .rounded(px(f32::from(bounds.size.width) / 2.))
            .menu_surface(self.menu_look(), cx)
            .rounded(px(f32::from(bounds.size.width) / 2.))
            .opacity(presence);
        // The column takes the pointer while it stands.
        if leaving.is_none() {
            column =
                column
                    .occlude()
                    .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                        let delta = f32::from(event.delta.pixel_delta(px(STEP)).y);
                        let delta = if geometry.up { delta } else { -delta };
                        this.hover_reaction_wheel(delta, geometry.max_scroll(), cx);
                        cx.stop_propagation();
                    }));
        }
        // What the column holds is cut to its shape inside the rim, whoever
        // draws the rim (a border, or the glass): `overflow_hidden` alone
        // clips to the square.
        let mut inside = div()
            .absolute()
            .inset_0()
            .rounded(px(f32::from(bounds.size.width) / 2. - 1.))
            .clip_rounded();
        let showing = if open > 0. { items.len() } else { 1 };
        let skip = EXPANDED_SKIP * open;
        for (ix, item) in items.into_iter().take(showing).enumerate() {
            // From the quick reaction's end of the column.
            let offset = skip + ix as f32 * STEP - scroll * open;
            let cell_height = HEIGHT.min(height);
            let top = if geometry.up {
                height - cell_height - offset
            } else {
                offset
            };
            // Only what shows is built, so its appear starts as it does.
            if top + cell_height <= 0. || top >= height {
                continue;
            }
            let picture = match &item {
                Item::Reaction(choice) => self.strip_picture(
                    &button.strip,
                    ix,
                    choice,
                    (IMAGE, GLYPH),
                    scale.min(1.),
                    Centering::Ink,
                    cx,
                ),
                Item::Paid => super::history::star_picture("hover-reaction-star", GLYPH * scale)
                    .into_any_element(),
            };
            let label: SharedString = match &item {
                Item::Reaction(ReactionChoice::Emoji(emoji)) => {
                    tr_with(keys::Q_MISC_REACT, &[("emoji", &emoji.to_string())]).into()
                }
                Item::Reaction(ReactionChoice::CustomEmoji(_)) => {
                    tr(keys::Q_MISC_REACT_WITH_CUSTOM_EMOJI).into()
                }
                Item::Paid => tr(keys::PAID_REACTION_TITLE).into(),
            };
            let pressed = crate::ui::history::PressedCell::default();
            let probe = crate::ui::history::press_probe(&pressed);
            let strip = button.strip.clone();
            let mut cell = div()
                .id(("hover-reaction-item", ix as u64))
                .debug_selector(move || format!("hover-reaction-item-{ix}"))
                // On the button's outer box: inside the rim it would sit
                // the rim's width low and right.
                .absolute()
                .left(px(-RIM))
                .top(px(top - RIM))
                .w(bounds.size.width)
                .h(px(cell_height))
                .flex()
                .items_center()
                .justify_center()
                .role(Role::Button)
                .aria_label(label)
                .child(picture)
                .child(probe);
            if leaving.is_none() {
                cell = cell
                    .cursor_pointer()
                    .on_hover(cx.listener(move |_, over: &bool, _, cx| {
                        let now = cx.background_executor().now();
                        if *over {
                            strip.select(Some(ix), now);
                        } else if strip.over() == Some(ix) {
                            strip.select(None, now);
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let from = pressed.get().unwrap_or_else(|| window.mouse_position());
                        this.hover_reaction_pick(target, item.clone(), from, cx);
                    }));
            }
            inside = inside.child(cell);
        }
        // `paintInnerGradients`: over each end the column goes on past.
        if open > 0. {
            let fill = cx.theme().popover;
            let (near, far) = (scroll > 0., scroll < geometry.max_scroll());
            for (shown, top) in [(far, geometry.up), (near, !geometry.up)] {
                if !shown {
                    continue;
                }
                // Opaque at the box's edge: 180deg runs top to bottom.
                let angle = if top { 180. } else { 0. };
                let fade = linear_gradient(
                    angle,
                    linear_color_stop(fill.opacity(open), 0.),
                    linear_color_stop(fill.opacity(0.), 1.),
                );
                inside = inside.child(
                    div()
                        .absolute()
                        .left_0()
                        .w(bounds.size.width)
                        .h(px(FADE.min(height)))
                        .when(top, |this| this.top_0())
                        .when(!top, |this| this.bottom_0())
                        .bg(fade),
                );
            }
        }
        let column = column.child(inside);
        let around = geometry.open_box(open).dilate(px(NEAR));
        let hit = button.hit.clone();
        let hitbox = div()
            .absolute()
            .left(around.origin.x - view.origin.x)
            .top(around.origin.y - view.origin.y)
            .w(around.size.width)
            .h(around.size.height)
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox, _, _| hit.set(Some(hitbox)),
                )
                .size_full(),
            );
        Some(
            anchored()
                .position(view.origin)
                .child(
                    div()
                        .relative()
                        .w(view.size.width)
                        .h(view.size.height)
                        .overflow_hidden()
                        .child(column)
                        .child(hitbox),
                )
                .into_any_element(),
        )
    }
}
