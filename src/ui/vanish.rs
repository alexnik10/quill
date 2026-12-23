//! Telegram's delete animation (tdesktop `Ui::ThanosEffect`, from
//! Telegram iOS): a deleted message crumbles into dust from left to right.
//! The dust drifts up and away and fades; the gap it leaves closes with
//! a half-sine ease.
//!
//! tdesktop snapshots the message and turns every pixel into a particle.
//! GPUI can't read back what it drew, so the dust takes its colors from
//! what the message is made of:
//! - the bubble's fill, with a share of grains in its text color;
//! - for a photo, the colors of its preview.
//!
//! The real message stays on screen until the crumbling front passes it,
//! cut away at that front (`CutLeft`), so the text is there until its dust
//! takes over.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::{ChatId, ChatMessage, MessageId, RequestId};
use quill::state::HistoryMessage;
use quill::telegram::envelope::MessageContent;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// The crumbling front crosses the message in this long (tdesktop's
/// particles start over the first 0.8 of their phase, ~0.5 s).
const WIPE: f32 = 0.45;
/// tdesktop `kBaseDuration` / `kPerPixelDuration` / `kMaxDuration`: the gap
/// closes in 400 ms plus 0.15 ms per pixel of height, at most 600 ms.
const COLLAPSE_BASE: f32 = 0.4;
const COLLAPSE_PER_PX: f32 = 0.000_15;
const COLLAPSE_MAX: f32 = 0.6;
/// The last grain is gone by then.
const DUST_LIFE: f32 = 2.0;

/// Rows key part when the dissolves cannot be read (their cell is borrowed).
const VANISH_BUSY: u64 = u64::MAX;
/// About this many grains per message at most (they get coarser beyond).
const MAX_GRAINS: f32 = 7000.;
/// The bubble's corner radius, in points.
const BUBBLE_RADIUS: f32 = 14.;
/// A delete that never lands (failed, offline) stops waiting after this.
const VANISH_WAIT: Duration = Duration::from_secs(10);

mod painted;
mod settle;
use settle::held_request;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) use painted::painted;
pub(super) use painted::painted_now;
pub(super) use painted::{bubble_tracker, row_tracker, window_closed};
/// One grain of dust.
#[derive(Clone, Copy)]
struct Grain {
    /// Where it starts (window points) and its size.
    x: f32,
    y: f32,
    size: f32,
    /// Seconds after the start that the front reaches it.
    release: f32,
    /// Its drift (points per second) and how long it stays opaque.
    vx: f32,
    vy: f32,
    hold: f32,
    color: Hsla,
}

/// Grains rise like smoke: tdesktop adds 80 px/s² against gravity.
const LIFT: f32 = 90.;
/// Seconds over which a released grain picks up speed.
const EASE_IN: f32 = 0.35;
/// How long a grain takes to fade once it lets go.
const FADE: f32 = 0.5;

impl Grain {
    /// Where the grain is and how opaque, `t` seconds into the effect.
    fn at(&self, t: f32) -> Option<(f32, f32, f32)> {
        let age = t - self.release;
        if age < 0. {
            return None;
        }
        // Integral of a smoothstep ramp: it eases into its motion.
        let moving = if age < EASE_IN {
            age.powi(3) / EASE_IN.powi(2) - age.powi(4) / (2. * EASE_IN.powi(3))
        } else {
            EASE_IN / 2. + (age - EASE_IN)
        };
        let alpha = if age < self.hold {
            1.
        } else {
            1. - (age - self.hold) / FADE
        };
        (alpha > 0.).then_some((
            self.x + self.vx * moving,
            self.y + self.vy * moving - 0.5 * LIFT * moving * moving,
            alpha,
        ))
    }
}

/// A small, deterministic generator per message.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// What the dust is colored like.
pub(super) struct Palette {
    fill: Hsla,
    text: Hsla,
    /// A photo's preview: its colors over the top of the bubble.
    picture: Option<image::RgbaImage>,
}

