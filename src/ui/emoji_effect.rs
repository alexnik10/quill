//! Tapping a big emoji plays a larger effect over the chat (tdesktop
//! `HistoryView::EmojiInteractions`).
//!
//! A tap on a lone emoji in a one-to-one chat asks TDLib for the effect
//! (`clickAnimatedEmojiMessage`); the other party's tap arrives as
//! `updateAnimatedEmojiMessageClicked`. Both land in
//! `Session::stickers.interactions`. This module starts them: the effect
//! sticker is drawn over the message at tdesktop's `EmojiEffectSize` (three
//! times the 112 pt big emoji), hugging the side the bubble sits on, for one
//! play. Each effect is a view of the sticker player with its own head: it
//! is drawn at the overlay's pixel size and starts on its first ready frame,
//! at the display's rate (`sticker_player`), and the window's frame clock
//! ticks at that rate while an effect plays.
//!
//! Where a message is on screen is noted while the history paints
//! (`anchor_tracker`); an effect for a message that is not visible is
//! dropped, as tdesktop does. The anchor is the lone emoji's sticker
//! (`animated_emoji`), or the large glyph at the start of the text block
//! when there is no sticker, not the footer's reserved space. Like tdesktop, the
//! sticker is mirrored for messages on the left (the player draws it
//! mirrored, a clip of its own). Effects
//! past the fifth wait their turn (`may_start`, tdesktop `checkDelayed`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::frame_clock::TickDraw;
use super::premium_sticker_effect;
use super::sticker_player::{HeadId, Part, StickerView, ViewAsk};
use gpui_kit::*;
use quill::clock::Instant;
use quill::emoji_interaction::{EmojiEffect, MAX_PLAYS};
use quill::ids::{ChatId, FileId, MessageId};
use quill::state::Session;
use quill::sticker_playback::player::{PlayMode, Rest};
use quill::telegram::envelope::{MessageContent, StickerFormat};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// tdesktop `kMaxDelay`: an effect whose sticker has not arrived by then
/// is not played any more.
const START_WAIT: Duration = Duration::from_secs(2);
/// tdesktop `kSmallDelay`: a new effect starts this long after the last.
const SMALL_DELAY: Duration = Duration::from_millis(200);
/// Effects waiting or playing for one chat, at most. Per chat: effects
/// kept for a chat only a minimized window shows (they wait for it to draw)
/// never hold back the chats of the other windows.
const MAX_QUEUED: usize = 8;

/// `chat` has as many effects waiting or playing as it may.
fn chat_is_full(active: &[Active], chat: ChatId) -> bool {
    active.iter().filter(|a| a.effect.chat_id == chat).count() >= MAX_QUEUED
}
/// The glyph's line is this many times its size tall.
const GLYPH_LINE: f32 = 1.2;
/// Frame rate asked of the clock while an effect waits for its first frame.
const OPENING_FPS: u32 = 30;
/// tdesktop `Sticker::EmojiEffectSize`: three times the 112 pt big emoji.
const EMOJI_EFFECT_SIDE: f32 = 112.0 * 3.0;
/// tdesktop `GenerateRandomShift`: up to 8% of the emoji's size.
const SHIFT_SHARE: f32 = 0.08;

type Key = (i64, i64);

thread_local! {
    /// Where each lone emoji was last painted (window coordinates), by chat
    /// and message id, as far as it shows in the history's clip.
    static ANCHORS: Cell<HashMap<Key, Bounds<Pixels>>> = Cell::new(HashMap::new());
    static ACTIVE: Cell<Vec<Active>> = const { Cell::new(Vec::new()) };
    /// The next effect's play head.
    static NEXT_HEAD: Cell<u64> = const { Cell::new(0) };
}

/// Run `f` on the playing effects. The list is taken out of its cell for the
/// call and put back after, so there is no guard to hold; a re-entrant call
/// sees an empty list instead of panicking.
fn with_active<R>(f: impl FnOnce(&mut Vec<Active>) -> R) -> R {
    ACTIVE.with(|cell| {
        let mut active = cell.take();
        let result = f(&mut active);
        cell.set(active);
        result
    })
}

