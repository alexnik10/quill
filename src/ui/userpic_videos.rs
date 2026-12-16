//! Video userpics beside messages and in the chat list, after tdesktop's
//! `Dialogs::Ui::VideoUserpic` (dialogs_video_userpic.cpp): a Premium
//! user's video photo plays its small clip, muted and looping from the
//! start, in place of the still userpic, which shows until the first
//! picture is decoded.
//!
//! One player per surface and user ([`Key`]); tdesktop also keeps one
//! map per widget (`HistoryInner`, `ListWidget`, `Dialogs::InnerWidget`),
//! so a chat in a window of its own has its own history surface.
//! The players reuse the inline clip path (`Purpose::Inline` decoding at
//! the userpic's size in device pixels on a decoder thread) and are drawn
//! by their slice's animation layer (`anim_layer::tile`), whose
//! `video_frame` asks the frame clock for the next picture, so a playing
//! userpic redraws only the layer.
//!
//! - Only what is painted decodes. A sweep after each surface pass (and
//!   every [`RELEASE_AFTER`] while a player is awake) pauses the players
//!   not painted in view since the last sweep and puts them to sleep (no
//!   decoder) after [`RELEASE_AFTER`] off screen; one painted again gets
//!   a new player. tdesktop's clip reader stops the same way once its
//!   frames are not shown (`kWaitBeforeGifPause`).
//! - At most [`MAX_AWAKE`] players hold a decoder; past it the one off
//!   screen longest sleeps first, and with none off screen a further
//!   userpic keeps its still.
//! - A slot whose row did not render in its surface's previous pass goes.
//! - Everything holds still while no Quill window is in front; a window's
//!   surfaces hold still while a layer, a menu panel or a round video with
//!   sound is over its chat (tdesktop passes
//!   `isGifPausedAtLeastFor(GifPauseReason::Any)`, per window, as
//!   `paused`).
//!
//! The state sits in one `RefCell`; every borrow is one short scope, and
//! no player call (each reaches the backend) is made while it is held.
#![deny(clippy::indexing_slicing)]

use super::inline_players::{OffScreenStep, RELEASE_AFTER, off_screen_step};
use super::video_player::{PlayState, Purpose, VideoPlayer, video_frame};
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::{ChatId, FileId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

/// Where a userpic plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Surface {
    /// Beside messages in a window's history: `None` the main window's,
    /// else that of the window showing this chat.
    History(Option<ChatId>),
    /// Chat list rows.
    ChatList,
}

impl Surface {
    /// The window the surface is in (`None`: the main window).
    fn window(self) -> Option<ChatId> {
        match self {
            Surface::History(window) => window,
            Surface::ChatList => None,
        }
    }
}

/// `(surface, user id)`.
pub(super) type Key = (Surface, i64);

/// Players holding a decoder at most, every surface together: a tall
/// window shows about a dozen userpics per surface.
pub(super) const MAX_AWAKE: usize = 24;

/// The largest edge a userpic clip is decoded at: TDLib's small clip is
/// 160 px, the large one up to 1280.
const MAX_EDGE: u32 = 320;
const MIN_EDGE: u32 = 16;

/// The longer side, in device pixels, to decode a `size` pt userpic at on
/// a `scale` display (2x before the first frame reports a scale).
pub(super) fn decode_edge(size: f32, scale: f32) -> u32 {
    let scale = if scale.is_finite() && scale > 0. {
        scale
    } else {
        2.
    };
    (size * scale)
        .ceil()
        .clamp(MIN_EDGE as f32, MAX_EDGE as f32) as u32
}

/// Whether the slot of a row last rendered in pass `seen` stays as pass
/// `pass` of its surface begins: its row rendered in the previous one.
pub(super) fn survives(seen: u64, pass: u64) -> bool {
    seen.saturating_add(1) >= pass
}

/// What opening one more player takes, given the awake slots (with since
/// when each is off screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Admit<K> {
    Open,
    /// Put this slot, off screen longest, to sleep first.
    Evict(K),
    /// Every awake slot is on screen: keep the still.
    Refuse,
}