/// Lay grains over `area`: a grid of square cells, each released when
/// the front reaches it.
fn grains(seed: u64, area: Bounds<Pixels>, palette: &Palette) -> Vec<Grain> {
    let (left, top) = (area.left() / px(1.), area.top() / px(1.));
    let (width, height) = (area.size.width / px(1.), area.size.height / px(1.));
    if width <= 0. || height <= 0. {
        return Vec::new();
    }
    // Fine grains (tdesktop goes down to a device pixel), coarser only
    // where a big message would need too many.
    let cell = (width * height / MAX_GRAINS).sqrt().max(1.5);
    // Nothing comes off the bubble's rounded corners.
    let radius = BUBBLE_RADIUS.min(height / 2.).min(width / 2.);
    let outside_corner = |x: f32, y: f32| {
        let dx = (radius - x).max(x - (width - radius)).max(0.);
        let dy = (radius - y).max(y - (height - radius)).max(0.);
        dx * dx + dy * dy > radius * radius
    };
    let (cols, rows) = (
        (width / cell).ceil() as usize,
        (height / cell).ceil() as usize,
    );
    let mut random = Random(seed | 1);
    // A photo fills the bubble's width from the top.
    let picture_height = palette.picture.as_ref().map_or(0., |picture| {
        (width * picture.height() as f32 / picture.width().max(1) as f32).min(height)
    });
    let mut grains = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let (gx, gy) = (col as f32 * cell, row as f32 * cell);
            if outside_corner(gx + cell / 2., gy + cell / 2.) {
                continue;
            }
            // A zero-sized picture has no pixel to sample: fall through to
            // the fill.
            let pixel = palette
                .picture
                .as_ref()
                .filter(|_| gy < picture_height)
                .and_then(|picture| {
                    let px_x = ((gx / width) * picture.width() as f32) as u32;
                    let px_y = ((gy / picture_height) * picture.height() as f32) as u32;
                    picture.get_pixel_checked(
                        px_x.min(picture.width().saturating_sub(1)),
                        px_y.min(picture.height().saturating_sub(1)),
                    )
                });
            let color = match pixel {
                Some(pixel) => Hsla::from(rgba(
                    (u32::from(pixel[0]) << 24)
                        | (u32::from(pixel[1]) << 16)
                        | (u32::from(pixel[2]) << 8)
                        | 0xff,
                )),
                // Text sits inside the padding; about one grain in six there
                // takes its color, so words leave lighter specks.
                _ if gx > 8.
                    && gx < width - 8.
                    && gy > 6.
                    && gy < height - 6.
                    && random.next() < 0.16 =>
                {
                    palette.text
                }
                _ => {
                    let shade = (random.next() - 0.5) * 0.06;
                    Hsla {
                        l: (palette.fill.l + shade).clamp(0., 1.),
                        ..palette.fill
                    }
                }
            };
            let direction = random.next() * std::f32::consts::TAU;
            // tdesktop: 32–64 px/s (16–32 pt at 2×), sped up 1.65×.
            let speed = 26. + random.next() * 26.;
            grains.push(Grain {
                x: left + gx,
                y: top + gy,
                size: cell,
                release: (gx / width) * WIPE + random.next() * 0.06,
                vx: direction.cos() * speed,
                vy: direction.sin() * speed,
                hold: 0.35 + random.next() * 0.9,
                color,
            });
        }
    }
    grains
}

/// Consecutive frames a borrow conflict may keep the tick going: about two
/// seconds at 60 fps. A borrow that never lets go then goes idle instead of
/// ticking forever.
const MAX_CONFLICT_FRAMES: u16 = 120;

/// Count one more conflicted frame; true while the run is within the bound.
/// The count is reset by the caller on the first clean borrow.
fn conflict_keeps_running(conflicts: &std::cell::Cell<u16>) -> bool {
    let frames = conflicts.get().saturating_add(1);
    conflicts.set(frames);
    if frames == MAX_CONFLICT_FRAMES + 1 {
        // Once per conflict streak: the count is only reset by a clean borrow.
        eprintln!("quill: vanish: dissolve list stayed borrowed; the tick is stopped");
    }
    frames <= MAX_CONFLICT_FRAMES
}

