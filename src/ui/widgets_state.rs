//! Message widgets on screen: one entry per widget message seen, with its
//! lifecycle (the live stages hold its runtime), where it is drawn, its last
//! frame and what it asked for (`ui/widgets_ui.rs` drives them,
//! `ui/widget_bubble.rs` draws them). docs/decisions/message-widgets.md.
#![deny(clippy::indexing_slicing)]

use super::owned_image::OwnedImage;
use super::widget_runtime::Runtime;
use gpui_kit::{EntityId, Task};
use quill::clock::Instant;
use quill::ids::ChatId;
use quill::message_widget::storage::{Area, Stored};
use quill::message_widget::surface::ContentSafeArea;
use quill::message_widget::{Lifecycle, WidgetKey};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What one runtime was started for: a new value restarts it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Identity {
    pub html: String,
    pub is_copy: bool,
    pub can_send_queries: bool,
    pub can_send_background_queries: bool,
    /// For profile widgets, whether the viewer is exposed (`is_bot_started`).
    pub has_viewer: bool,
}

/// When to poll the public data of a widget that asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Poll {
    /// It did not ask (or has no `widget_id`).
    Off,
    /// A poll is due at this time (on screen) or when it comes back.
    Due(Instant),
    /// The poll with this request is with TDLib; only its answer ends it,
    /// or the request leaving flight with none (dropped by the stale sweep
    /// or a reconnect), which a look after `asked` finds.
    Asking {
        request: quill::ids::RequestId,
        asked: Instant,
    },
}

/// One window's card of a widget: the width it gives it (CSS px) and the
/// view its history draws in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Showing {
    pub width: f32,
    pub view: Option<EntityId>,
}

/// Where a widget is drawn. A widget can be drawn in several windows (the
/// same chat in main and in a chat window), but it has one runtime with
/// one width: the owner's. The owner lays it out and ticks it; every other
/// window draws the owner's frame scaled into its own card
/// (`widget_bubble.rs`). Only the owner's pass moves the runtime's width,
/// so two windows never flip it between them.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Presence {
    /// No window draws it, since this count of `WidgetsUi::clock`.
    Hidden { since: u64 },
    /// Drawn by `owner` (`None`: the main window) and by `others`.
    Shown {
        owner: Option<ChatId>,
        at: Showing,
        others: HashMap<Option<ChatId>, Showing>,
    },
}

/// What a window's pass did to a widget's [`Presence`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PresenceChange {
    /// Nothing the runtime needs to hear.
    Same,
    /// It was off screen and now shows.
    CameBack,
    /// The owner's width changed: the runtime lays out at it.
    Width(f32),
    /// No window draws it any more.
    Hid,
}

impl Presence {
    pub(super) fn is_shown(&self) -> bool {
        matches!(self, Self::Shown { .. })
    }

    /// When it went off screen, 0 while on screen (the pool's order).
    pub(super) fn hidden_since(&self) -> u64 {
        match self {
            Self::Hidden { since } => *since,
            Self::Shown { .. } => 0,
        }
    }

    /// The window that lays it out, while shown.
    pub(super) fn owner(&self) -> Option<Option<ChatId>> {
        match self {
            Self::Shown { owner, .. } => Some(*owner),
            Self::Hidden { .. } => None,
        }
    }

    /// The width the runtime lays out at (0 off screen).
    pub(super) fn width(&self) -> f32 {
        match self {
            Self::Shown { at, .. } => at.width,
            Self::Hidden { .. } => 0.0,
        }
    }

    /// `window` draws it.
    pub(super) fn drawn_in(&self, window: Option<ChatId>) -> bool {
        match self {
            Self::Shown { owner, others, .. } => *owner == window || others.contains_key(&window),
            Self::Hidden { .. } => false,
        }
    }

    /// The views of every window that draws it.
    pub(super) fn views(&self) -> Vec<Option<EntityId>> {
        match self {
            Self::Shown { at, others, .. } => std::iter::once(at.view)
                .chain(others.values().map(|showing| showing.view))
                .collect(),
            Self::Hidden { .. } => Vec::new(),
        }
    }

    /// `window`'s pass drew it with `showing`. The first window to show it
    /// owns it; a width change counts from the owner only.
    pub(super) fn show(&mut self, window: Option<ChatId>, showing: Showing) -> PresenceChange {
        match self {
            Self::Hidden { .. } => {
                *self = Self::Shown {
                    owner: window,
                    at: showing,
                    others: HashMap::new(),
                };
                PresenceChange::CameBack
            }
            Self::Shown { owner, at, .. } if *owner == window => {
                at.view = showing.view.or(at.view);
                if (at.width - showing.width).abs() > 0.5 {
                    at.width = showing.width;
                    PresenceChange::Width(showing.width)
                } else {
                    PresenceChange::Same
                }
            }
            Self::Shown { others, .. } => {
                let view = others.get(&window).and_then(|old| old.view);
                others.insert(
                    window,
                    Showing {
                        width: showing.width,
                        view: showing.view.or(view),
                    },
                );
                PresenceChange::Same
            }
        }
    }

