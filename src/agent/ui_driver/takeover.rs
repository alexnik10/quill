//! The takeover state: what Quill's window shows while an agent drives it
//! (`docs/decisions/agent-access.md`, phase 5 step 2).
//!
//! One process-wide record of facts ([`Facts`]: the drive session, the
//! pause, Stop) and one pure function, [`phase`], that turns the facts, the
//! switches and who is connected into what the window shows: [`Phase::Idle`],
//! [`Phase::Driving`], [`Phase::Paused`] or [`Phase::FadingOut`]. The UI,
//! the driver's refusals and `quill_status` all read [`current`]; nothing
//! keeps a second copy. Facts change only at events (a command, an aimed
//! step, real input, Esc, the pill's buttons, a disconnect seen by
//! [`observe`]); time does the rest.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Driving lasts this long after the agent's last command or step.
pub const HOLD: Duration = Duration::from_secs(4);
/// The glow fades in over this when an agent starts driving.
pub const FADE_IN: Duration = Duration::from_millis(240);
/// And out over this when it stops, disconnects or is stopped.
pub const FADE_OUT: Duration = Duration::from_millis(600);
/// The ghost cursor's glide to the next target; a pointer step waits for it.
pub const GLIDE: Duration = Duration::from_millis(220);
/// The ring that pulses out of the ghost cursor on a click.
pub const PULSE: Duration = Duration::from_millis(380);
/// After the user answers the pill ("Let it continue") or one of the
/// agent's prompts (a confirm, a request), pointer moves do not pause for
/// this long (the user is moving the pointer away from the button).
pub const RESUME_GRACE: Duration = Duration::from_millis(1500);
/// A pointer move shorter than this (logical pixels) is jitter, not the
/// user reaching for the mouse.
pub const JITTER_PX: f32 = 4.0;

/// What the agent is about to do at its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aim {
    Click,
    Menu,
    Hover,
    Scroll,
    /// Typing into the focused text box; the point is its caret.
    Type,
}

/// The agent's latest step, for the ghost cursor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Action {
    pub aim: Aim,
    /// Where it lands, in window logical pixels.
    pub to: (f32, f32),
    /// Where the ghost glides from; `None` appears at `to`.
    pub from: Option<(f32, f32)>,
    pub at_ms: u64,
    /// When the click went in, for the press pulse.
    pub pressed_ms: Option<u64>,
}

/// Why the driver is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    /// The user pressed Esc.
    Escape,
    /// The user moved the mouse, clicked, scrolled or typed in the window.
    Input,
}

/// Input that came from the user (never the driver's own).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RealInput {
    Move { x: f32, y: f32 },
    Press,
    Scroll,
    Key,
}

/// One agent's turn at the window, from its first command until it ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// The MCP client's name.
    pub agent: String,
    pub started_ms: u64,
    /// Whether the session is live (and when its last command or step was)
    /// or was cut short: Stop, a disconnect, a switch turned off.
    /// Otherwise it ends [`HOLD`] after that last step.
    pub run: Run,
    pub action: Option<Action>,
}

/// Whether a session is still running or was cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// Live; `last_ms` is the last command or step.
    Active {
        last_ms: u64,
    },
    Ended {
        at_ms: u64,
    },
}

impl Session {
    fn running(&self) -> bool {
        matches!(self.run, Run::Active { .. })
    }

    /// The transition from `Ended` back to `Active` for a pause that is
    /// seen again with an agent connected: a new run from `now`, with no
    /// action and no agent name (the one connected may not be the one the
    /// user paused). Only [`observe`] calls it, and only for an ended
    /// session; a running one is left as it is.
    fn revive_unnamed(&mut self, now: u64) {
        if self.running() {
            return;
        }
        *self = Session {
            agent: String::new(),
            started_ms: now,
            run: Run::Active { last_ms: now },
            action: None,
        };
    }

    /// A step happened at `now`: a live session counts it as its latest.
    fn touch(&mut self, now: u64) {
        if let Run::Active { last_ms } = &mut self.run {
            *last_ms = (*last_ms).max(now);
        }
    }

    /// When it ends: when it was cut short, else [`HOLD`] after the last
    /// command.
    fn end_ms(&self) -> u64 {
        match self.run {
            Run::Ended { at_ms } => at_ms,
            Run::Active { last_ms } => last_ms.saturating_add(ms(HOLD)),
        }
    }
}