/// Where the dissolves read the time. Every instant they judge comes from
/// here: when a delete was asked for, the frame's pin, and a read before
/// any pin.
#[derive(Clone, Copy, Debug)]
pub(super) enum VanishClock {
    // Only `initial` builds it, and that is compiled out in a test with the
    // `demo-capture` feature, so `Wall` is unused there.
    #[cfg_attr(test, cfg_attr(feature = "demo-capture", allow(dead_code)))]
    Wall,
    /// Tests: time stands at this instant until the test moves it, so no
    /// phase depends on how fast the runner is.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    Manual(Instant),
}

/// Wall time in production. In a demo-capture test every app starts on a
/// stopped clock, whichever constructor built it, so no test dissolves on
/// the wall clock.
impl Default for VanishClock {
    fn default() -> Self {
        Self::initial()
    }
}

impl VanishClock {
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    fn initial() -> Self {
        Self::Manual(Instant::now())
    }

    #[cfg(test)]
    #[cfg(not(feature = "demo-capture"))]
    fn initial() -> Self {
        Self::Wall
    }

    #[cfg(not(test))]
    fn initial() -> Self {
        Self::Wall
    }

    fn now(self) -> Instant {
        match self {
            Self::Wall => Instant::now(),
            #[cfg(test)]
            #[cfg(feature = "demo-capture")]
            Self::Manual(at) => at,
        }
    }
}

/// The delete a ghost waits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Deletion {
    /// A `deleteMessages` Quill sent: its answer (refused: the message
    /// stays and the ghost goes) and the message leaving the history
    /// (`message_deleted`) both end the wait.
    Sent(RequestId),
    /// A delete applied here, with no answer to wait for (the demo): only
    /// the message leaving ends the wait.
    Local,
}

/// Where a ghost is: waiting for the deletion to land, or crumbling.
enum GhostStage {
    /// Deletion requested at this instant, not landed yet.
    Waiting {
        deletion: Deletion,
        requested: Instant,
    },
    /// The message left the history at `started`: the animation's clock.
    /// `deletion` is still the `Sent` request until its answer is taken
    /// (the update that removed the message can come first), so the ack
    /// of a delete that landed first is not left behind.
    Crumbling {
        started: Instant,
        grains: Rc<Vec<Grain>>,
        deletion: Deletion,
    },
}

pub(super) struct Vanishing {
    message: HistoryMessage,
    stage: GhostStage,
    /// The row's height and the bubble (window points) when deleted.
    row: Option<Bounds<Pixels>>,
    bubble: Option<Bounds<Pixels>>,
    palette: Palette,
}

/// Whether any ghost is on screen and moving: a waiting one shows nothing
/// and one that is over is only waiting to be pruned.
fn animating(ghosts: &[Vanishing], now: Instant) -> bool {
    ghosts
        .iter()
        .any(|ghost| !ghost.is_waiting() && ghost.phase(now) != Phase::Done)
}

/// How far a crumbling message has got, as far as the history rows care:
/// the rows change when this does, never while the animation runs on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Phase {
    /// Deletion requested, not landed yet: the message is still whole.
    Intact,
    /// The message (cut away, then its gap closing) is among the rows.
    InRows,
    /// Only dust is left, painted over the history.
    Dust,
    /// Nothing left to show: due to be dropped.
    Done,
}

impl Vanishing {
    fn is(&self, chat_id: ChatId, id: MessageId) -> bool {
        self.message.chat_id == chat_id && self.message.id == id
    }

    fn is_waiting(&self) -> bool {
        matches!(self.stage, GhostStage::Waiting { .. })
    }

    fn phase(&self, now: Instant) -> Phase {
        if let GhostStage::Waiting { requested, .. } = self.stage {
            // A clock behind the request counts as no time passed.
            let waited = now
                .checked_duration_since(requested)
                .unwrap_or(Duration::ZERO);
            return if waited < VANISH_WAIT {
                Phase::Intact
            } else {
                Phase::Done
            };
        }
        let t = self.elapsed(now).unwrap_or(0.);
        if t >= DUST_LIFE {
            Phase::Done
        } else if self.row.is_some() && t < WIPE + self.collapse() {
            Phase::InRows
        } else {
            Phase::Dust
        }
    }

