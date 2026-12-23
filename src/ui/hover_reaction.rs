//! The reaction button on the hovered message, as Telegram Desktop's
//! (`HistoryView::Reactions::Manager` and `Button`,
//! history_view_reactions_button.cpp): once the pointer rests 300ms on a
//! message, the quick reaction shows on the bubble's lower outer corner;
//! under the pointer it grows into a column of every allowed reaction; a
//! click on one reacts. It is drawn over the window, clipped to what a
//! reader sees of the history, so it never covers the header or composer.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::menu_surface::MenuSurface;
use super::reaction_strip::StripState;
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
use geometry::{EXPANDED_SKIP, Geometry, HEIGHT, STEP, WIDTH};

/// `kButtonShowDelay`, `kButtonExpandDelay`, `kButtonHideDelay`.
const SHOW_DELAY: Duration = Duration::from_millis(300);
const EXPAND_DELAY: Duration = Duration::from_millis(25);
const HIDE_DELAY: Duration = Duration::from_millis(300);
/// `kToggleDuration`, `kExpandDuration`, `kCollapseDuration`.
const TOGGLE: Duration = Duration::from_millis(120);
const EXPAND: Duration = Duration::from_millis(300);
const COLLAPSE: Duration = Duration::from_millis(250);
const IMAGE: f32 = 22.;
const GLYPH: f32 = 19.;
/// `reactionCornerActiveAreaPadding`.
const NEAR: f32 = 10.;
/// `reactionGradientSize`: the fade over an end with more beyond it.
const FADE: f32 = 24.;
/// The scale of a button the pointer is not near.
const SMALL: f32 = 2. / 3.;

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
    /// Where the bubble was last painted.
    at: Bounds<Pixels>,
    shape: Shape,
    /// The pointer is on it or close to it, and since when that is so.
    near: Option<Instant>,
    /// Set while the pointer is away from it and its message.
    leave: Option<Task<()>>,
    /// First drawn, once its reactions are known.
    shown: Cell<Option<Instant>>,
    /// How far the column is scrolled from the quick reaction.
    scroll: f32,
    /// The button and the room around it, as last painted: not hovered
    /// when something covers it.
    hit: Rc<Cell<Option<Hitbox>>>,
    strip: Rc<StripState>,
}

/// Where one window's hover button stands.
#[derive(Default)]
pub(super) enum HoverReaction {
    #[default]
    Idle,
    /// The pointer is on a message and has not rested long enough.
    Resting {
        bubble: ChatMessage,
        pointer: Point<Pixels>,
        _due: Task<()>,
    },
    Shown(Box<HoverButton>),
    /// Fading out.
    Leaving {
        button: Box<HoverButton>,
        since: Instant,
    },
}