/// Run `f` on the noted anchors, taken out of their cell like `with_active`.
fn with_anchors<R>(f: impl FnOnce(&mut HashMap<Key, Bounds<Pixels>>) -> R) -> R {
    ANCHORS.with(|cell| {
        let mut anchors = cell.take();
        let result = f(&mut anchors);
        cell.set(anchors);
        result
    })
}

fn next_head() -> HeadId {
    let id = NEXT_HEAD.with(|next| {
        let id = next.get();
        next.set(id.wrapping_add(1));
        id
    });
    HeadId::of(Part::Chat, ("effect", id))
}

/// The view an effect plays: once, mirrored for a message on the left,
/// `side` points across.
pub(super) fn effect_ask(
    file: FileId,
    format: StickerFormat,
    head: HeadId,
    side: f32,
    outgoing: bool,
) -> ViewAsk {
    ViewAsk::sticker(file, format, head, PlayMode::Once(Rest::Last), side).mirrored(!outgoing)
}

struct Active {
    effect: EmojiEffect,
    outgoing: bool,
    /// Its play head.
    head: HeadId,
    /// Waiting for its sticker (until when), or the sticker playing and when
    /// it was given (the executor clock).
    playback: Playback,
    seed: u64,
    kind: EffectKind,
}

/// What an effect is: an emoji's, a Premium sticker's
/// (`premium_sticker_effect`: placed around the sticker, not an emoji), or a
/// message effect (`message_effect_play`: centred on the message's effect
/// badge).
enum EffectKind {
    Emoji,
    Premium,
    Message(MessageEffectPlay),
}

/// An effect leaves `Waiting` when its sticker arrives and the chat has room;
/// it ends when the sticker has played or the wait ran out.
enum Playback {
    /// Until `until` (on the executor clock, `cx.background_executor().now()`,
    /// like the badge grace; a clip's `started` is on the real clock).
    Waiting {
        until: Instant,
    },
    Playing {
        view: StickerView,
        given: Instant,
    },
}

impl Active {
    fn is_premium(&self) -> bool {
        matches!(self.kind, EffectKind::Premium)
    }

    fn is_message(&self) -> bool {
        matches!(self.kind, EffectKind::Message(_))
    }

    fn is_emoji(&self) -> bool {
        matches!(self.kind, EffectKind::Emoji)
    }

    fn started(&self) -> bool {
        matches!(self.playback, Playback::Playing { .. })
    }

    fn playing(&self) -> Option<(&StickerView, Instant)> {
        match &self.playback {
            Playback::Playing { view, given } => Some((view, *given)),
            Playback::Waiting { .. } => None,
        }
    }
}

struct Drawn {
    key: Key,
    outgoing: bool,
    seed: u64,
    premium: bool,
    message: bool,
    view: StickerView,
    painted: Cell<Option<Bounds<Pixels>>>,
}

impl Drawn {
    /// Where it shows now, by what it follows as last painted.
    fn bounds(&self) -> Option<Bounds<Pixels>> {
        let (side, (x, y)) = if self.message {
            let bounds = super::message_effect_badge::seen(self.key)?.bounds;
            (
                MESSAGE_EFFECT_SIDE,
                message_effect_origin(
                    (
                        f32::from(bounds.left()),
                        f32::from(bounds.top()),
                        f32::from(bounds.right()),
                        f32::from(bounds.bottom()),
                    ),
                    MESSAGE_EFFECT_SIDE,
                    self.outgoing,
                ),
            )
        } else if self.premium {
            let sticker = premium_sticker_effect::anchor(self.key)?;
            premium_sticker_effect::effect_rect(sticker, self.outgoing)
        } else {
            let anchor = anchor(self.key)?;
            let height = f32::from(anchor.size.height);
            let side = EMOJI_EFFECT_SIDE;
            let origin = effect_origin(
                (
                    f32::from(anchor.left()),
                    f32::from(anchor.top()),
                    f32::from(anchor.right()),
                    f32::from(anchor.bottom()),
                ),
                side,
                self.outgoing,
                shift_for(self.seed, height),
            );
            (side, origin)
        };
        Some(Bounds::new(point(px(x), px(y)), size(px(side), px(side))))
    }

    /// Whether a tick's `draw` would show it as it stands: on the same
    /// frame, where it was painted. The chat scrolling under it moves it.
    fn stays(&self, draw: TickDraw) -> bool {
        self.view.plays_on(draw) && self.painted.get() == self.bounds()
    }
}