    /// Seconds into the animation at `now`, the instant the rest of the
    /// vanish logic judges (`vanish_now`), so paint, the rows hash and the
    /// remeasure all agree.
    fn elapsed(&self, now: Instant) -> Option<f32> {
        let GhostStage::Crumbling { started, .. } = self.stage else {
            return None;
        };
        Some(
            now.checked_duration_since(started)
                .unwrap_or(Duration::ZERO)
                .as_secs_f32(),
        )
    }

    fn collapse(&self) -> f32 {
        let height = self.row.map_or(0., |row| row.size.height / px(1.));
        (COLLAPSE_BASE + height * COLLAPSE_PER_PX).min(COLLAPSE_MAX)
    }
}

/// A photo's preview, for coloring its dust.
fn picture_of(message: &HistoryMessage) -> Option<image::RgbaImage> {
    let MessageContent::Photo(photo) = &message.content else {
        return None;
    };
    let mini = photo.minithumbnail.as_ref()?;
    super::image_decode::decode_image(&mini.data, None, super::image_decode::DecodeSize::FULL).ok()
}

impl QuillApp {
    /// Remember the messages about to be deleted — where they are on
    /// screen and what they look like — so they can crumble once the
    /// deletion lands. `true` when a ghost now holds the request of a
    /// [`Deletion::Sent`]: only then does the caller register it with
    /// `RequestAcks::expect` (`settle_ghosts` takes the answer, or forgets
    /// the request when the wait runs out), so a request no ghost holds
    /// leaves nothing in the acks.
    pub(super) fn begin_vanish(
        &self,
        chat_id: ChatId,
        ids: &[MessageId],
        deletion: Deletion,
    ) -> bool {
        // `ThanosEffect::Supported`: not with "Effects in messages" or
        // interface animations saving power.
        if quill::power_saving::on(quill::power_saving::Flag::ChatEffects)
            || quill::power_saving::reduce_motion_now()
        {
            return false;
        }
        let Some(history) = self.session().and_then(|s| s.histories.get(&chat_id.0)) else {
            return false;
        };
        let now = self.vanish_clock_now();
        // A borrow conflict drops the request: the message just vanishes
        // without the effect.
        let Ok(mut vanishing) = self.history.vanishing.try_borrow_mut() else {
            return false;
        };
        let mut held = false;
        for id in ids {
            let Some(message) = history.messages.get(&id.0) else {
                continue;
            };
            // A second request for a message already waiting or crumbling
            // would draw a second ghost over the first.
            if vanishing.iter().any(|ghost| {
                ghost.message.chat_id == message.chat_id && ghost.message.id == message.id
            }) {
                continue;
            }
            let (row, bubble) = painted_now(ChatMessage::new(chat_id, *id))
                .map_or((None, None), |(row, bubble)| {
                    ((row.size.height > px(0.)).then_some(row), bubble)
                });
            let palette = Palette {
                fill: Hsla::from(if message.is_outgoing {
                    super::chat_theme::accent_strong()
                } else {
                    super::chat_theme::bg_bubble_incoming()
                }),
                text: Hsla::from(if message.is_outgoing {
                    super::chat_theme::text_on_fill()
                } else {
                    super::chat_theme::text_bright()
                }),
                picture: picture_of(message),
            };
            held = true;
            vanishing.push(Vanishing {
                message: message.clone(),
                stage: GhostStage::Waiting {
                    deletion,
                    requested: now,
                },
                row,
                bubble,
                palette,
            });
        }
        held
    }