pub(super) fn admit<K: Copy>(awake: &[(K, Option<Instant>)], cap: usize) -> Admit<K> {
    if awake.len() < cap {
        return Admit::Open;
    }
    awake
        .iter()
        .filter_map(|(key, hidden)| hidden.map(|since| (since, *key)))
        .min_by_key(|(since, _)| *since)
        .map_or(Admit::Refuse, |(_, key)| Admit::Evict(key))
}

struct Slot {
    player: VideoPlayer,
    clip: FileId,
    path: PathBuf,
    max_edge: u32,
    /// The surface pass its row last rendered in.
    seen: u64,
    /// The player's paint count at the last sweep: more since means it
    /// was painted in view.
    shown_mark: u64,
    stage: SlotStage,
}

/// Where a slot's player is against the screen. `OffScreen` is paused and
/// leaves for `Asleep` after [`RELEASE_AFTER`] (or when another player
/// evicts it); `Asleep` has no backend (`VideoPlayer::hibernate`) until a
/// sweep sees it painted in view, which opens a new player (`InView`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotStage {
    InView,
    OffScreen { since: Instant },
    Asleep,
}

impl SlotStage {
    fn off_screen_since(self) -> Option<Instant> {
        match self {
            Self::OffScreen { since } => Some(since),
            _ => None,
        }
    }

    fn is_asleep(self) -> bool {
        self == Self::Asleep
    }
}

impl Slot {
    /// A new player's slot, held as if off screen since `now`: the sweep
    /// after its pass plays it once its picture was painted in view, so a
    /// row built only in the list's overdraw never plays.
    fn held_until_painted(
        player: VideoPlayer,
        clip: FileId,
        path: PathBuf,
        max_edge: u32,
        now: Instant,
    ) -> Self {
        Self {
            shown_mark: player.shown_count(),
            player,
            clip,
            path,
            max_edge,
            seen: 0,
            stage: SlotStage::OffScreen { since: now },
        }
    }
}

#[derive(Default)]
struct State {
    slots: HashMap<Key, Slot>,
    /// Each surface's pass count.
    passes: HashMap<Surface, u64>,
    /// The view each surface renders in, redrawn when a sleeping slot
    /// gets a new player.
    views: HashMap<Surface, EntityId>,
    /// The surfaces that rendered since the last sweep: a sweep after a
    /// pass judges only their slots on screen or off.
    passed: HashSet<Surface>,
    /// No Quill window is in front.
    inactive: bool,
    /// The windows (`None`: the main window) whose chat something covers.
    covered: HashSet<Option<ChatId>>,
    /// The window's display scale; 0 until the first frame.
    scale: f32,
    /// Clips that failed to open or decode, with the file they failed on:
    /// their still stays until the clip is a different file.
    failed: HashMap<FileId, PathBuf>,
    /// The sweep waiting out [`RELEASE_AFTER`], held here so it ends with
    /// the state, with the time it is due; `None` while none is armed. One
    /// a whole [`RELEASE_AFTER`] past due counts as spent (the one due now
    /// may be running), so a missed clear cannot keep a new sweep from
    /// being armed.
    timer: Option<(Instant, Task<()>)>,
    /// The history list rendered since the last app frame began.
    history_listed: bool,
}

impl State {
    /// Whether the players of `surface` hold still.
    fn held(&self, surface: Surface) -> bool {
        self.inactive || self.covered.contains(&surface.window())
    }

    fn pass(&self, surface: Surface) -> u64 {
        self.passes.get(&surface).copied().unwrap_or(0)
    }

    /// Change what holds the players still (`change`), and return the play
    /// or pause each awake player whose hold changed needs.
    fn rehold(&mut self, change: impl FnOnce(&mut Self)) -> Vec<(VideoPlayer, bool)> {
        let before: HashMap<Key, bool> = self
            .slots
            .keys()
            .map(|key| (*key, self.held(key.0)))
            .collect();
        change(self);
        self.slots
            .iter()
            .filter(|(key, slot)| {
                !slot.stage.is_asleep() && before.get(*key).copied() != Some(self.held(key.0))
            })
            .map(|(key, slot)| {
                (
                    slot.player.clone(),
                    !self.held(key.0) && slot.stage == SlotStage::InView,
                )
            })
            .collect()
    }

