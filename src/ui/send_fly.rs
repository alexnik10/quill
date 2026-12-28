//! A sticker flies from the panel into the chat when it is sent (tdesktop
//! `Ui::MessageSendingAnimationController`, `message_sending_animation_controller.cpp`).
//!
//! Choosing a sticker in the panel notes where its cell was and what it
//! showed. When the sent message's sticker is first painted in the open chat
//! it is hidden, and the picture glides from the cell to its place over
//! `itemRevealDuration` (150 ms): the vertical move eases out (quint), the
//! horizontal move eases out a second time on top of it, and the size grows
//! from the cell's to the message's. Afterwards the message shows again.
//!
//! Like tdesktop the effect is skipped when interface animations are off
//! (reduced motion) or "Effects in messages" is on in Battery and
//! animations, and tdesktop starts it for stickers (and GIFs and plain
//! text) only: an emoji sent from the panel goes into the text field, and a
//! message that is only emoji is never animated.
//!
//! The overlay is drawn by the app, over the conversation, so its frames
//! never rebuild the history (the slice stays cached).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::{ChatId, FileId};
use quill::power_saving;
use quill::state::HistoryMessage;
use quill::telegram::envelope::StickerContent;
use std::cell::Cell;
use std::collections::HashMap;
use std::time::Duration;

/// The flight's length, `st::itemRevealDuration`. It runs on the
/// executor's clock, which a test moves itself.
const DURATION: Duration = super::motion::REVEAL_DURATION;
/// A message whose sticker never shows (scrolled away, failed to send)
/// ends the flight after this long.
const WAIT_FOR_TARGET: Duration = Duration::from_secs(2);
/// Cells remembered before the oldest are forgotten.
const MAX_CELLS: usize = 256;
/// A panel cell's padding around its sticker (`p_1`).
const CELL_PADDING: f32 = 4.;
/// Slack when comparing the clock with a message's date.
const DATE_SLACK: i64 = 2;
/// Frame rate asked of the clock while a flight runs or waits.
const TICK_FPS: u32 = 60;

thread_local! {
    /// Where each panel sticker cell was last painted (window coordinates),
    /// per window: the same sticker is in the panel of every window.
    static CELLS: Cell<HashMap<CellKey, Bounds<Pixels>>> = Cell::new(HashMap::new());
    /// What the cell just chosen showed, until the send takes it or is
    /// refused ([`forget_source`]).
    static SOURCE: Cell<Option<Source>> = const { Cell::new(None) };
    /// Where the one sticker flight stands. Ended by its own landing, its
    /// window closing, the account leaving the screen and the lock
    /// ([`end_flight`]).
    static FLIGHT: Cell<Flight> = const { Cell::new(Flight::Idle) };
    /// Where the sent message's sticker was last painted.
    static TARGET: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    /// The overlay's own top-left in the window, as of its last paint.
    static ORIGIN: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
}

/// A panel cell: the sticker's file in the panel of one window (`None`:
/// the main window's, as `WindowScope`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CellKey {
    window: Option<ChatId>,
    file: i32,
}

struct Source {
    file: i32,
    image: ImageSource,
    size: (i32, i32),
}

/// Where the sticker's flight stands.
#[derive(Default)]
enum Flight {
    #[default]
    Idle,
    /// Sent: the message's sticker has not been painted yet (it ends after
    /// [`WAIT_FOR_TARGET`]).
    Waiting(Fly),
    /// The sticker is painted: the picture glides to it.
    Flying { fly: Fly, started: Instant },
}

impl Flight {
    fn fly(&self) -> Option<&Fly> {
        match self {
            Self::Idle => None,
            Self::Waiting(fly) | Self::Flying { fly, .. } => Some(fly),
        }
    }
}

/// Runs `f` on a thread-local value taken out of its cell and put back, so
/// no guard is held and nothing can be borrowed twice.
fn with_taken<T: Default, R>(
    cell: &'static std::thread::LocalKey<Cell<T>>,
    f: impl FnOnce(&mut T) -> R,
) -> R {
    let mut value = cell.take();
    let out = f(&mut value);
    cell.set(value);
    out
}

struct Fly {
    /// The window the sticker was sent from (`None`: the main window):
    /// only its conversation draws the flight, in its own coordinates.
    window: Option<ChatId>,
    chat_id: i64,
    file: i32,
    /// Unix time the sticker was sent: older messages are not its message.
    since: i64,
    from: Bounds<Pixels>,
    image: ImageSource,
    armed: Instant,
}