/// Whether the user holds the driver back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Hold {
    #[default]
    None,
    /// The user took the window back. `since_ms` is when the pause began,
    /// so what moves on screen can hold still at that moment.
    Paused { reason: PauseReason, since_ms: u64 },
    /// The user pressed Stop: UI commands are refused until the driving
    /// switch (or Agent access) goes off, or Quill restarts. A reconnect
    /// does not clear it.
    Stopped,
}

impl Hold {
    pub fn paused(self) -> Option<PauseReason> {
        match self {
            Hold::Paused { reason, .. } => Some(reason),
            Hold::None | Hold::Stopped => None,
        }
    }

    /// When the pause began (0 when not paused).
    pub fn paused_ms(self) -> u64 {
        match self {
            Hold::Paused { since_ms, .. } => since_ms,
            Hold::None | Hold::Stopped => 0,
        }
    }
}

/// Everything the phase is derived from, besides the switches and who is
/// connected ([`Live`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub session: Option<Session>,
    pub hold: Hold,
    /// When the user last pressed "Let it continue" or answered one of the
    /// agent's prompts (0: never), for [`RESUME_GRACE`].
    pub resumed_ms: u64,
    /// The user's real pointer, for the jitter check.
    pub last_pointer: Option<(f32, f32)>,
}

/// The parts of the phase read live from elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Live {
    /// At least one agent is connected.
    pub connected: bool,
    /// Agent access and "Let agents drive Quill's window" are on.
    pub allowed: bool,
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Idle,
    Driving {
        agent: String,
        since_ms: u64,
        action: Option<Action>,
    },
    Paused {
        agent: String,
        since_ms: u64,
        reason: PauseReason,
    },
    /// `since_ms` is when the session started, so a session that ends
    /// while still fading in fades out from where it got to.
    FadingOut {
        agent: String,
        since_ms: u64,
        ended_ms: u64,
        action: Option<Action>,
    },
}

fn ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl Phase {
    /// How much of the takeover is on screen, 0 to 1: fading in, full,
    /// fading out. A pause or an end during the fade-in carries on from
    /// the value reached, never jumping to full first.
    pub fn presence(&self, now: u64) -> f32 {
        match self {
            Phase::Idle => 0.0,
            Phase::Driving { since_ms, .. } | Phase::Paused { since_ms, .. } => {
                progress(*since_ms, now, FADE_IN)
            }
            Phase::FadingOut {
                since_ms, ended_ms, ..
            } => {
                let reached = progress(*since_ms, *ended_ms, FADE_IN);
                reached * (1.0 - progress(*ended_ms, now, FADE_OUT))
            }
        }
    }

    /// The ghost cursor's action, while it shows (driving or fading out).
    pub fn action(&self) -> Option<&Action> {
        match self {
            Phase::Driving { action, .. } | Phase::FadingOut { action, .. } => action.as_ref(),
            Phase::Idle | Phase::Paused { .. } => None,
        }
    }

    pub fn agent(&self) -> Option<&str> {
        match self {
            Phase::Idle => None,
            Phase::Driving { agent, .. }
            | Phase::Paused { agent, .. }
            | Phase::FadingOut { agent, .. } => Some(agent),
        }
    }
}

/// How far `now` is into a span of `length` that started at `start`, 0 to 1.
fn progress(start: u64, now: u64, length: Duration) -> f32 {
    let length = ms(length).max(1);
    (now.saturating_sub(start) as f32 / length as f32).clamp(0.0, 1.0)
}

/// What the window shows for `facts` at `now`.
pub fn phase(facts: &Facts, live: Live, now: u64) -> Phase {
    let Some(session) = &facts.session else {
        return Phase::Idle;
    };
    let on = live.connected && live.allowed && session.running();
    if on && let Some(reason) = facts.hold.paused() {
        return Phase::Paused {
            agent: session.agent.clone(),
            since_ms: session.started_ms,
            reason,
        };
    }
    let end = session.end_ms();
    if on && now < end {
        return Phase::Driving {
            agent: session.agent.clone(),
            since_ms: session.started_ms,
            action: session.action,
        };
    }
    if now < end.saturating_add(ms(FADE_OUT)) {
        return Phase::FadingOut {
            agent: session.agent.clone(),
            since_ms: session.started_ms,
            ended_ms: end.min(now),
            action: session.action,
        };
    }
    Phase::Idle
}