    /// Put the crumbling messages back among `messages` (oldest first)
    /// while their gap closes; drop the finished ones.
    pub(super) fn merge_vanishing(&self, messages: &mut Vec<HistoryMessage>) {
        let now = self.vanish_now();
        self.prune_vanishing(now);
        // A borrow conflict leaves the rows as they are for this frame.
        let Ok(mut vanishing) = self.history.vanishing.try_borrow_mut() else {
            return;
        };
        // An emptied chat has no first message: it is the chat shown.
        let chat = messages
            .first()
            .map(|m| m.chat_id)
            .or_else(|| self.vanish_chat_shown());
        let mut added = false;
        for ghost in vanishing.iter_mut() {
            if Some(ghost.message.chat_id) != chat
                || messages.iter().any(|m| m.id == ghost.message.id)
            {
                continue;
            }
            // Missing from the rows is not deleted: a switch of topic, a
            // search or a jump leaves the message out of them too.
            if ghost.is_waiting()
                && !self
                    .session()
                    .is_some_and(|s| s.message_deleted(ghost.message.chat_id, ghost.message.id))
            {
                continue;
            }
            if ghost.is_waiting() {
                let area = ghost.bubble.or(ghost.row);
                let GhostStage::Waiting { deletion, .. } = ghost.stage else {
                    continue;
                };
                ghost.stage = GhostStage::Crumbling {
                    deletion,
                    started: now,
                    grains: Rc::new(area.map_or_else(Vec::new, |area| {
                        grains(ghost.message.id.0 as u64, area, &ghost.palette)
                    })),
                };
            }
            // The row stays (cut away, then closing) until its gap is gone.
            if ghost.phase(now) == Phase::InRows {
                messages.push(ghost.message.clone());
                added = true;
            }
        }
        if added {
            messages.sort_by_key(|m| m.id.0);
        }
    }

    /// A chat with no messages left still shows its rows while a deleted
    /// message crumbles: the last message's dust and closing gap are drawn
    /// among them, not over the empty pane.
    pub(super) fn vanishing_in_emptied(&self, chat: ChatId) -> bool {
        let now = self.vanish_now();
        let Ok(vanishing) = self.history.vanishing.try_borrow() else {
            return false;
        };
        vanishing.iter().any(|ghost| {
            ghost.message.chat_id == chat
                && ghost.phase(now) != Phase::Done
                && (!ghost.is_waiting()
                    || self
                        .session()
                        .is_some_and(|s| s.message_deleted(chat, ghost.message.id)))
        })
    }

    /// Drop the dissolves that are over. A ghost that holds a sent
    /// delete's request is left to `settle_ghosts`, which forgets the
    /// request as it drops the ghost (while an account is live to settle).
    fn prune_vanishing(&self, now: Instant) {
        let settled_elsewhere = self.live.is_some();
        if let Ok(mut vanishing) = self.history.vanishing.try_borrow_mut() {
            vanishing.retain(|ghost| {
                ghost.phase(now) != Phase::Done
                    || (settled_elsewhere && held_request(ghost).is_some())
            });
        }
    }

    /// Judge the dissolves at one instant for this frame: taken once at the
    /// top of `conversation`, read by the rows work and the dust alike.
    pub(super) fn pin_vanish_now(&self) {
        self.history.vanish_now.set(Some(self.vanish_clock_now()));
    }

    fn vanish_now(&self) -> Instant {
        self.history
            .vanish_now
            .get()
            .unwrap_or_else(|| self.vanish_clock_now())
    }

    /// The chat the history in place shows.
    fn vanish_chat_shown(&self) -> Option<ChatId> {
        self.session().and_then(|session| session.open_chat_id())
    }

    fn vanish_clock_now(&self) -> Instant {
        self.history.vanish_clock.get().now()
    }

    /// Seconds since a crumbling message left the history. `None` on a
    /// borrow conflict too: the row is drawn unchanged for that one frame.
    /// Matched by chat and message: message ids repeat across channels and
    /// supergroups, and the dissolve outlives a switch to another chat.
    pub(super) fn vanish_progress(&self, chat_id: ChatId, id: MessageId) -> Option<f32> {
        let now = self.vanish_now();
        let vanishing = self.history.vanishing.try_borrow().ok()?;
        vanishing
            .iter()
            .find(|ghost| ghost.is(chat_id, id))?
            .elapsed(now)
    }

    /// For the history rows key: which messages crumble and how far each
    /// has got (`Phase`), not the animation's progress. The rows read that
    /// at render (`vanish_progress`), so the key only changes when a
    /// dissolve starts, moves on to dust or ends.
    ///
    /// A borrow conflict hashes a sentinel, never `None`: the rows are then
    /// built whole and the splice stands down, rather than assuming no
    /// dissolve runs.
    pub(super) fn vanish_rows_hash(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let Ok(vanishing) = self.history.vanishing.try_borrow() else {
            return Some(VANISH_BUSY);
        };
        if vanishing.is_empty() {
            return None;
        }
        let now = self.vanish_now();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for ghost in vanishing.iter() {
            (ghost.message.id.0, ghost.phase(now)).hash(&mut hasher);
        }
        Some(hasher.finish())
    }