/// `anim::easeOutQuint`.
pub(super) fn ease_out_quint(t: f32) -> f32 {
    let rest = 1. - t.clamp(0., 1.);
    1. - rest.powi(5)
}

/// A rectangle as centre and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
}

/// The picture's rectangle `value` of the way along the flight (`value` is
/// the animation's eased progress, as tdesktop's `animationCallback`
/// receives it): it moves down by `value` and across by `value` eased
/// again, and grows from `from`'s size to `to`'s.
pub(super) fn flight(from: Rect, to: Rect, value: f32) -> Rect {
    let value = value.clamp(0., 1.);
    let across = ease_out_quint(value);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    Rect {
        cx: mix(from.cx, to.cx, across),
        cy: mix(from.cy, to.cy, value),
        w: mix(from.w, to.w, value),
        h: mix(from.h, to.h, value),
    }
}

/// `box_w` x `box_h` scaled to fit `(w, h)` and centred in `outer`
/// (`ComputeStickerSize` inside the cell).
pub(super) fn fit(outer: Rect, size: (i32, i32)) -> Rect {
    if size.0 <= 0 || size.1 <= 0 {
        return outer;
    }
    let scale = (outer.w / size.0 as f32).min(outer.h / size.1 as f32);
    Rect {
        w: size.0 as f32 * scale,
        h: size.1 as f32 * scale,
        ..outer
    }
}

fn rect_of(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        cx: f32::from(bounds.origin.x + bounds.size.width / 2.),
        cy: f32::from(bounds.origin.y + bounds.size.height / 2.),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    }
}

/// Whether a message is the one a sticker just sent from the panel became.
pub(super) fn is_sent_sticker(
    (chat_id, file): (i64, i32),
    since: i64,
    message: (i64, i32, bool, bool, i64),
) -> bool {
    let (message_chat, message_file, outgoing, pending, date) = message;
    outgoing
        && message_chat == chat_id
        && message_file == file
        && (pending || date >= since - DATE_SLACK)
}

fn matches_fly(fly: &Fly, message: &HistoryMessage, sticker: &StickerContent) -> bool {
    is_sent_sticker(
        (fly.chat_id, fly.file),
        fly.since,
        (
            message.chat_id.0,
            sticker.file_id.0,
            message.is_outgoing,
            message.pending(),
            i64::from(message.date),
        ),
    )
}

/// Notes where a panel sticker cell is painted.
pub(super) fn cell_probe(scope: Option<ChatId>, file: FileId) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.size.width <= Pixels::ZERO || visible.size.height <= Pixels::ZERO {
                return;
            }
            with_taken(&CELLS, |cells| {
                let key = CellKey {
                    window: scope,
                    file: file.0,
                };
                if cells.len() >= MAX_CELLS && !cells.contains_key(&key) {
                    cells.clear();
                }
                cells.insert(key, bounds);
            });
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// The picture of the cell being chosen, for the send that follows.
pub(super) fn note_source(file: FileId, image: Option<ImageSource>, size: (i32, i32)) {
    SOURCE.set(image.map(|image| Source {
        file: file.0,
        image,
        size,
    }));
}

/// The send of the chosen sticker was refused: nothing flies, and the
/// noted cell is not left for a later send of the same sticker.
pub(super) fn forget_source() {
    SOURCE.set(None);
}