impl HoverReaction {
    /// The message of the button, while there is one.
    pub(super) fn target(&self) -> Option<ChatMessage> {
        match self {
            Self::Shown(button) | Self::Leaving { button, .. } => Some(button.target),
            Self::Idle | Self::Resting { .. } => None,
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
    cx.defer(move |cx| {
        let _ = app.update(cx, |this, cx| {
            this.in_window_scope(window_chat, cx, |this, cx| this.hover_reaction_follow(cx));
        });
    });
}

impl QuillApp {
    /// The message a button on the row `first` reacts to, and the id its
    /// bubble is painted under. `None`: that row gets no button.
    fn hover_reaction_message(&self, first: MessageId) -> Option<(ChatMessage, ChatMessage)> {
        // The row's own chat: a thread's messages need not be of the chat
        // viewed.
        let chat = self.hover_reaction_chat(first)?;
        let session = self.session()?;
        if !session.settings.media_prefs.corner_reaction
            || self.selecting_in(chat)
            || self.message_ui.selection_drag.is_some()
            || self.message_ui.menu.is_open()
        {
            return None;
        }
        let message = session.loaded_message(chat, first)?;
        let album = self.album_of(chat, first);
        let target = album
            .iter()
            .filter_map(|id| session.loaded_message(chat, *id))
            .find(|m| !m.reaction_chips().is_empty())
            .unwrap_or(message);
        if target.pending() || target.id.0 <= 0 || !session.can_react_to(target) {
            return None;
        }
        let bubble = match message.media_album_id {
            0 => first,
            id if album.len() > 1 => MessageId(id),
            _ => first,
        };
        Some((
            ChatMessage::new(chat, target.id),
            ChatMessage::new(chat, bubble),
        ))
    }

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

    /// What the button offers, the quick reaction first
    /// (`LookupPossibleReactions`): tags keep their order.
    fn hover_reaction_items(&self, at: ChatMessage) -> Vec<Item> {
        let Some(session) = self.session() else {
            return Vec::new();
        };
        let Some(options) = session
            .stickers
            .message_reaction_options
            .ready_for(at.chat, at.message)
        else {
            return Vec::new();
        };
        let premium = session.my_is_premium();
        let mut items: Vec<Item> = options
            .all()
            .into_iter()
            .filter(|choice| {
                premium
                    || !matches!(choice, ReactionChoice::CustomEmoji(_))
                    || !options.premium_locked.contains(choice)
            })
            .map(Item::Reaction)
            .collect();
        if options.paid_offered {
            items.insert(0, Item::Paid);
        }
        if !session.is_saved_messages(at.chat)
            && let Some(quick) = session.stickers.default_reaction.clone()
        {
            let listed = items
                .iter()
                .position(|item| *item == Item::Reaction(quick.clone()));
            // A custom favourite is offered where custom emoji may be.
            let custom = matches!(quick, ReactionChoice::CustomEmoji(_))
                && options.allow_custom_emoji
                && premium;
            if let Some(ix) = listed {
                let quick = items.remove(ix);
                items.insert(0, quick);
            } else if custom {
                items.insert(0, Item::Reaction(quick));
            }
        }
        items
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
            self.hover_reaction_hide(cx);
            return;
        }
        let readable = self
            .history
            .viewport
            .get()
            .is_some_and(|view| view.readable.contains(&at));
        let on_message = self
            .history
            .row_hover
            .under()
            .filter(|_| readable)
            .and_then(|row| self.hover_reaction_message(row))
            .and_then(|(_, bubble)| {
                let bounds = painted_now(bubble)?.1?;
                bounds.contains(&at).then_some((bubble, bounds))
            });
        let open_due = matches!(
            &self.chat_ui.hover_reaction,
            HoverReaction::Shown(button) if matches!(button.shape, Shape::Collapsed | Shape::Closing { .. })
        ) && over;
        let due = open_due.then(|| self.hover_reaction_open_later(cx));
        if !over && let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction {
            button.cancel_opening();
        }
        let other = match &mut self.chat_ui.hover_reaction {
            HoverReaction::Shown(button) => {
                let same = on_message.is_some_and(|(bubble, _)| bubble == button.bubble);
                if near || same {
                    button.leave = None;
                    if near != button.near.is_some() {
                        button.near = near.then_some(now);
                        cx.notify();
                    }
                    if let Some(due) = due {
                        let closing = match button.shape {
                            Shape::Closing { since, from } => Some((since, from)),
                            _ => None,
                        };
                        button.shape = Shape::Opening { _due: due, closing };
                    } else if !near && matches!(button.shape, Shape::Open { .. }) {
                        let from = button.open(now).0;
                        button.shape = Shape::Closing { since: now, from };
                        cx.notify();
                    }
                    return;
                }
                if on_message.is_none() {
                    // An open column goes at once, a button after a moment.
                    if matches!(button.shape, Shape::Open { .. }) {
                        self.hover_reaction_hide(cx);
                    } else {
                        self.hover_reaction_away(cx);
                    }
                    return;
                }
                true
            }
            _ => false,
        };
        if other {
            self.hover_reaction_hide(cx);
        }
        let Some((bubble, _)) = on_message else {
            if matches!(self.chat_ui.hover_reaction, HoverReaction::Resting { .. }) {
                self.chat_ui.hover_reaction = HoverReaction::Idle;
            }
            return;
        };
        if let HoverReaction::Resting {
            bubble: resting,
            pointer,
            ..
        } = &self.chat_ui.hover_reaction
            && *resting == bubble
            && *pointer == at
        {
            return;
        }
        // Moved: it rests anew.
        let due = self.spawn_scoped(cx, async move |app, cx| {
            cx.background_executor().timer(SHOW_DELAY).await;
            let _ = app.update(cx, |this, cx| this.hover_reaction_show(cx));
        });
        let fading = std::mem::take(&mut self.chat_ui.hover_reaction);
        self.chat_ui.hover_reaction = match fading {
            // The one fading out is gone as the next starts.
            HoverReaction::Leaving { button, .. } => {
                self.hover_reaction_forget(button.target, cx);
                HoverReaction::Resting {
                    bubble,
                    pointer: at,
                    _due: due,
                }
            }
            _ => HoverReaction::Resting {
                bubble,
                pointer: at,
                _due: due,
            },
        };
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

    /// The pointer rested: show the button and ask what it offers.
    fn hover_reaction_show(&mut self, cx: &mut Context<Self>) {
        let HoverReaction::Resting { bubble, .. } = &self.chat_ui.hover_reaction else {
            return;
        };
        let bubble = *bubble;
        let row = self.history.row_hover.under();
        let found = row
            .and_then(|row| self.hover_reaction_message(row))
            .filter(|(_, found)| *found == bubble)
            .and_then(|(target, _)| Some((target, painted_now(bubble)?.1?)));
        let Some((target, at)) = found else {
            self.chat_ui.hover_reaction = HoverReaction::Idle;
            return;
        };
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .fetch_message_reactions(target.chat, target.message);
        }
        self.chat_ui.hover_reaction = HoverReaction::Shown(Box::new(HoverButton {
            target,
            bubble,
            at,
            shape: Shape::Collapsed,
            near: None,
            leave: None,
            shown: Cell::default(),
            scroll: 0.,
            hit: Rc::default(),
            strip: Default::default(),
        }));
        cx.notify();
    }

    /// The pointer left the button and its message: gone after a moment.
    fn hover_reaction_away(&mut self, cx: &mut Context<Self>) {
        if let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction {
            button.cancel_opening();
        }
        match &self.chat_ui.hover_reaction {
            HoverReaction::Resting { .. } => {
                self.chat_ui.hover_reaction = HoverReaction::Idle;
                return;
            }
            HoverReaction::Shown(button) if button.leave.is_none() => {}
            _ => return,
        }
        let leave = self.spawn_scoped(cx, async move |app, cx| {
            cx.background_executor().timer(HIDE_DELAY).await;
            let _ = app.update(cx, |this, cx| this.hover_reaction_hide(cx));
        });
        if let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction {
            button.leave = Some(leave);
        }
    }

    /// Start fading out (or drop a wait).
    pub(super) fn hover_reaction_hide(&mut self, cx: &mut Context<Self>) {
        let since = cx.background_executor().now();
        match std::mem::take(&mut self.chat_ui.hover_reaction) {
            HoverReaction::Shown(mut button) => {
                button.leave = None;
                button.cancel_opening();
                self.chat_ui.hover_reaction = HoverReaction::Leaving { button, since };
                cx.notify();
            }
            leaving @ HoverReaction::Leaving { .. } => self.chat_ui.hover_reaction = leaving,
            HoverReaction::Resting { .. } | HoverReaction::Idle => {}
        }
    }

    /// Drop the button now.
    pub(super) fn hover_reaction_drop(&mut self, cx: &mut Context<Self>) {
        match std::mem::take(&mut self.chat_ui.hover_reaction) {
            HoverReaction::Shown(button) | HoverReaction::Leaving { button, .. } => {
                self.hover_reaction_forget(button.target, cx);
                cx.notify();
            }
            HoverReaction::Resting { .. } | HoverReaction::Idle => {}
        }
    }

    /// The options the button asked for go with it, unless a menu, the full
    /// selector or a button, in any window, still reads them.
    pub(super) fn hover_reaction_forget(&mut self, at: ChatMessage, cx: &mut Context<Self>) {
        let mut read = false;
        self.in_every_window(cx, |app, _| {
            let menu = app
                .message_ui
                .menu
                .at()
                .is_some_and(|menu| menu.chat_id == at.chat && menu.message_id == at.message);
            let selector =
                app.pickers.media_panel.reaction().is_some_and(|target| {
                    target.chat_id == at.chat && target.message_id == at.message
                });
            let button = app.chat_ui.hover_reaction.target() == Some(at);
            read |= menu || selector || button;
        });
        // A demo's options are seeded once; only a driver can ask again
        // (the tests seed their own, and watch them go).
        if !read && (self.live.is_some() || cfg!(test)) {
            self.forget_message_reactions(at.chat, at.message);
        }
    }

    /// The history painted: keep the button on its bubble, or drop it with
    /// the message (another chat, scrolled away, a menu, the setting off).
    fn hover_reaction_follow(&mut self, cx: &mut Context<Self>) {
        let HoverReaction::Shown(button) = &self.chat_ui.hover_reaction else {
            return;
        };
        let gone = !self.hover_reaction_listed(button.target)
            || self.message_ui.menu.is_open()
            || self.selecting_in(button.target.chat)
            || !self
                .session()
                .is_some_and(|s| s.settings.media_prefs.corner_reaction);
        let at = painted_now(button.bubble).and_then(|painted| painted.1);
        match at.filter(|_| !gone) {
            None => self.hover_reaction_drop(cx),
            Some(at) => {
                if let HoverReaction::Shown(button) = &mut self.chat_ui.hover_reaction
                    && button.at != at
                {
                    button.at = at;
                    cx.notify();
                }
            }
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
        self.hover_reaction_hide(cx);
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
            HoverReaction::Leaving { button, since } => (button, Some(*since)),
            HoverReaction::Idle | HoverReaction::Resting { .. } => return None,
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
        let shown = button.shown.get().unwrap_or_else(|| {
            button.shown.set(Some(now));
            now
        });
        // Fading in or out; a finished fade out draws nothing.
        let presence = match leaving {
            Some(since) if animate => 1. - progress(since, TOGGLE, now),
            Some(_) => 0.,
            None if animate => progress(shown, TOGGLE, now),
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
            || (animate && presence < 1.)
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
            .menu_surface(self.look(), cx)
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
                Item::Reaction(choice) => {
                    self.strip_picture(&button.strip, ix, choice, (IMAGE, GLYPH), scale.min(1.), cx)
                }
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
                .absolute()
                .left_0()
                .top(px(top))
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