/// Record what [`Live`] says. With no agent connected or the switches off,
/// a running session ends now (and fades). Only the switches going off
/// forget the pause and Stop: an agent that disconnects and reconnects
/// (it may kill its `quill mcp` and start another) finds both where the
/// user left them. A pause seen again with an agent connected brings its
/// pill back, fading in, so the user can let it continue. The pill names
/// no agent then: the one connected may not be the one the user paused.
pub fn observe(facts: &mut Facts, live: Live, now: u64) {
    if !live.allowed {
        facts.hold = Hold::None;
    }
    if live.connected && live.allowed {
        if facts.hold.paused().is_some()
            && let Some(session) = facts.session.as_mut()
        {
            session.revive_unnamed(now);
        }
        return;
    }
    if let Some(session) = facts.session.as_mut()
        && session.running()
        && now < session.end_ms()
    {
        session.run = Run::Ended { at_ms: now };
    }
}

/// A command reached the window: start a session, or extend the running one.
pub fn command(facts: &mut Facts, agent: &str, now: u64) {
    let running = facts
        .session
        .as_ref()
        .is_some_and(|session| session.running() && now < session.end_ms());
    match facts.session.as_mut() {
        Some(session) if running => {
            session.run = Run::Active { last_ms: now };
            agent.clone_into(&mut session.agent);
        }
        _ => {
            facts.session = Some(Session {
                agent: agent.to_string(),
                started_ms: now,
                run: Run::Active { last_ms: now },
                action: None,
            });
        }
    }
}

/// Where the ghost cursor is at `now`: gliding from `from` to `to`.
pub fn ghost_point(action: &Action, now: u64) -> (f32, f32) {
    let (tx, ty) = action.to;
    let Some((fx, fy)) = action.from else {
        return action.to;
    };
    let t = ease_out_cubic(progress(action.at_ms, now, GLIDE));
    (fx + (tx - fx) * t, fy + (ty - fy) * t)
}

/// How far a ghost that appears (no `from`) has faded in, 0 to 1.
pub fn ghost_arrival(action: &Action, now: u64) -> f32 {
    if action.from.is_some() {
        1.0
    } else {
        progress(action.at_ms, now, GLIDE)
    }
}