    fn awake(&self) -> Vec<(Key, Option<Instant>)> {
        self.slots
            .iter()
            .filter(|(_, slot)| !slot.stage.is_asleep())
            .map(|(key, slot)| (*key, slot.stage.off_screen_since()))
            .collect()
    }
}

/// The players (see the module docs), shared with the layers that draw
/// them.
#[derive(Default)]
pub(super) struct UserpicVideos {
    state: RefCell<State>,
    /// The account the players and the failed clips are for: file ids are
    /// per TDLib client, so another account's id can name another file.
    owner: RefCell<Option<quill::ids::AccountKey>>,
}

/// Mark `window` covered or not.
fn cover(covered: &mut HashSet<Option<ChatId>>, window: Option<ChatId>, on: bool) {
    if on {
        covered.insert(window);
    } else {
        covered.remove(&window);
    }
}

/// A play or pause to make once the state's borrow is released.
fn settle(commands: Vec<(VideoPlayer, bool)>) {
    for (player, play) in commands {
        if player.state() == PlayState::Failed {
            continue;
        }
        if play && !player.wants_play() {
            player.play();
        } else if !play && player.wants_play() {
            player.pause();
        }
    }
}

impl UserpicVideos {
    /// A short borrow of the state; `None` when it is already borrowed
    /// further up the stack (never expected: the call is skipped).
    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> Option<R> {
        let mut state = self.state.try_borrow_mut().ok()?;
        Some(f(&mut state))
    }

    /// The account on screen plays its clips from here on: another
    /// account's players and its failed file ids go. Called at the start of
    /// every main-window frame.
    pub(super) fn own(&self, account: &quill::ids::AccountKey) {
        let Ok(mut owner) = self.owner.try_borrow_mut() else {
            return;
        };
        if owner.as_ref() == Some(account) {
            return;
        }
        let first = owner.is_none();
        *owner = Some(account.clone());
        drop(owner);
        if first {
            return;
        }
        let dropped = self.with(|state| {
            state.failed.clear();
            std::mem::take(&mut state.slots)
        });
        drop(dropped);
    }

    /// Whether `clip` failed for the account on screen (tests).
    #[cfg(test)]
    pub(super) fn has_failed(&self, clip: FileId) -> bool {
        self.failed_on(clip).is_some()
    }

    /// The file `clip` failed on (tests).
    #[cfg(test)]
    pub(super) fn failed_on(&self, clip: FileId) -> Option<PathBuf> {
        self.with(|state| state.failed.get(&clip).cloned())
            .flatten()
    }

    /// Mark `clip` failed on `path` (tests).
    #[cfg(test)]
    pub(super) fn mark_failed(&self, clip: FileId, path: &str) {
        self.with(|state| state.failed.insert(clip, PathBuf::from(path)));
    }

    /// Start a pass of `surface` (its list renders): the slots whose rows
    /// did not render in its last pass go, and a sweep runs once the pass
    /// has painted.
    pub(super) fn begin_render(
        self: &Rc<Self>,
        surface: Surface,
        view: Option<EntityId>,
        cx: &mut App,
    ) {
        let dropped = self.with(|state| {
            let pass = state.pass(surface).saturating_add(1);
            state.passes.insert(surface, pass);
            match view {
                Some(view) => state.views.insert(surface, view),
                None => state.views.remove(&surface),
            };
            state.passed.insert(surface);
            state.history_listed |= surface == Surface::History(None);
            let (keep, drop): (HashMap<Key, Slot>, HashMap<Key, Slot>) =
                std::mem::take(&mut state.slots)
                    .into_iter()
                    .partition(|((on, _), slot)| *on != surface || survives(slot.seen, pass));
            state.slots = keep;
            drop
        });
        let Some(dropped) = dropped else {
            return;
        };
        drop(dropped);
        // Swept at the end of this frame: the surfaces that render in it
        // share the first sweep (it takes every pass mark), so a later one
        // finds nothing to judge and cannot find a mark unpainted. Nothing
        // is kept between the render and the sweep, so a failed borrow
        // cannot leave a flag set that blocks every later sweep.
        let videos = self.clone();
        cx.defer(move |cx| videos.sweep(true, cx));
    }