/// What a message effect needs besides the sticker it plays.
#[derive(Clone, Copy)]
struct MessageEffectPlay {
    effect_id: i64,
    badge: BadgeTrack,
}

/// Where the badge of a message effect stands. Where it was last seen finds
/// the message again when it gets its final id while the effect plays; the
/// time it has been off screen (executor clock) ends the effect.
#[derive(Clone, Copy)]
enum BadgeTrack {
    /// Never seen yet; `since` is when the first look failed to find it.
    Unseen { since: Option<Instant> },
    /// On screen at `at` as of the last look.
    Seen { at: Point<Pixels> },
    /// Off screen since `since`, last seen at `last`.
    Lost { last: Point<Pixels>, since: Instant },
}

impl BadgeTrack {
    fn last(self) -> Option<Point<Pixels>> {
        match self {
            Self::Unseen { .. } => None,
            Self::Seen { at } => Some(at),
            Self::Lost { last, .. } => Some(last),
        }
    }

    fn seen_at(&mut self, at: Point<Pixels>) {
        *self = Self::Seen { at };
    }

    /// The look at `now` found no badge: the first miss starts the grace.
    fn missed(&mut self, now: Instant) {
        *self = match *self {
            Self::Unseen { since } => Self::Unseen {
                since: since.or(Some(now)),
            },
            Self::Seen { at } => Self::Lost {
                last: at,
                since: now,
            },
            lost @ Self::Lost { .. } => lost,
        };
    }

    /// Whether the badge is on screen or off it for less than the grace.
    fn within_grace(self, now: Instant) -> bool {
        match self {
            Self::Unseen { since: None } | Self::Seen { .. } => true,
            Self::Unseen { since: Some(at) } | Self::Lost { since: at, .. } => {
                badge_within_grace(now, at)
            }
        }
    }
}

/// A message effect whose badge is off screen this long has ended
/// (tdesktop removes it once its view is gone).
const BADGE_GRACE: Duration = Duration::from_millis(400);
/// How far a moved badge is looked for.
const REBIND_RADIUS: f32 = 160.0;
/// `Sticker::MessageEffectSize`: twice the big emoji's 112 px.
const MESSAGE_EFFECT_SIDE: f32 = 224.0;

/// Whether a badge missing since `at` is still within its grace at `now`.
fn badge_within_grace(now: Instant, at: Instant) -> bool {
    now.saturating_duration_since(at) < BADGE_GRACE
}

/// Whether an effect that waits for its sticker until `until` has waited long enough by `now`.
fn sticker_wait_over(now: Instant, until: Instant) -> bool {
    now >= until
}

/// Whether the Premium sticker effect of message `key` is playing or waiting.
pub(super) fn premium_playing(key: Key) -> bool {
    with_active(|active| {
        active
            .iter()
            .any(|a| a.is_premium() && (a.effect.chat_id.0, a.effect.message_id.0) == key)
    })
}

/// Whether the effect of message `key`, sent with an effect, is playing
/// or waiting for its animation.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) fn message_effect_playing(key: Key) -> bool {
    with_active(|active| {
        active
            .iter()
            .any(|a| a.is_message() && (a.effect.chat_id.0, a.effect.message_id.0) == key)
    })
}

/// The emoji effects playing or waiting over message `key`: each one's
/// effect, and whether it started.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(crate) fn emoji_effects_on(key: Key) -> Vec<(EmojiEffect, bool)> {
    with_active(|active| {
        active
            .iter()
            .filter(|a| a.is_emoji())
            .filter(|a| (a.effect.chat_id.0, a.effect.message_id.0) == key)
            .map(|a| (a.effect.clone(), a.started()))
            .collect()
    })
}

/// Queue the effect of a Premium sticker. Dropped when too many wait.
pub(super) fn push_premium(effect: EmojiEffect, outgoing: bool, now: Instant) {
    with_active(|active| {
        if chat_is_full(active, effect.chat_id) {
            return;
        }
        active.push(Active {
            seed: 0,
            outgoing,
            effect,
            head: next_head(),
            playback: Playback::Waiting {
                until: now + START_WAIT,
            },
            kind: EffectKind::Premium,
        });
    });
}