    /// A crumbling message's row, `t` seconds in: the message cut away
    /// behind the front, then an empty gap closing with a half-sine ease.
    pub(super) fn ghost_row(
        &self,
        chat_id: ChatId,
        id: MessageId,
        t: f32,
        row: AnyElement,
    ) -> AnyElement {
        let Ok(vanishing) = self.history.vanishing.try_borrow() else {
            return row;
        };
        let Some(ghost) = vanishing.iter().find(|ghost| ghost.is(chat_id, id)) else {
            return row;
        };
        let Some(bounds) = ghost.row else {
            return div().into_any_element();
        };
        if t < WIPE {
            let area = ghost.bubble.unwrap_or(bounds);
            let front = area.left() + area.size.width * (t / WIPE).clamp(0., 1.);
            return CutLeft { child: row, front }.into_any_element();
        }
        let closing = ((t - WIPE) / ghost.collapse()).clamp(0., 1.);
        // `anim::halfSine`.
        let eased = (closing * std::f32::consts::FRAC_PI_2).sin();
        div()
            .h(bounds.size.height * (1. - eased))
            .into_any_element()
    }

    /// List indices (into the built rows, not the message history) of the
    /// rows whose gap is closing: only those are measured again each frame.
    ///
    /// This reads the same instant as paint and the rows hash
    /// (`vanish_now`: the frame's pin, else the clock's time), so the
    /// remeasure and the drawn gap agree however long a frame takes.
    pub(super) fn closing_rows(&self) -> Vec<usize> {
        let now = self.vanish_now();
        let shown = self.vanish_chat_shown();
        let Ok(vanishing) = self.history.vanishing.try_borrow() else {
            return Vec::new();
        };
        vanishing
            .iter()
            .filter(|ghost| Some(ghost.message.chat_id) == shown)
            .filter(|ghost| ghost.row.is_some())
            .filter(|ghost| {
                ghost
                    .elapsed(now)
                    .is_some_and(|t| t >= WIPE && t < WIPE + ghost.collapse())
            })
            .filter_map(|ghost| {
                let id = ghost.message.id;
                self.history
                    .rows
                    .iter()
                    .position(|row| row.first_id() == Some(id))
            })
            .collect()
    }