/// The press pulse's progress, 0 to 1, while it runs.
pub fn press_pulse(action: &Action, now: u64) -> Option<f32> {
    let pressed = action.pressed_ms?;
    let t = progress(pressed, now, PULSE);
    (t < 1.0).then_some(t)
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// An agent is about to act at `to`.
pub fn aim(facts: &mut Facts, what: Aim, to: (f32, f32), now: u64) {
    let Some(session) = facts.session.as_mut() else {
        return;
    };
    let from = session.action.map(|before| ghost_point(&before, now));
    session.action = Some(Action {
        aim: what,
        to,
        from,
        at_ms: now,
        pressed_ms: None,
    });
    session.touch(now);
}

/// The aimed click went in.
pub fn press(facts: &mut Facts, now: u64) {
    if let Some(session) = facts.session.as_mut() {
        if let Some(action) = session.action.as_mut() {
            action.pressed_ms = Some(now);
        }
        session.touch(now);
    }
}

/// Whether `input` from the user pauses the driver now. Clicks, scrolls and
/// keys always do while an agent drives; a pointer move does only in the
/// active window, past the grace after "Let it continue", and further than
/// jitter from where the user's pointer last was.
pub fn pauses_on(facts: &Facts, phase: &Phase, input: RealInput, active: bool, now: u64) -> bool {
    if !matches!(phase, Phase::Driving { .. }) {
        return false;
    }
    match input {
        RealInput::Press | RealInput::Scroll | RealInput::Key => true,
        RealInput::Move { x, y } => {
            let settled =
                facts.resumed_ms == 0 || now >= facts.resumed_ms.saturating_add(ms(RESUME_GRACE));
            let moved = facts
                .last_pointer
                .is_some_and(|(px, py)| ((x - px).powi(2) + (y - py).powi(2)).sqrt() >= JITTER_PX);
            active && settled && moved
        }
    }
}

/// Pause for `reason` at `now`; an earlier pause and its reason are kept.
pub fn pause_at(facts: &mut Facts, reason: PauseReason, now: u64) {
    if facts.hold == Hold::None {
        facts.hold = Hold::Paused {
            reason,
            since_ms: now,
        };
    }
}

/// The user answered one of the agent's prompts: the hand leaving the
/// button is not the user taking the window back.
pub fn answered(facts: &mut Facts, now: u64) {
    facts.resumed_ms = now;
}

/// The user handed control back to the agent.
pub fn resume(facts: &mut Facts, now: u64) {
    if facts.hold.paused().is_some() {
        facts.hold = Hold::None;
    }
    facts.resumed_ms = now;
    if let Some(session) = facts.session.as_mut()
        && session.running()
    {
        session.touch(now);
    }
}

/// The user pressed Stop: the session ends now and UI commands are refused.
pub fn stop(facts: &mut Facts, now: u64) {
    facts.hold = Hold::Stopped;
    if let Some(session) = facts.session.as_mut()
        && session.running()
    {
        session.run = Run::Ended {
            at_ms: now.min(session.end_ms()),
        };
    }
}

/// When the phase next changes by itself (Driving ends, the fade ends),
/// for a window that is not animating to wake at.
pub fn next_change_ms(phase: &Phase, facts: &Facts) -> Option<u64> {
    let session = facts.session.as_ref()?;
    match phase {
        Phase::Driving { .. } => Some(session.end_ms()),
        Phase::FadingOut { ended_ms, .. } => Some(ended_ms.saturating_add(ms(FADE_OUT))),
        Phase::Idle | Phase::Paused { .. } => None,
    }
}

/// Whether something on screen moves at `now` by itself: a fade, a glide
/// or a press pulse (the glow's own motion is the UI's choice).
pub fn moving(phase: &Phase, now: u64) -> bool {
    let fading = match phase {
        Phase::Driving { since_ms, .. } | Phase::Paused { since_ms, .. } => {
            progress(*since_ms, now, FADE_IN) < 1.0
        }
        Phase::FadingOut { .. } => true,
        Phase::Idle => false,
    };
    fading
        || phase.action().is_some_and(|action| {
            progress(action.at_ms, now, GLIDE) < 1.0 || press_pulse(action, now).is_some()
        })
}

// --- the process-wide record ---

static FACTS: Mutex<Facts> = Mutex::new(Facts {
    session: None,
    hold: Hold::None,
    resumed_ms: 0,
    last_pointer: None,
});

/// Demos and tests pin the clock here (0: the real clock).
static CLOCK: AtomicU64 = AtomicU64::new(0);

fn epoch() -> crate::clock::Instant {
    static EPOCH: std::sync::OnceLock<crate::clock::Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(crate::clock::Instant::now)
}

/// Milliseconds on the takeover clock (starts at 1, so 0 means "never").
pub fn now_ms() -> u64 {
    match CLOCK.load(Ordering::Relaxed) {
        0 => u64::try_from(epoch().elapsed().as_millis())
            .unwrap_or(u64::MAX)
            .saturating_add(1),
        pinned => pinned,
    }
}

/// Pin the clock to `at` milliseconds, or `None` for the real clock. For
/// screenshot demos and tests: the glow and the ghost cursor then hold
/// still at a chosen moment.
pub fn pin_clock(at: Option<u64>) {
    CLOCK.store(at.map_or(0, |at| at.max(1)), Ordering::Relaxed);
}

fn live() -> Live {
    Live {
        connected: !crate::agent::activity::connected().is_empty(),
        allowed: crate::agent::access::enabled() && crate::agent::access::ui_driver(),
    }
}

fn with_facts<T>(f: impl FnOnce(&mut Facts, Live, u64) -> T) -> T {
    let live = live();
    let now = now_ms();
    let mut facts = crate::locks::lock_or_recover(&FACTS);
    observe(&mut facts, live, now);
    f(&mut facts, live, now)
}

/// The phase now, with the facts it came from.
pub fn snapshot() -> (Phase, Facts, u64) {
    with_facts(|facts, live, now| (phase(facts, live, now), facts.clone(), now))
}

/// The phase now.
pub fn current() -> Phase {
    snapshot().0
}

/// A command from `agent` reached the window.
pub fn note_command(agent: &str) {
    let starts = with_facts(|facts, live, now| {
        let idle = phase(facts, live, now) == Phase::Idle;
        command(facts, agent, now);
        idle
    });
    if starts {
        // The glow's sweep follows the system's low-power mode: ask now,
        // not at the battery watcher's next turn.
        crate::wake::BATTERY.poke();
    }
}

/// The driver is about to act at `to` (window pixels).
pub fn note_aim(what: Aim, to: (f32, f32)) {
    with_facts(|facts, _, now| aim(facts, what, to, now));
}

/// The aimed click went in.
pub fn note_press() {
    with_facts(|facts, _, now| press(facts, now));
}

/// Real input reached the window; pauses the driver when it should.
/// `on_controls`: the pointer is on the takeover's own pill, so the user
/// is answering it (Stop, "Let it continue"), not taking the window back.
/// Returns whether it paused.
pub fn note_real_input(input: RealInput, window_active: bool, on_controls: bool) -> bool {
    // Every pointer move lands here: without a session there is nothing
    // to pause, so skip reading who is connected.
    {
        let mut facts = crate::locks::lock_or_recover(&FACTS);
        if facts.session.is_none() {
            if let RealInput::Move { x, y } = input {
                facts.last_pointer = Some((x, y));
            }
            return false;
        }
    }
    let paused = with_facts(|facts, live, now| {
        let shown = phase(facts, live, now);
        let pause = !on_controls && pauses_on(facts, &shown, input, window_active, now);
        if let RealInput::Move { x, y } = input {
            facts.last_pointer = Some((x, y));
        }
        if pause {
            pause_at(facts, PauseReason::Input, now);
        }
        pause
    });
    if paused {
        crate::wake::AGENT.poke();
    }
    paused
}

/// Esc from the user: pauses the driver while it drives. Returns whether
/// it did (the key is then the pause's, not the window's).
pub fn note_escape() -> bool {
    let paused = with_facts(|facts, live, now| {
        let driving = matches!(phase(facts, live, now), Phase::Driving { .. });
        if driving {
            pause_at(facts, PauseReason::Escape, now);
        }
        driving
    });
    if paused {
        crate::wake::AGENT.poke();
    }
    paused
}

/// Pause for `reason` (kept when already paused).
pub fn pause(reason: PauseReason) {
    with_facts(|facts, _, now| pause_at(facts, reason, now));
    crate::wake::AGENT.poke();
}

/// The user answered one of the agent's prompts ([`answered`]).
pub fn note_answered() {
    with_facts(|facts, _, now| answered(facts, now));
}

/// The driving switch or Agent access went off: the pause and Stop are
/// forgotten, so turning it back on lets agents drive again.
pub fn forget_hold() {
    let mut facts = crate::locks::lock_or_recover(&FACTS);
    facts.hold = Hold::None;
}

/// The agent of the latest session, ended or not.
pub fn last_agent() -> Option<String> {
    crate::locks::lock_or_recover(&FACTS)
        .session
        .as_ref()
        .map(|session| session.agent.clone())
}

/// "Let it continue".
pub fn let_continue() {
    with_facts(|facts, _, now| resume(facts, now));
    crate::wake::AGENT.poke();
}

/// Stop: end the session, refuse every UI command waiting and to come.
pub fn stop_driving() {
    with_facts(|facts, _, now| stop(facts, now));
    super::bridge::refuse_all(&stopped_refusal());
    crate::wake::AGENT.poke();
}

pub fn paused() -> bool {
    crate::locks::lock_or_recover(&FACTS)
        .hold
        .paused()
        .is_some()
}

pub fn stopped() -> bool {
    crate::locks::lock_or_recover(&FACTS).hold == Hold::Stopped
}

/// Why the driver refuses every command right now: the user took control
/// or pressed Stop.
pub fn refusal() -> Option<String> {
    let facts = crate::locks::lock_or_recover(&FACTS);
    match facts.hold {
        Hold::Stopped => Some(stopped_refusal()),
        Hold::Paused { .. } => Some(paused_refusal()),
        Hold::None => None,
    }
}

pub fn paused_refusal() -> String {
    "The user took control of Quill, so the UI driver is paused. Wait, then call quill_status to see when you can drive again (ui_driver.paused turns false)."
        .into()
}

pub fn stopped_refusal() -> String {
    "The user pressed Stop in Quill: don't drive its window again. Tell the user; the chat tools (list_chats, read_history, send_message...) still work. Reconnecting does not undo Stop; only the user can, in Quill's settings."
        .into()
}

/// Back to no session, no pause, no Stop and the real clock.
#[cfg(any(test, feature = "test-support"))]
pub fn reset_for_test() {
    *crate::locks::lock_or_recover(&FACTS) = Facts::default();
    pin_clock(None);
}

#[cfg(test)]
#[path = "takeover_tests.rs"]
mod tests;