/// Queue the effect of a message sent with an effect, centred on its badge.
/// `wait` is how long its animation may take to arrive.
pub(super) fn push_message(
    effect: EmojiEffect,
    outgoing: bool,
    effect_id: i64,
    wait: Duration,
    now: Instant,
) {
    with_active(|active| {
        if chat_is_full(active, effect.chat_id) {
            return;
        }
        active.push(Active {
            seed: 0,
            outgoing,
            effect,
            head: next_head(),
            playback: Playback::Waiting { until: now + wait },
            kind: EffectKind::Message(MessageEffectPlay {
                effect_id,
                badge: BadgeTrack::Unseen { since: None },
            }),
        });
    });
}

/// Follow each message effect of `chat` to its badge. A message gets its
/// final id while its effect plays (`updateMessageSendSucceeded`): the
/// badge is then found again by where it was. An effect whose badge is
/// gone for good ends.
fn follow_badges(chat: ChatId, now: Instant) {
    with_active(|active| {
        for a in active.iter_mut() {
            if a.effect.chat_id != chat {
                continue;
            }
            let EffectKind::Message(play) = &mut a.kind else {
                continue;
            };
            let key = (a.effect.chat_id.0, a.effect.message_id.0);
            if let Some(seen) = super::message_effect_badge::seen(key) {
                play.badge.seen_at(seen.bounds.origin);
                continue;
            }
            let moved = play.badge.last().and_then(|last| {
                super::message_effect_badge::nearest(
                    key.0,
                    play.effect_id,
                    a.outgoing,
                    last,
                    px(REBIND_RADIUS),
                )
            });
            match moved {
                Some((new_key, seen)) => {
                    a.effect.message_id = MessageId(new_key.1);
                    play.badge.seen_at(seen.bounds.origin);
                }
                None => play.badge.missed(now),
            }
        }
    });
}

/// tdesktop `computeRect` for a message effect: centred on the badge's
/// picture, then moved a third of the effect's width toward the middle of
/// the chat (to the left for a message on the right). `badge` is the
/// picture's (left, top, right, bottom).
fn message_effect_origin(badge: (f32, f32, f32, f32), side: f32, outgoing: bool) -> (f32, f32) {
    let (left, top, right, bottom) = badge;
    let shift = if outgoing { -side / 3.0 } else { side / 3.0 };
    (
        shift + left + ((right - left) - side) / 2.0,
        top + ((bottom - top) - side) / 2.0,
    )
}

/// A history list is being rebuilt: forget where the emoji and effect
/// badges were, except those of the chats `keep` names (shown by another
/// window).
fn begin_pass(keep: &dyn Fn(i64) -> bool) {
    with_anchors(|anchors| anchors.retain(|key, _| keep(key.0)));
    super::message_effect_badge::begin_pass(keep);
}

/// The account on screen is leaving: the anchors, badges and effects noted
/// by chat id belong to it, and a chat id of the next account must not
/// find them.
pub(super) fn forget_account_notes() {
    begin_pass(&|_| false);
    with_active(|active| active.clear());
}

fn anchor(key: Key) -> Option<Bounds<Pixels>> {
    with_anchors(|anchors| anchors.get(&key).copied())
}

#[cfg(test)]
pub(super) fn move_anchor(key: Key, by: Pixels) {
    with_anchors(|anchors| {
        if let Some(anchor) = anchors.get_mut(&key) {
            anchor.origin.y += by;
        }
    });
}

/// An invisible child that notes where a lone emoji is painted: the whole
/// block for a sticker, the first `glyph` points of it for a large glyph.
fn anchor_tracker(key: Key, glyph: Option<f32>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |block, _, window, _| {
            // A glyph is the first thing in the block; the rest is the
            // time footer's reserved space.
            let bounds = match glyph {
                Some(glyph) => Bounds::new(
                    block.origin,
                    size(
                        block.size.width.min(px(glyph)),
                        block.size.height.min(px(glyph * GLYPH_LINE)),
                    ),
                ),
                None => block,
            };
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.size.width > Pixels::ZERO && visible.size.height > Pixels::ZERO {
                with_anchors(|anchors| {
                    anchors.insert(key, bounds);
                });
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// A lone emoji message (`msg_key` is chat id, message id) that plays an
/// effect when clicked. `glyph`: the emoji's size when it is a large glyph
/// at the block's start; `None` when the block is the sticker.
pub(super) fn tappable(
    block: Stateful<Div>,
    msg_key: (i64, u64),
    glyph: Option<f32>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let key = (msg_key.0, msg_key.1 as i64);
    block
        .relative()
        .child(anchor_tracker(key, glyph))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                if event.click_count == 1
                    && !this.selecting_in(ChatId(key.0))
                    && !gpui_kit::base::TextSelection::has_selection(window, cx)
                {
                    this.tap_animated_emoji(ChatId(key.0), MessageId(key.1));
                    cx.notify();
                }
            }),
        )
        .into_any_element()
}