/// The row of a message in the chat: the sticker is hidden while it flies
/// in, and its place is noted. Every other message is returned as it is.
pub(super) fn wrap(
    message: &HistoryMessage,
    sticker: &StickerContent,
    attachment: AnyElement,
) -> AnyElement {
    let key = (message.chat_id.0, message.id.0);
    let hidden = with_taken(&FLIGHT, |flight| {
        flight
            .fly()
            .is_some_and(|fly| matches_fly(fly, message, sticker))
    });
    if !hidden {
        return attachment;
    }
    let (w, h) = super::message_media::sticker_box(sticker.width, sticker.height);
    div()
        .relative()
        .flex_none()
        .w(w)
        // The attachment is `h` tall below an 8 px margin.
        .child(div().mt_2().w(w).h(h))
        .child(
            canvas(
                |_, _, _| {},
                move |block, _, window, _| {
                    let bounds = Bounds::new(
                        point(block.left(), block.bottom() - h),
                        size(block.size.width, h),
                    );
                    let visible = bounds.intersect(&window.content_mask().bounds);
                    if visible.size.width > Pixels::ZERO && visible.size.height > Pixels::ZERO {
                        TARGET.with(|target| target.set(Some(bounds)));
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .id(("sticker-flying-in", key.1 as u64))
        .into_any_element()
}

/// What one frame of the flight does.
enum Step {
    Idle,
    Ended,
    Draw {
        from: Bounds<Pixels>,
        image: ImageSource,
        started: Option<Instant>,
    },
}

impl QuillApp {
    /// A sticker was sent from the panel: start its flight, unless motion
    /// is reduced or message effects are off.
    pub(super) fn arm_send_fly(&mut self, chat_id: ChatId, file: FileId, cx: &mut Context<Self>) {
        let source = SOURCE.take();
        let Some(source) = source.filter(|source| source.file == file.0) else {
            return;
        };
        if cx.reduce_motion() || power_saving::on(power_saving::Flag::ChatEffects) {
            return;
        }
        // The sticker was chosen by the last press, in its window.
        // note-host: the cell drawn under that press, not a toast or a box.
        let key = CellKey {
            window: self.windows.last_press,
            file: file.0,
        };
        let Some(cell) = with_taken(&CELLS, |cells| cells.get(&key).copied()) else {
            return;
        };
        let inner = {
            let cell = rect_of(cell);
            Rect {
                w: (cell.w - 2. * CELL_PADDING).max(1.),
                h: (cell.h - 2. * CELL_PADDING).max(1.),
                ..cell
            }
        };
        let fitted = fit(inner, source.size);
        let from = Bounds::new(
            point(px(fitted.cx - fitted.w / 2.), px(fitted.cy - fitted.h / 2.)),
            size(px(fitted.w), px(fitted.h)),
        );
        let since = quill::clock::SystemTime::now()
            .duration_since(quill::clock::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() as i64);
        TARGET.with(|target| target.set(None));
        FLIGHT.set(Flight::Waiting(Fly {
            window: key.window,
            chat_id: chat_id.0,
            file: file.0,
            since,
            from,
            image: source.image,
            armed: cx.background_executor().now(),
        }));
        self.notify_conversation(cx);
    }

    /// The flying picture, over the conversation; `None` when nothing
    /// flies. Ends the flight (and shows the message) when it lands.
    pub(super) fn send_fly_overlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Another window's flight: its coordinates and target are not ours.
        let here = self.windows.scope;
        if with_taken(&FLIGHT, |flight| {
            flight.fly().is_some_and(|fly| fly.window != here)
        }) {
            return None;
        }
        let now = cx.background_executor().now();
        let step = with_taken(&FLIGHT, |flight| {
            let (fly, started) = match std::mem::take(flight) {
                Flight::Idle => return Step::Idle,
                Flight::Waiting(fly) => {
                    let started = TARGET.with(Cell::get).map(|_| now);
                    (fly, started)
                }
                Flight::Flying { fly, started } => (fly, Some(started)),
            };
            let ended = match started {
                Some(started) => now.duration_since(started) >= super::motion::short(DURATION),
                None => now.duration_since(fly.armed) >= WAIT_FOR_TARGET,
            };
            if ended {
                return Step::Ended;
            }
            let draw = Step::Draw {
                from: fly.from,
                image: fly.image.clone(),
                started,
            };
            *flight = match started {
                Some(started) => Flight::Flying { fly, started },
                None => Flight::Waiting(fly),
            };
            draw
        });
        let (from, image, started) = match step {
            Step::Idle => return None,
            Step::Ended => {
                // Done: show the real sticker.
                TARGET.with(|target| target.set(None));
                self.notify_conversation(cx);
                return None;
            }
            Step::Draw {
                from,
                image,
                started,
            } => (from, image, started),
        };
        self.request_app_tick(TICK_FPS, cx);
        let origin = ORIGIN.with(Cell::get);
        let positioned = started.zip(TARGET.with(Cell::get)).zip(origin);
        let picture = positioned.map(|((started, target), origin)| {
            let progress = super::motion::progress(
                now.duration_since(started),
                super::motion::short(DURATION),
            );
            let at = flight(rect_of(from), rect_of(target), ease_out_quint(progress));
            div()
                .absolute()
                .left(px(at.cx - at.w / 2.) - origin.x)
                .top(px(at.cy - at.h / 2.) - origin.y)
                .w(px(at.w))
                .h(px(at.h))
                .child(img(image).size_full().object_fit(ObjectFit::Contain))
        });
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    canvas(
                        |bounds, _, _| ORIGIN.with(|origin| origin.set(Some(bounds.origin))),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
                .children(picture)
                .into_any_element(),
        )
    }
}

/// The chat window `closed` is gone: a flight armed in it can never land
/// (only its own conversation draws and ends it), so the sticker it hides
/// in the main window is shown again.
pub(super) fn window_closed(closed: ChatId) {
    let own = with_taken(&FLIGHT, |flight| {
        let own = flight.fly().is_some_and(|fly| fly.window == Some(closed));
        if own {
            *flight = Flight::Idle;
        }
        own
    });
    if own {
        TARGET.with(|target| target.set(None));
    }
}

/// The account on screen leaves, or Quill locks: nothing flies on, and the
/// sticker it hides is shown. The flight belongs to the screen, and the lock
/// screen draws no overlay to end it.
pub(super) fn end_flight() {
    FLIGHT.set(Flight::Idle);
    SOURCE.set(None);
    TARGET.with(|target| target.set(None));
}

/// Whether a flight is armed, and whether it has started moving.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) fn flight_state() -> Option<bool> {
    with_taken(&FLIGHT, |flight| match flight {
        Flight::Idle => None,
        Flight::Waiting(_) => Some(false),
        Flight::Flying { .. } => Some(true),
    })
}

/// A flight armed from `window` for `chat` at `armed` (the executor's
/// clock), as `arm_send_fly` leaves it.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) fn arm_for_test(
    window: Option<ChatId>,
    chat: ChatId,
    image: ImageSource,
    armed: Instant,
) {
    let from = Bounds::new(point(px(10.), px(10.)), size(px(40.), px(40.)));
    FLIGHT.set(Flight::Waiting(Fly {
        window,
        chat_id: chat.0,
        file: 5,
        since: 0,
        from,
        image,
        armed,
    }));
}

/// Forget any flight and what was noted (tests share a thread).
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(super) fn reset() {
    end_flight();
}

#[cfg(test)]
mod tests {
    use super::{Rect, ease_out_quint, fit, flight, is_sent_sticker};

    fn rect(cx: f32, cy: f32, w: f32, h: f32) -> Rect {
        Rect { cx, cy, w, h }
    }

    #[test]
    fn quint_easing_runs_from_zero_to_one_and_leads() {
        assert_eq!(ease_out_quint(0.), 0.);
        assert_eq!(ease_out_quint(1.), 1.);
        assert!(ease_out_quint(0.2) > 0.6, "front-loaded");
        assert_eq!(ease_out_quint(2.), 1.);
    }

    #[test]
    fn the_flight_starts_at_the_cell_and_lands_on_the_message() {
        let cell = rect(100., 400., 64., 64.);
        let message = rect(500., 300., 160., 160.);
        assert_eq!(flight(cell, message, 0.), cell);
        assert_eq!(flight(cell, message, 1.), message);
        let middle = flight(cell, message, 0.5);
        // Across is eased on top of the eased progress: ahead of the
        // vertical move, which is linear in that progress.
        let across = (middle.cx - cell.cx) / (message.cx - cell.cx);
        let down = (middle.cy - cell.cy) / (message.cy - cell.cy);
        assert!((down - 0.5).abs() < 1e-5);
        assert!(across > down);
        assert!((middle.w - 112.).abs() < 1e-4, "size grows linearly");
    }

    #[test]
    fn a_sticker_is_fitted_into_its_cell_keeping_its_shape() {
        let cell = rect(50., 50., 64., 64.);
        let wide = fit(cell, (512, 256));
        assert_eq!((wide.w, wide.h), (64., 32.));
        assert_eq!((wide.cx, wide.cy), (50., 50.));
        assert_eq!(fit(cell, (0, 0)), cell);
    }

    #[test]
    fn only_a_fresh_outgoing_sticker_of_that_file_is_the_message() {
        let fly = ((7, 41), 1_000);
        // Pending (just handed to TDLib).
        assert!(is_sent_sticker(fly.0, fly.1, (7, 41, true, true, 0)));
        // Sent, dated just after the click.
        assert!(is_sent_sticker(fly.0, fly.1, (7, 41, true, false, 1_000)));
        // The same sticker sent earlier, another file, another chat, an
        // incoming one.
        assert!(!is_sent_sticker(fly.0, fly.1, (7, 41, true, false, 900)));
        assert!(!is_sent_sticker(fly.0, fly.1, (7, 42, true, false, 1_001)));
        assert!(!is_sent_sticker(fly.0, fly.1, (8, 41, true, false, 1_001)));
        assert!(!is_sent_sticker(fly.0, fly.1, (7, 41, false, false, 1_001)));
    }
}