    /// At the start of every main-window frame: `inactive` (no Quill
    /// window in front) pauses every player, `covered` (something over the
    /// main window's chat) the main window's, and either lifts on return;
    /// a new display scale restarts them at the new size. When the last
    /// frame rendered a conversation (`history_drawn`) without its message
    /// list (an empty chat), the main history's players go.
    pub(super) fn frame_start(
        &self,
        inactive: bool,
        covered: bool,
        scale: f32,
        history_drawn: bool,
    ) {
        let Some((commands, dropped)) = self.with(|state| {
            let mut dropped = HashMap::new();
            if history_drawn && !state.history_listed {
                let (history, rest): (HashMap<Key, Slot>, HashMap<Key, Slot>) =
                    std::mem::take(&mut state.slots)
                        .into_iter()
                        .partition(|((on, _), _)| *on == Surface::History(None));
                state.slots = rest;
                dropped = history;
            }
            state.history_listed = false;
            if state.scale > 0. && (state.scale - scale).abs() > f32::EPSILON {
                dropped.extend(std::mem::take(&mut state.slots));
            }
            state.scale = scale;
            let commands = state.rehold(|state| {
                state.inactive = inactive;
                cover(&mut state.covered, None, covered);
            });
            (commands, dropped)
        }) else {
            return;
        };
        drop(dropped);
        settle(commands);
    }

    /// The main window will not render until it is back: its clips hold
    /// still. Its next frame sets the hold again (`frame_start`).
    pub(super) fn hold_main_window(&self) {
        if let Some(commands) =
            self.with(|state| state.rehold(|state| cover(&mut state.covered, None, true)))
        {
            settle(commands);
        }
    }

    /// At each render of the chat window showing `window`: whether
    /// something covers its chat, like `frame_start`'s `covered`.
    pub(super) fn cover_window(&self, window: ChatId, covered: bool) {
        let Some(commands) = self
            .with(|state| state.rehold(|state| cover(&mut state.covered, Some(window), covered)))
        else {
            return;
        };
        settle(commands);
    }

    /// The chat window showing `window` closed: its history's players go.
    pub(super) fn forget_window(&self, window: ChatId) {
        let surface = Surface::History(Some(window));
        let dropped = self.with(|state| {
            state.passes.remove(&surface);
            state.views.remove(&surface);
            state.passed.remove(&surface);
            state.covered.remove(&Some(window));
            let (gone, keep): (HashMap<Key, Slot>, HashMap<Key, Slot>) =
                std::mem::take(&mut state.slots)
                    .into_iter()
                    .partition(|((on, _), _)| *on == surface);
            state.slots = keep;
            gone
        });
        drop(dropped);
    }

    /// `key`'s player for its userpic, opened on first use (`path` is only
    /// resolved then) to decode at `size` pt; its row is rendering. `None`
    /// keeps the still: the clip failed, or every allowed player plays on
    /// screen.
    pub(super) fn frame(
        &self,
        key: Key,
        clip: FileId,
        size: f32,
        path: impl FnOnce() -> Option<PathBuf>,
        cx: &mut App,
    ) -> Option<VideoPlayer> {
        let (current, failed_on, scale, pass) = self.with(|state| {
            let current = state
                .slots
                .get(&key)
                .filter(|slot| slot.clip == clip)
                .map(|slot| slot.player.clone());
            (
                current,
                state.failed.get(&clip).cloned(),
                state.scale,
                state.pass(key.0),
            )
        })?;
        // A clip that failed stays a still while its file is the same one;
        // a replaced or re-downloaded file gets another try.
        let mut path = Some(path);
        let mut resolved = None;
        if let Some(failed_on) = failed_on {
            let now = path.take().and_then(|path| path());
            if now.as_ref().is_none_or(|now| *now == failed_on) {
                return None;
            }
            self.with(|state| state.failed.remove(&clip));
            resolved = Some(now);
        }
        let player = match current {
            Some(player) if player.state() == PlayState::Failed => {
                let dropped = self.with(|state| {
                    let slot = state.slots.remove(&key);
                    if let Some(slot) = &slot {
                        state.failed.insert(clip, slot.path.clone());
                    }
                    slot
                });
                drop(dropped);
                return None;
            }
            Some(player) => player,
            None => self.open(
                key,
                clip,
                decode_edge(size, scale),
                move || match resolved {
                    Some(resolved) => resolved,
                    None => path.and_then(|path| path()),
                },
                cx,
            )?,
        };
        self.with(|state| {
            if let Some(slot) = state.slots.get_mut(&key) {
                slot.seen = pass;
            }
        });
        Some(player)
    }