    /// The dust of every crumbling message, over the history.
    pub(super) fn vanish_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.prune_vanishing(self.vanish_now());
        // The list keeps each row's measured height, so a gap that is
        // closing is measured again every frame to pull the rows below up.
        // The borrow is dropped before the list is updated.
        let closing = self.closing_rows();
        if !closing.is_empty() {
            self.history.scroller.update(cx, |state, cx| {
                for row in closing {
                    let _ = state.remeasure_items(row..row + 1, cx);
                }
            });
        }
        // The rows are kept while it runs: the frame clock drives it. The
        // tick is requested with no borrow held.
        // A conflict keeps the tick going for a bounded run of frames: the
        // next frame normally sorts it out.
        let now = self.vanish_now();
        let running = match self.history.vanishing.try_borrow() {
            Ok(vanishing) => {
                self.history.vanish_conflicts.set(0);
                // A delete still waiting for its answer shows nothing, so it
                // asks for no frames: the answer renders and starts it.
                // One that is over is only waiting to be pruned.
                animating(&vanishing, now)
            }
            Err(_) => conflict_keeps_running(&self.history.vanish_conflicts),
        };
        if running {
            self.request_animation_tick(60, cx);
        } else if self.history.vanish_conflicts.get() == MAX_CONFLICT_FRAMES + 1 {
            // The bound just stopped the tick: paint once more so the next
            // render prunes the finished ghosts.
            cx.notify();
        }
        let now = self.vanish_now();
        let shown = self.vanish_chat_shown();
        let Ok(vanishing) = self.history.vanishing.try_borrow() else {
            return None;
        };
        // Only the shown chat's dust: another chat's would paint over rows
        // that are not its own.
        let clouds: Vec<(f32, Rc<Vec<Grain>>)> = vanishing
            .iter()
            .filter(|ghost| Some(ghost.message.chat_id) == shown)
            .filter_map(|ghost| match &ghost.stage {
                GhostStage::Crumbling { grains, .. } => Some((ghost.elapsed(now)?, grains.clone())),
                GhostStage::Waiting { .. } => None,
            })
            .filter(|(_, grains)| !grains.is_empty())
            .collect();
        if clouds.is_empty() {
            return None;
        }
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    for (t, grains) in &clouds {
                        for grain in grains.iter() {
                            let Some((x, y, alpha)) = grain.at(*t) else {
                                continue;
                            };
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(px(x), px(y)),
                                    size(px(grain.size), px(grain.size)),
                                ),
                                grain.color.opacity(grain.color.a * alpha),
                            ));
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
impl QuillApp {
    /// Give every dissolve a painted row (nothing is painted in a test) so
    /// its row phase lasts about a second.
    pub(super) fn paint_vanishing_for_test(&self) {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(2000.)));
        for ghost in self.history.vanishing.borrow_mut().iter_mut() {
            ghost.row = Some(area);
            ghost.bubble = Some(area);
        }
    }

    /// Settle the dissolves with `acks`, as the poll does with the session's.
    pub(super) fn settle_ghosts_for_test(&self, acks: &mut quill::state::RequestAcks) {
        settle::settle_ghosts(&self.history.vanishing, self.vanish_clock_now(), acks);
    }

    /// How many dissolves still hold a sent delete's request.
    pub(super) fn vanishing_held_for_test(&self) -> usize {
        let ghosts = self.history.vanishing.borrow();
        ghosts
            .iter()
            .filter(|ghost| settle::held_request(ghost).is_some())
            .count()
    }

    /// Whether the dissolves ask for animation frames now.
    pub(super) fn vanishing_animating_for_test(&self) -> bool {
        animating(&self.history.vanishing.borrow(), self.vanish_now())
    }

    /// Whether each dissolve held a painted row to start its dust from.
    pub(super) fn vanishing_painted_for_test(&self) -> Vec<bool> {
        self.history
            .vanishing
            .borrow()
            .iter()
            .map(|ghost| ghost.row.is_some())
            .collect()
    }

    /// Stop the dissolves' clock: from now on it moves only by
    /// `advance_vanish_clock` (and `set_vanishing_clock` pins its instant).
    pub(super) fn freeze_vanish_clock(&self) {
        let now = self.vanish_clock_now();
        self.history.vanish_clock.set(VanishClock::Manual(now));
    }

    /// Move the stopped clock `secs` on. The frame pin is left alone: the
    /// next frame (or `pin_vanish_now`) takes the new instant.
    pub(super) fn advance_vanish_clock(&self, secs: f32) {
        let now = self.vanish_clock_now();
        let later = now
            .checked_add(Duration::from_secs_f32(secs))
            .unwrap_or(now);
        self.history.vanish_clock.set(VanishClock::Manual(later));
    }

    /// The dissolves still held, and the clock the frame last pinned.
    pub(super) fn vanishing_state_for_test(&self) -> (usize, Option<Instant>) {
        (
            self.history.vanishing.borrow().len(),
            self.history.vanish_now.get(),
        )
    }

    /// Stop the clock and put every started dissolve `secs` into its
    /// animation at the pinned instant.
    pub(super) fn set_vanishing_clock(&self, secs: f32) {
        self.freeze_vanish_clock();
        self.pin_vanish_now();
        let back = Duration::from_secs_f32(secs);
        let now = self.vanish_now();
        for ghost in self.history.vanishing.borrow_mut().iter_mut() {
            if let GhostStage::Crumbling { started, .. } = &mut ghost.stage
                && let Some(moved) = now.checked_sub(back)
            {
                *started = moved;
            }
        }
    }
}

/// Paints its child only to the right of `front` (window x): the part
/// the crumbling front has passed is gone.
struct CutLeft {
    child: AnyElement,
    front: Pixels,
}