    /// `window` stopped drawing it (its pass left it out, or the window
    /// went). The owner leaving hands it to another window that draws it,
    /// at that window's width; the last one leaving hides it at `clock`.
    pub(super) fn leave(&mut self, window: Option<ChatId>, clock: u64) -> PresenceChange {
        let Self::Shown { owner, at, others } = self else {
            return PresenceChange::Same;
        };
        if *owner != window {
            others.remove(&window);
            return PresenceChange::Same;
        }
        // The next owner: the lowest window, so the pick does not depend
        // on the map's order.
        let next = others.keys().copied().min();
        match next.and_then(|next| others.remove(&next).map(|showing| (next, showing))) {
            Some((next, showing)) => {
                let moved = (at.width - showing.width).abs() > 0.5;
                *owner = next;
                *at = showing;
                if moved {
                    PresenceChange::Width(showing.width)
                } else {
                    PresenceChange::Same
                }
            }
            None => {
                *self = Self::Hidden { since: clock };
                PresenceChange::Hid
            }
        }
    }
}

/// What the pointer is doing to a widget. It goes when the runtime does:
/// a press or hover that cannot end (the widget went off screen, its
/// runtime stopped or restarted) would never see its release or leave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Pointer {
    /// The widget claims long presses (a context menu of its own): its own
    /// say (`Gesture`), apart from where the mouse is.
    pub hold: bool,
    pub contact: Contact,
}

/// Where the mouse is on a widget, as the widget was told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Contact {
    #[default]
    Away,
    /// The mouse is over it (it was told so).
    Over,
    /// The widget took a press of this button (0 primary, 2 secondary)
    /// and has not seen its release.
    Pressed(i32),
}

impl Pointer {
    /// A later move is a hover again, not a drag.
    pub(super) fn release(&mut self) {
        self.contact = Contact::Away;
        self.hold = false;
    }
}

/// One running runtime and everything that belongs to it. It lives in the
/// `Loading` and `Running` stages only, so a stopped, released or
/// restarted widget starts with none of it.
pub(super) struct Live<R = Runtime> {
    pub runtime: R,
    /// Queries with TDLib: the request of each, to the token this runtime
    /// gave it. A new runtime starts empty, so a late answer to the
    /// runtime before never reaches it.
    pub queries: HashMap<quill::ids::RequestId, u64>,
    /// The theme and bubble color the runtime has, to send only changes.
    pub theme: (String, [u8; 3]),
    /// Profile surface layout (`viewport_height`, `content_safe_area`) last
    /// sent to the runtime, so only changes are forwarded.
    pub surface_layout: Option<(f64, ContentSafeArea)>,
    /// What the runtime itself asked for last (it animates): it ticks only
    /// while it is shown ([`ticks`]); hidden, the ask stays here, so
    /// coming back ticks it again.
    pub wants_frames: bool,
    pub cursor: String,
    pub pointer: Pointer,
}

impl<R> Live<R> {
    pub(super) fn new(runtime: R, theme: (String, [u8; 3])) -> Self {
        Self {
            runtime,
            queries: HashMap::new(),
            theme,
            surface_layout: None,
            wants_frames: false,
            cursor: String::new(),
            pointer: Pointer::default(),
        }
    }
}

/// It takes a display frame now: its runtime animates and a window draws it.
pub(super) fn ticks<R>(presence: &Presence, live: Option<&Live<R>>) -> bool {
    presence.is_shown() && live.is_some_and(|live| live.wants_frames)
}

pub(super) struct WidgetEntry {
    /// Its stage; the live stages hold its runtime and what belongs to it.
    pub lifecycle: Lifecycle<Live>,
    pub identity: Option<Identity>,
    /// The `WidgetData` JSON the runtime has.
    pub data: String,
    /// Public data from the last poll, newer than the message's own.
    pub polled: Option<String>,
    /// The last frame, at the owner's width: image, CSS width, CSS height.
    pub frame: Option<(OwnedImage, f32, f32)>,
    /// The height the bubble gives it at the owner's width, CSS px.
    pub height: f32,
    /// For profile widgets, the latest `(viewport_height, content_safe_area)`.
    pub profile_layout: Option<(f64, ContentSafeArea)>,
    pub presence: Presence,
    /// The window of its last press (`None`: the main one), where the
    /// links it opens and the copies it makes show while that window draws
    /// it ([`Self::asking_window`]).
    pub input_window: Option<ChatId>,
    pub poll: Poll,
    pub stored: Stored,
    /// The stored copy changed since the last write.
    pub unsaved: bool,
    /// The selected text, read after a press. It stays through a stop or a
    /// restart of the runtime and goes with the content.
    pub selection: String,
}