    /// The current player of a playing userpic, for its layer.
    pub(super) fn current(&self, key: Key) -> Option<VideoPlayer> {
        self.with(|state| state.slots.get(&key).map(|slot| slot.player.clone()))?
    }

    fn open(
        &self,
        key: Key,
        clip: FileId,
        max_edge: u32,
        path: impl FnOnce() -> Option<PathBuf>,
        cx: &mut App,
    ) -> Option<VideoPlayer> {
        let path = path()?;
        let admit = self.with(|state| {
            let mut awake = state.awake();
            awake.retain(|(other, _)| *other != key);
            admit(&awake, MAX_AWAKE)
        })?;
        let evicted = match admit {
            Admit::Refuse => return None,
            Admit::Open => None,
            Admit::Evict(other) => self.with(|state| {
                let slot = state.slots.get_mut(&other)?;
                slot.stage = SlotStage::Asleep;
                Some(slot.player.clone())
            })?,
        };
        if let Some(player) = evicted {
            player.hibernate();
        }
        let player = match VideoPlayer::open(&path, Purpose::Inline { max_edge }, None, cx) {
            Ok(player) => player,
            Err(_) => {
                self.with(|state| state.failed.insert(clip, path));
                return None;
            }
        };
        player.set_volume(0.0);
        player.set_looping(true);
        let slot = Slot::held_until_painted(
            player.clone(),
            clip,
            path,
            max_edge,
            cx.background_executor().now(),
        );
        let replaced = self.with(|state| {
            let seen = state.pass(key.0);
            state.slots.insert(key, Slot { seen, ..slot })
        });
        drop(replaced);
        Some(player)
    }

    /// The off-screen policy: play what was painted in view since the last
    /// sweep, pause what was not, put to sleep what has been off screen
    /// for [`RELEASE_AFTER`], and give a sleeping slot painted in view a
    /// new player. A sweep after surface passes (`painted`) judges the
    /// slots of the surfaces that rendered: another window may not have
    /// painted since. The timer's judges every slot not held: a held
    /// player is not redrawn, so it could not be told from one off screen.
    pub(super) fn sweep(self: &Rc<Self>, painted: bool, cx: &mut App) {
        let now = cx.background_executor().now();
        let Some(players) = self.with(|state| {
            let passed = std::mem::take(&mut state.passed);
            state
                .slots
                .iter()
                .filter(|(key, _)| {
                    if painted {
                        passed.contains(&key.0)
                    } else {
                        !state.held(key.0)
                    }
                })
                .map(|(key, slot)| (*key, slot.player.clone(), slot.shown_mark))
                .collect::<Vec<_>>()
        }) else {
            return;
        };
        let counts: Vec<(Key, u64, u64)> = players
            .into_iter()
            .map(|(key, player, mark)| (key, player.shown_count(), mark))
            .collect();
        let Some((commands, sleepers, revive)) = self.with(|state| {
            let mut commands = Vec::new();
            let mut sleepers = Vec::new();
            let mut revive = Vec::new();
            for (key, count, mark) in counts {
                let held = state.held(key.0);
                let Some(slot) = state.slots.get_mut(&key) else {
                    continue;
                };
                slot.shown_mark = count;
                let visible = count > mark;
                if slot.stage.is_asleep() {
                    if visible {
                        revive.push(key);
                    }
                    continue;
                }
                match off_screen_step(visible, slot.stage.off_screen_since(), now) {
                    OffScreenStep::Show => slot.stage = SlotStage::InView,
                    OffScreenStep::Hide => slot.stage = SlotStage::OffScreen { since: now },
                    OffScreenStep::Stay => {}
                    OffScreenStep::Release => {
                        slot.stage = SlotStage::Asleep;
                        sleepers.push(slot.player.clone());
                        continue;
                    }
                }
                commands.push((
                    slot.player.clone(),
                    !held && slot.stage == SlotStage::InView,
                ));
            }
            (commands, sleepers, revive)
        }) else {
            return;
        };
        settle(commands);
        for player in sleepers {
            player.hibernate();
        }
        for key in revive {
            self.revive(key, cx);
        }
        self.arm_timer(cx);
    }