impl Element for CutLeft {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child = self.child.request_layout(window, cx);
        let style = Style {
            size: size(relative(1.).into(), auto()),
            ..Style::default()
        };
        (window.request_layout(style, [child], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Also while prepainting: animated content reports its clip to the
        // conversation's animation layer then (`anim_layer`).
        window.with_content_mask(Some(self.kept(bounds)), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(self.kept(bounds)), |window| {
            self.child.paint(window, cx);
        });
    }
}

impl CutLeft {
    /// What still shows: everything right of the front.
    fn kept(&self, bounds: Bounds<Pixels>) -> ContentMask<Pixels> {
        let right = bounds.right().max(self.front);
        ContentMask::rect(Bounds::from_corners(
            point(self.front, bounds.top() - px(1000.)),
            point(right + px(1000.), bounds.bottom() + px(1000.)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FADE, Grain, MAX_CONFLICT_FRAMES, MAX_GRAINS, Palette, WIPE, conflict_keeps_running, grains,
    };
    use gpui_kit::{Bounds, hsla, point, px, size, white};

    fn palette() -> Palette {
        Palette {
            fill: hsla(0.6, 0.8, 0.5, 1.),
            text: white(),
            picture: None,
        }
    }

    #[test]
    fn a_leaked_borrow_stops_the_tick_after_the_bound() {
        let conflicts = std::cell::Cell::new(0);
        for _ in 0..MAX_CONFLICT_FRAMES {
            assert!(conflict_keeps_running(&conflicts));
        }
        assert!(!conflict_keeps_running(&conflicts));
        assert!(!conflict_keeps_running(&conflicts));
    }

    #[test]
    fn grains_cover_the_bubble_and_leave_left_to_right() {
        let area = Bounds::new(point(px(100.), px(50.)), size(px(200.), px(40.)));
        let grains = grains(7, area, &palette());
        // A 1.5 pt grid, less the rounded corners.
        let full = (200f32 / 1.5).ceil() * (40f32 / 1.5).ceil();
        assert!(grains.len() < full as usize && grains.len() as f32 > full * 0.95);
        assert!(
            !grains.iter().any(|g| g.x < 101. && g.y < 51.),
            "corner grains"
        );
        let first = grains.iter().find(|g| g.x < 102. && g.y > 70.).unwrap();
        let last = grains.iter().find(|g| g.x > 297.).unwrap();
        assert!(first.release < 0.07 && last.release > WIPE * 0.9);
        assert!(grains.iter().any(|g| g.color == white()));
    }

    /// A zero-width or zero-height photo preview used to underflow
    /// `width() - 1` and panic in `get_pixel`.
    #[test]
    fn a_zero_sized_picture_falls_back_to_the_fill() {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(60.), px(40.)));
        for (w, h) in [(0, 0), (0, 5), (5, 0)] {
            let palette = Palette {
                picture: Some(image::RgbaImage::new(w, h)),
                ..palette()
            };
            assert!(!grains(3, area, &palette).is_empty());
        }
    }

    #[test]
    fn big_bubbles_get_coarser_grains_not_more() {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(420.), px(600.)));
        assert!(grains(1, area, &palette()).len() as f32 <= MAX_GRAINS * 1.05);
    }

    #[test]
    fn a_grain_waits_then_eases_off_rising_and_fades() {
        let grain = Grain {
            x: 10.,
            y: 10.,
            size: 2.,
            release: 0.2,
            vx: 0.,
            vy: 0.,
            hold: 0.5,
            color: white(),
        };
        assert!(grain.at(0.1).is_none());
        let (_, y0, a0) = grain.at(0.2).unwrap();
        assert_eq!((y0, a0), (10., 1.));
        let (_, y1, _) = grain.at(0.4).unwrap();
        let (_, y2, _) = grain.at(0.7).unwrap();
        assert!(y1 < 10. && y2 < y1, "rises: {y1} {y2}");
        let (_, _, fading) = grain.at(0.2 + 0.5 + FADE / 2.).unwrap();
        assert!((fading - 0.5).abs() < 1e-3);
        assert!(grain.at(0.2 + 0.5 + FADE + 0.01).is_none());
    }
}