/// Where the effect goes: `side` square, hugging the bubble's outer side
/// like tdesktop's `computeRect`, centred on the emoji, moved by `shift`.
/// Returns the top-left corner. `anchor` is (left, top, right, bottom).
fn effect_origin(
    anchor: (f32, f32, f32, f32),
    side: f32,
    outgoing: bool,
    shift: (f32, f32),
) -> (f32, f32) {
    let (left, top, right, bottom) = anchor;
    let edge = side / 40.0;
    let x = if outgoing {
        right + edge - side
    } else {
        left - edge
    };
    let y = (top + bottom - side) / 2.0;
    (x + shift.0, y + shift.1)
}

/// tdesktop `checkDelayed`: whether another effect may start beside the
/// ones playing, given each one's elapsed and total time.
fn may_start(playing: &[(Duration, Duration)]) -> bool {
    if playing.len() >= MAX_PLAYS || playing.iter().any(|(at, _)| *at < SMALL_DELAY) {
        return false;
    }
    // Three or more at once: wait until one is half played.
    playing.len() < 3 || playing.iter().any(|(at, total)| *at * 2 > *total)
}

/// The edge of `active`'s effect in points.
fn effect_side(active: &Active) -> f32 {
    if active.is_message() {
        MESSAGE_EFFECT_SIDE
    } else if active.is_premium() {
        let key = (active.effect.chat_id.0, active.effect.message_id.0);
        premium_sticker_effect::anchor(key)
            .map(|sticker| premium_sticker_effect::effect_rect(sticker, active.outgoing).0)
            .unwrap_or(premium_sticker_effect::DEFAULT_SIDE)
    } else {
        EMOJI_EFFECT_SIDE
    }
}

/// How far `view` played and its length; zero while it waits for its
/// first frame (it counts as just started).
fn progress(view: &StickerView) -> (Duration, Duration) {
    view.progress().unwrap_or((Duration::ZERO, Duration::ZERO))
}

/// Whether an effect given its view at `given` still plays at `now`: until
/// its head played it through, or (a view no longer drawn) its length plus
/// the start wait on the executor clock.
fn still_playing(view: &StickerView, given: Instant, now: Instant) -> bool {
    match view.progress() {
        Some((pos, total)) => {
            pos < total && now.saturating_duration_since(given) < total + START_WAIT
        }
        None => now.saturating_duration_since(given) < START_WAIT,
    }
}

/// A shift in `-SHIFT_SHARE..=SHIFT_SHARE` of `size` on each axis, from
/// `seed`.
fn shift_for(seed: u64, size: f32) -> (f32, f32) {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    let unit = |bits: u64| (bits & 0xFFFF) as f32 / 65535.0 * 2.0 - 1.0;
    (
        unit(x) * SHIFT_SHARE * size,
        unit(x >> 16) * SHIFT_SHARE * size,
    )
}

fn message_is_outgoing(session: &Session, effect: &EmojiEffect) -> Option<bool> {
    session
        .histories
        .get(&effect.chat_id.0)
        .and_then(|history| history.messages.get(&effect.message_id.0))
        .map(|message| message.is_outgoing)
}

/// The emoji the message holds, for the "watching" action.
fn message_emoji(session: &Session, effect: &EmojiEffect) -> String {
    let text = session
        .histories
        .get(&effect.chat_id.0)
        .and_then(|history| history.messages.get(&effect.message_id.0))
        .and_then(|message| match &message.content {
            MessageContent::Text(text) => Some(text.text.trim().to_string()),
            _ => None,
        })
        .filter(|text| !text.is_empty());
    text.unwrap_or_else(|| effect.sticker.emoji.clone())
}