impl WidgetEntry {
    /// A press or a hover that cannot end: the widget went off screen, so
    /// the release or the leave would never reach it.
    pub(super) fn release_pointer(&mut self) {
        if let Some(live) = self.live_mut() {
            live.pointer.release();
        }
    }

    /// New content: the part bound to the old content goes whole (its last
    /// frame, height, poll and the runtime with what it asked for and the
    /// stops in a row), so a runtime that fails shows the failure and not
    /// the old picture.
    pub(super) fn replace_content(&mut self, identity: Identity, height: f32) {
        self.lifecycle = Lifecycle::Idle;
        self.polled = None;
        self.frame = None;
        self.height = height;
        self.poll = Poll::Off;
        self.selection.clear();
        self.identity = Some(identity);
    }

    /// The running runtime with what belongs to it.
    pub(super) fn live(&self) -> Option<&Live> {
        self.lifecycle.runtime()
    }

    pub(super) fn live_mut(&mut self) -> Option<&mut Live> {
        self.lifecycle.runtime_mut()
    }

    pub(super) fn new(stored: Stored, height: f32) -> Self {
        Self {
            lifecycle: Lifecycle::Idle,
            identity: None,
            data: String::new(),
            polled: None,
            frame: None,
            height,
            profile_layout: None,
            presence: Presence::Hidden { since: 0 },
            input_window: None,
            poll: Poll::Off,
            stored,
            unsaved: false,
            selection: String::new(),
        }
    }

    /// It takes a display frame now: its runtime animates and a window
    /// draws it.
    pub(super) fn ticks(&self) -> bool {
        ticks(&self.presence, self.live())
    }

    /// It holds a runtime or a frame (a few MB): what the hidden pool keeps
    /// to a few and the prune sheds.
    pub(super) fn holds_weight(&self) -> bool {
        self.frame.is_some() || self.runtime().is_some()
    }

    /// Drops the runtime and the frame; the entry keeps `stored` (and what
    /// of it is unwritten) and starts over from it when it shows again.
    pub(super) fn shed(&mut self) {
        self.lifecycle = Lifecycle::Idle;
        self.frame = None;
    }

    /// The runtime, while it is live.
    pub(super) fn runtime(&self) -> Option<&Runtime> {
        self.live().map(|live| &live.runtime)
    }

    /// The window its links and copies show in: the window of its last
    /// press while that window still draws it, else its owner.
    pub(super) fn asking_window(&self) -> Option<ChatId> {
        if self.presence.drawn_in(self.input_window) {
            return self.input_window;
        }
        self.presence.owner().flatten()
    }
}

/// How a window's pass drew one widget.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Noted {
    /// The card width, CSS px.
    pub width: f32,
}

/// Where the active bot profile widget is presented: the right info panel or
/// the wider centered profile modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProfileHost {
    InfoPanel,
    Modal,
}

/// Measured inner viewport `(width, height)` in CSS px of the active bot
/// profile widget container, updated by its paint probe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ProfileViewport {
    pub host: ProfileHost,
    pub width: f32,
    pub height: f32,
}

/// Geometry of a bot profile widget drawn in this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct ProfileNoted {
    pub width: f32,
    pub viewport_height: f64,
    pub content_safe_area: ContentSafeArea,
}

/// Pending reconciliation for bot profile widgets in the main window.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) enum ProfilePass {
    #[default]
    Idle,
    /// A main-window render pass is in progress; holds the profile widget
    /// drawn in this frame, if any.
    Queued(Option<(WidgetKey, ProfileNoted)>),
}

/// What the history passes of this frame drew, per window.
#[derive(Default)]
pub(super) struct Passes {
    /// The widgets each window's pass drew, with the width it gave them.
    pub seen: HashMap<Option<ChatId>, HashMap<WidgetKey, Noted>>,
    /// Windows whose pass waits for its reconcile.
    pub queued: HashSet<Option<ChatId>>,
    /// The view each window's history draws in, to redraw it alone.
    pub views: HashMap<Option<ChatId>, Option<EntityId>>,
}