    /// A sleeping slot was painted in view: open a new player for it (if
    /// one is allowed) and redraw its surface, whose row still holds the
    /// sleeping one.
    fn revive(&self, key: Key, cx: &mut App) {
        let Some((clip, path, max_edge, view)) = self
            .with(|state| {
                let view = state.views.get(&key.0).copied();
                let slot = state.slots.get(&key)?;
                Some((slot.clip, slot.path.clone(), slot.max_edge, view))
            })
            .flatten()
        else {
            return;
        };
        if self.open(key, clip, max_edge, || Some(path), cx).is_some()
            && let Some(view) = view
        {
            cx.notify(view);
        }
    }

    /// Sweep again in [`RELEASE_AFTER`] while a player is awake, so one
    /// whose surface stopped drawing pauses and sleeps.
    fn arm_timer(self: &Rc<Self>, cx: &mut App) {
        let now = cx.background_executor().now();
        let wanted = self
            .with(|state| {
                state
                    .timer
                    .as_ref()
                    .is_none_or(|(due, _)| *due + RELEASE_AFTER <= now)
                    && state
                        .slots
                        .iter()
                        .any(|(key, slot)| !slot.stage.is_asleep() && !state.held(key.0))
            })
            .unwrap_or(false);
        if !wanted {
            return;
        }
        let weak = Rc::downgrade(self);
        let timer = cx.spawn(async move |cx| {
            cx.background_executor().timer(RELEASE_AFTER).await;
            let Some(videos) = weak.upgrade() else {
                return;
            };
            videos.with(|state| state.timer = None);
            cx.update(|cx| videos.sweep(false, cx));
        });
        self.with(|state| state.timer = Some((now + RELEASE_AFTER, timer)));
    }

    /// Whether the slot plays now, for tests.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn is_playing(&self, key: Key) -> bool {
        self.with(|state| {
            state.slots.get(&key).is_some_and(|slot| {
                !state.held(key.0) && !slot.stage.is_asleep() && slot.player.wants_play()
            })
        })
        .unwrap_or(false)
    }

    /// The slot's state, for tests: `None` without one, else whether it
    /// sleeps.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn asleep(&self, key: Key) -> Option<bool> {
        self.with(|state| state.slots.get(&key).map(|slot| slot.stage.is_asleep()))
            .flatten()
    }

    /// The keys with a slot, for tests.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn keys(&self) -> Vec<Key> {
        self.with(|state| state.slots.keys().copied().collect())
            .unwrap_or_default()
    }
}

/// A userpic's playing clip, as its row renders it: the layer redraws it
/// from the pool's current player.
#[derive(Clone)]
pub(crate) struct UserpicFrame {
    videos: Rc<UserpicVideos>,
    key: Key,
    player: VideoPlayer,
    /// The color behind the circle, painted over a GPU surface's corners.
    behind: Hsla,
}

impl UserpicFrame {
    pub(super) fn new(
        videos: Rc<UserpicVideos>,
        key: Key,
        player: VideoPlayer,
        behind: Hsla,
    ) -> Self {
        Self {
            videos,
            key,
            player,
            behind,
        }
    }

    fn picture(player: &VideoPlayer, size: f32, behind: Hsla) -> AnyElement {
        div()
            .size(px(size))
            .child(
                video_frame(player)
                    .object_fit(ObjectFit::Cover)
                    .corner_radii(Corners::all(px(size / 2.)), behind),
            )
            .into_any_element()
    }