impl QuillApp {
    /// The history of the window being built is rebuilt: its lone emoji and
    /// effect badges are noted again as its rows paint. The notes of the
    /// chats other windows show stay.
    pub(super) fn begin_effect_notes_pass(&self) {
        let own = self.viewed_chat().map(|chat| chat.0);
        let others: Vec<i64> = self
            .chats_on_screen()
            .into_iter()
            .filter(|chat| Some(*chat) != own)
            .collect();
        begin_pass(&|chat| others.contains(&chat));
    }

    /// A lone emoji was clicked: ask TDLib for its effect. The answer is
    /// queued in the session and starts in [`Self::emoji_effect_overlay`].
    pub(super) fn tap_animated_emoji(&mut self, chat_id: ChatId, message_id: MessageId) {
        // tdesktop `emojiStickerClicked`: the sticker plays again too.
        self.replay_lone_emoji(chat_id, message_id);
        if let Some(live) = self.live.as_mut() {
            // A 404 (no effect for this emoji) comes back as an error that
            // needs no notice; the usual animation is all there is.
            let _ = live.driver.click_animated_emoji(chat_id, message_id);
        }
    }

    /// Start the effects the session queued and draw the ones playing, over
    /// the conversation of the window being built (its `viewed_chat`; each
    /// window draws its own chat's). `window_active`: that window is the
    /// active one. `None` when nothing plays there.
    pub(super) fn emoji_effect_overlay(
        &mut self,
        window_active: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.viewed_chat()?;
        let now = cx.background_executor().now();
        self.premium_autoplay(cx);
        self.message_effects_pass(window_active, cx);
        // The live session's, else a screenshot demo's.
        let queued = match self.live.as_mut() {
            Some(live) => live
                .driver
                .session
                .stickers
                .interactions
                .take_fresh(now, START_WAIT),
            None => self
                .demo_session
                .as_mut()
                .map(|session| session.stickers.interactions.take_fresh(now, START_WAIT))
                .unwrap_or_default(),
        };
        let none_here = || with_active(|active| active.iter().all(|a| a.effect.chat_id != open));
        if queued.is_empty() && none_here() {
            return None;
        }
        if !queued.is_empty() {
            let started = now;
            let seed_clock = Instant::now();
            let outgoing: Vec<Option<bool>> = {
                let session = self.session();
                queued
                    .iter()
                    .map(|effect| session.and_then(|s| message_is_outgoing(s, effect)))
                    .collect()
            };
            with_active(|active| {
                for (effect, outgoing) in queued.into_iter().zip(outgoing) {
                    // Only for a message on screen; a few play at once and
                    // the rest wait.
                    let key = (effect.chat_id.0, effect.message_id.0);
                    if anchor(key).is_none() || chat_is_full(active, effect.chat_id) {
                        continue;
                    }
                    active.push(Active {
                        seed: (effect.message_id.0 as u64)
                            ^ (seed_clock.elapsed().as_nanos() as u64),
                        outgoing: outgoing.unwrap_or(false),
                        effect,
                        head: next_head(),
                        playback: Playback::Waiting {
                            until: started + START_WAIT,
                        },
                        kind: EffectKind::Emoji,
                    });
                }
            });
        }
        follow_badges(open, now);
        let shown = self.chats_on_screen();
        self.advance_effects(open, &shown, now, cx);
        let drawn: Vec<Drawn> = with_active(|active| {
            active
                .iter()
                .filter(|a| a.effect.chat_id == open)
                .filter_map(|a| {
                    Some(Drawn {
                        key: (a.effect.chat_id.0, a.effect.message_id.0),
                        outgoing: a.outgoing,
                        seed: a.seed,
                        premium: a.is_premium(),
                        message: a.is_message(),
                        view: a.playing()?.0.clone(),
                        painted: Cell::new(None),
                    })
                })
                .collect()
        });
        if none_here() {
            return None;
        }
        let fps = drawn
            .iter()
            .map(|effect| effect.view.fps())
            .max()
            .unwrap_or(0)
            .max(OPENING_FPS);
        let drawn = Rc::new(drawn);
        let every_one_drawn = with_active(|active| {
            active
                .iter()
                .filter(|a| a.effect.chat_id == open)
                .all(|a| a.started())
        });
        if every_one_drawn {
            let effects = drawn.clone();
            let still = move |draw: TickDraw| effects.iter().all(|effect| effect.stays(draw));
            self.request_app_tick_unless(Rc::new(still), fps, cx);
        } else {
            self.request_app_tick(fps, cx);
        }
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    for effect in drawn.iter() {
                        let bounds = effect.bounds();
                        effect.painted.set(bounds);
                        if let Some(bounds) = bounds {
                            effect.view.paint(bounds, window);
                        }
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    /// Give each waiting effect of `open` (the chat of the window being
    /// built) its decoded sticker, tell the partner an incoming one is being
    /// watched, and drop what ended or timed out there. The effects of a
    /// chat no window shows (`shown`) go; other windows' wait for their own
    /// pass.
    fn advance_effects(
        &mut self,
        open: ChatId,
        shown: &[i64],
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        let mut watched: Vec<EmojiEffect> = Vec::new();
        let mut replays: Vec<(ChatId, MessageId)> = Vec::new();
        let waiting: Vec<(usize, i32)> = with_active(|active| {
            active
                .iter()
                .enumerate()
                .filter(|(_, a)| !a.started() && a.effect.chat_id == open)
                .map(|(i, a)| (i, a.effect.sticker.file_id.0))
                .collect()
        });
        let mut views: Vec<(usize, Option<StickerView>)> = Vec::new();
        for (index, _) in &waiting {
            let Some(ask) = with_active(|active| {
                active.get(*index).map(|a| {
                    let sticker = &a.effect.sticker;
                    effect_ask(
                        sticker.file_id,
                        sticker.format,
                        a.head,
                        effect_side(a),
                        a.outgoing,
                    )
                })
            }) else {
                continue;
            };
            views.push((*index, self.sticker_view(ask, cx)));
        }
        with_active(|active| {
            for (index, view) in views {
                // tdesktop `checkDelayed` counts one history's effects.
                let playing: Vec<(Duration, Duration)> = active
                    .iter()
                    .filter(|a| a.effect.chat_id == open)
                    .filter_map(|a| a.playing())
                    .map(|(view, _)| progress(view))
                    .collect();
                // `sticker_view` ran between collecting `index` and here; if
                // the list shrank meanwhile, skip rather than index past it.
                let Some(entry) = active.get_mut(index) else {
                    continue;
                };
                if let Some(view) = view
                    && may_start(&playing)
                {
                    // Plays once from its first frame, whatever the loop
                    // setting says.
                    entry.playback = Playback::Playing { view, given: now };
                    // tdesktop `stickerClearLoopPlayed` as an interaction
                    // starts: the lone emoji under it plays along.
                    if entry.is_emoji() {
                        replays.push((entry.effect.chat_id, entry.effect.message_id));
                    }
                    if entry.effect.incoming {
                        watched.push(entry.effect.clone());
                    }
                }
            }
            active.retain(|a| {
                if a.effect.chat_id != open {
                    return shown.contains(&a.effect.chat_id.0);
                }
                let badge_ok = match &a.kind {
                    EffectKind::Message(play) => play.badge.within_grace(now),
                    EffectKind::Emoji | EffectKind::Premium => true,
                };
                badge_ok
                    && match &a.playback {
                        Playback::Playing { view, given } => still_playing(view, *given, now),
                        Playback::Waiting { until } => !sticker_wait_over(now, *until),
                    }
            });
        });
        for (chat_id, message_id) in replays {
            self.replay_lone_emoji(chat_id, message_id);
        }
        for effect in watched {
            let chat_id = effect.chat_id;
            // The effect that started, not the first one of its chat.
            let emoji = self
                .session()
                .map(|s| message_emoji(s, &effect))
                .unwrap_or_else(|| effect.sticker.emoji.clone());
            let now_ms = quill::clock::SystemTime::now()
                .duration_since(quill::clock::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            if let Some(live) = self.live.as_mut() {
                let _ = live
                    .driver
                    .send_watching_animations(chat_id, &emoji, now_ms);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BADGE_GRACE, MAX_QUEUED, SHIFT_SHARE, START_WAIT, badge_within_grace, effect_origin,
        forget_account_notes, may_start, push_premium, shift_for, sticker_wait_over, with_active,
    };
    use quill::clock::Instant;
    use std::time::Duration;

    #[test]
    fn a_missing_badge_ends_the_effect_at_the_grace() {
        let at = Instant::now();
        let ms = Duration::from_millis;
        assert!(badge_within_grace(at, at));
        assert!(badge_within_grace(at + ms(399), at));
        assert!(!badge_within_grace(at + BADGE_GRACE, at));
        // A clock that reads earlier than the mark never ends it.
        assert!(badge_within_grace(at, at + ms(5)));
    }

    #[test]
    fn a_sticker_is_waited_for_until_the_wait_is_over() {
        let queued = Instant::now();
        let until = queued + START_WAIT;
        let ms = Duration::from_millis;
        assert!(!sticker_wait_over(queued + ms(1999), until));
        assert!(sticker_wait_over(until, until));
        // A clock that reads earlier than the start never ends the wait.
        assert!(!sticker_wait_over(queued, until + ms(5)));
    }

    #[test]
    fn effect_hugs_the_bubble_side_and_centres_on_the_emoji() {
        let anchor = (100.0, 300.0, 148.0, 348.0);
        let side = 240.0;
        let (x, y) = effect_origin(anchor, side, false, (0.0, 0.0));
        assert_eq!((x, y), (94.0, 204.0));
        let (x, _) = effect_origin(anchor, side, true, (0.0, 0.0));
        assert_eq!(x, -86.0);
    }

    #[test]
    fn shift_stays_within_a_share_of_the_emoji() {
        for seed in 0..500 {
            let (x, y) = shift_for(seed, 50.0);
            assert!(x.abs() <= SHIFT_SHARE * 50.0 + 1e-4);
            assert!(y.abs() <= SHIFT_SHARE * 50.0 + 1e-4);
        }
        assert_ne!(shift_for(1, 50.0), shift_for(2, 50.0));
    }

    #[test]
    fn effects_wait_like_tdesktop_check_delayed() {
        let ms = Duration::from_millis;
        assert!(may_start(&[]));
        // Too soon after the last start.
        assert!(!may_start(&[(ms(100), ms(2000))]));
        assert!(may_start(&[(ms(300), ms(2000))]));
        // Three playing: one must be half played.
        let three = [
            (ms(300), ms(2000)),
            (ms(400), ms(2000)),
            (ms(500), ms(2000)),
        ];
        assert!(!may_start(&three));
        let half = [
            (ms(300), ms(2000)),
            (ms(400), ms(2000)),
            (ms(1500), ms(2000)),
        ];
        assert!(may_start(&half));
        // Five is the limit.
        assert!(!may_start(&[(ms(1500), ms(2000)); 5]));
    }

    fn effect_in(chat: i64) -> quill::emoji_interaction::EmojiEffect {
        use quill::ids::{ChatId, FileId, MessageId};
        use quill::telegram::envelope::{StickerFormat, StickerItem};
        quill::emoji_interaction::EmojiEffect {
            chat_id: ChatId(chat),
            message_id: MessageId(1),
            sticker: StickerItem {
                custom_emoji_id: None,
                id: 1,
                set_id: 0,
                emoji: "x".into(),
                width: 512,
                height: 512,
                format: StickerFormat::Tgs,
                file_id: FileId(1),
                thumb_file_id: None,
                thumb_width: 0,
                thumb_height: 0,
                premium: None,
            },
            incoming: false,
        }
    }

    /// 09-085: an account switch drops the effects of the account that left.
    #[test]
    fn leaving_the_account_drops_its_effects() {
        push_premium(effect_in(1), false, Instant::now());
        assert!(with_active(|active| !active.is_empty()));
        forget_account_notes();
        assert!(with_active(|active| active.is_empty()));
    }

    /// Round 14 (area B, finding 11): the cap is per chat, so effects
    /// waiting for a minimized window's chat never drop another window's.
    #[test]
    fn a_full_chat_does_not_hold_back_another_chats_effects() {
        let now = Instant::now();
        for _ in 0..MAX_QUEUED + 2 {
            push_premium(effect_in(1), false, now);
        }
        push_premium(effect_in(2), false, now);
        let per_chat = |chat: i64| {
            with_active(|active| active.iter().filter(|a| a.effect.chat_id.0 == chat).count())
        };
        assert_eq!(per_chat(1), MAX_QUEUED);
        assert_eq!(per_chat(2), 1);
    }
}