#[derive(Default)]
pub(crate) struct WidgetsUi {
    pub(super) entries: HashMap<WidgetKey, WidgetEntry>,
    /// Counts going off screen, for the oldest-hidden release order.
    pub(super) clock: u64,
    /// Rows note themselves here while they render (`&self`).
    pub(super) passes: Cell<Passes>,
    /// Profile widget drawn in the main window's current render pass (`&self`).
    pub(super) profile_pass: Cell<ProfilePass>,
    /// Measured inner bounds of the active bot profile widget viewport (`&self`).
    pub(super) profile_viewport: Rc<Cell<Option<ProfileViewport>>>,
    /// Bot user id for which the user chose "View standard info" instead of
    /// its profile widget; cleared when closing or switching profiles.
    pub(super) standard_info_bot: Option<i64>,
    /// `sessionStorage`: lives while the app runs, never written.
    pub(super) session: HashMap<WidgetKey, Area>,
    /// The loop taking the runtimes' frames and events, from the first
    /// start on. It is this screen's and ends with it (an account switch);
    /// the next runtime start runs it again if it ended before.
    pub(super) lander: Lander,
    /// The next public data poll's timer.
    pub(super) poll_timer: Option<(Instant, Task<()>)>,
    /// The next storage write's timer.
    pub(super) save_timer: Option<Task<()>>,
    /// The device-pixel ratio each window drew its last frame at: a widget
    /// starts at the scale of the window that shows it (none before a frame).
    pub(super) scales: HashMap<Option<ChatId>, f32>,
    /// Whether this screen's account still has a widget folder.
    pub(super) storage: WidgetStorage,
    /// The warning before widgets turn on (`ui/widget_consent.rs`).
    pub(super) consent: Consent,
}

/// The warning shown before message widgets turn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Consent {
    #[default]
    Closed,
    /// Open, its "I understand" box clear: the confirm button is off.
    Open,
    /// Open, the box ticked: the confirm button turns widgets on.
    Understood,
}

/// The loop that lands the runtimes' frames: not started, or its task.
#[derive(Default)]
pub(super) enum Lander {
    #[default]
    NotStarted,
    Running(Task<()>),
}

impl Lander {
    /// The loop is alive: a finished one (its screen's updates stopped)
    /// is as good as none.
    pub(super) fn running(&self) -> bool {
        matches!(self, Self::Running(task) if !task.is_ready())
    }
}

/// Whether the account on this screen keeps its widgets' storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum WidgetStorage {
    /// Widgets run and their storage is written to the account's folder.
    #[default]
    Kept,
    /// The account logged out and its folder went: no widget starts and
    /// nothing is written, until the screen is replaced (round 18 C #10: a
    /// runtime left alive wrote the folder back).
    Forgotten,
}

/// Writes a widget's changed storage with `save`. The entry is clean only
/// once the write took: a failed one (a full disk, a folder that is not
/// writable) stays pending for the farewell, the next change's timer and
/// the prune to write again.
pub(super) fn write_pending(unsaved: &mut bool, save: impl FnOnce() -> std::io::Result<()>) {
    if !*unsaved {
        return;
    }
    match save() {
        Ok(()) => *unsaved = false,
        Err(err) => eprintln!("quill: could not save a widget's storage: {err}"),
    }
}

/// Drops the hidden widgets that hold a runtime or a frame past `keep`,
/// oldest first, writing what they still had to keep with `save`. One
/// whose write fails sheds its runtime and frame and stays with its
/// `stored` copy, still unsaved for the save timer and the farewell: it
/// weighs nothing, so later passes neither retry it nor log it again.
pub(super) fn prune_hidden(
    entries: &mut HashMap<WidgetKey, WidgetEntry>,
    keep: usize,
    mut save: impl FnMut(WidgetKey, &Stored) -> std::io::Result<()>,
) {
    let mut hidden: Vec<(u64, WidgetKey)> = entries
        .iter()
        .filter(|(_, entry)| !entry.presence.is_shown() && entry.holds_weight())
        .map(|(key, entry)| (entry.presence.hidden_since(), *key))
        .collect();
    let Some(excess) = hidden.len().checked_sub(keep) else {
        return;
    };
    hidden.sort_unstable();
    for (_, key) in hidden.into_iter().take(excess) {
        let Some(entry) = entries.get_mut(&key) else {
            continue;
        };
        write_pending(&mut entry.unsaved, || save(key, &entry.stored));
        if entry.unsaved {
            entry.shed();
        } else {
            entries.remove(&key);
        }
    }
}

#[cfg(test)]
#[path = "widgets_state_tests.rs"]
mod tests;