    /// `still` with the clip over it, `size` pt square.
    pub(in crate::ui) fn over(this: Option<&Self>, still: AnyElement, size: f32) -> AnyElement {
        let Some(this) = this else {
            return still;
        };
        let (videos, key, behind) = (this.videos.clone(), this.key, this.behind);
        let tile =
            super::anim_layer::tile(Self::picture(&this.player, size, behind), 0, move || {
                videos
                    .current(key)
                    .map(|player| Self::picture(&player, size, behind))
            });
        div()
            .relative()
            .flex_none()
            .size(px(size))
            .child(still)
            .child(div().absolute().top_0().left_0().size(px(size)).child(tile))
            .into_any_element()
    }
}

impl std::fmt::Debug for UserpicFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserpicFrame")
            .field("key", &self.key)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{Admit, MAX_AWAKE, UserpicVideos, admit, decode_edge, survives};
    use quill::clock::Instant;
    use quill::ids::{AccountKey, FileId};
    use std::time::Duration;

    /// A clip that failed on one account is tried again on another: file
    /// ids are per client.
    #[test]
    fn a_failed_clip_is_the_accounts_that_saw_it_fail() {
        let videos = UserpicVideos::default();
        let a = AccountKey::primary();
        let b = AccountKey("second".into());
        videos.own(&a);
        videos.mark_failed(FileId(5), "/clip.mp4");
        videos.own(&a);
        assert!(videos.has_failed(FileId(5)), "same account keeps it");
        videos.own(&b);
        assert!(!videos.has_failed(FileId(5)), "another account tries again");
    }

    /// Sweep 14-006: a clip that failed stays a still while its file is the
    /// same, and is tried again once the file is another one.
    #[gpui_kit::test]
    fn a_failed_clip_is_tried_again_on_a_different_file(cx: &mut gpui_kit::TestAppContext) {
        let videos = UserpicVideos::default();
        videos.own(&AccountKey::primary());
        let key = (super::Surface::ChatList, 1);
        videos.mark_failed(FileId(5), "/a.mp4");
        cx.update(|cx| {
            let same = videos.frame(key, FileId(5), 32., || Some("/a.mp4".into()), cx);
            assert!(same.is_none());
            assert_eq!(videos.failed_on(FileId(5)), Some("/a.mp4".into()));
            let other = videos.frame(key, FileId(5), 32., || Some("/b.mp4".into()), cx);
            // Only AVPlayer refuses a missing file at once; the FFmpeg
            // backend opens it on its decode thread and fails later.
            if cfg!(target_os = "macos") {
                assert!(other.is_none(), "the missing file fails again");
                assert_eq!(
                    videos.failed_on(FileId(5)),
                    Some("/b.mp4".into()),
                    "the other file was tried"
                );
            }
        });
    }

    #[test]
    fn userpics_decode_at_their_size_in_device_pixels() {
        assert_eq!(decode_edge(32., 1.), 32);
        assert_eq!(decode_edge(32., 2.), 64);
        assert_eq!(decode_edge(46., 2.), 92);
        assert_eq!(decode_edge(46., 1.5), 69);
        assert_eq!(decode_edge(32., 0.), 64);
        assert_eq!(decode_edge(32., f32::NAN), 64);
        assert_eq!(decode_edge(400., 2.), 320);
        assert_eq!(decode_edge(2., 1.), 16);
    }

    #[test]
    fn a_slot_lives_while_its_row_renders() {
        assert!(survives(4, 5));
        assert!(survives(5, 5));
        assert!(!survives(3, 5));
        assert!(survives(u64::MAX, 1));
    }

    #[test]
    fn the_pool_opens_until_full_then_evicts_the_longest_off_screen() {
        let now = Instant::now();
        let ago = |ms| now.checked_sub(Duration::from_millis(ms)).unwrap();
        assert_eq!(admit::<u8>(&[], MAX_AWAKE), Admit::Open);
        assert_eq!(admit(&[(1u8, None), (2, Some(ago(10)))], 3), Admit::Open);
        assert_eq!(
            admit(&[(1u8, Some(ago(10))), (2, None), (3, Some(ago(500)))], 3),
            Admit::Evict(3)
        );
        assert_eq!(admit(&[(1u8, None), (2, None)], 2), Admit::Refuse);
    }
}
