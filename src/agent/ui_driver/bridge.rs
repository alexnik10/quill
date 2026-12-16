//! The queue between the tool threads and the UI thread. A tool files a
//! [`UiCommand`] with [`send`] and waits; the UI thread drains [`take`] on
//! its agent wake-up (`src/ui/agent_driver.rs`) and answers each one.
//! Nothing here blocks the UI thread or the TDLib receive thread.
//!
//! Also the driving clock: the tree is forced on only while an agent drove
//! within [`DRIVE_WINDOW`] ([`wants_forced`]), and the real-input clock
//! ([`note_real_input`]); the pause itself is in `super::takeover`.

use super::keys::KeyChord;
use super::shot::{Shot, ShotOptions};
use super::tree::{UiNode, UiTree};
use crate::clock::Instant;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where a click, hover or scroll lands.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A node id from `read_ui_tree`.
    Node(String),
    /// A window point in logical pixels.
    Point { x: f32, y: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

/// What the UI thread does for an agent.
#[derive(Debug, Clone, PartialEq)]
pub enum UiCommand {
    /// Which chat is open and whether the window is active. Answered at
    /// once, without a frame.
    State,
    ReadTree,
    Click {
        target: Target,
        button: Button,
        count: u32,
    },
    Hover {
        target: Target,
    },
    Scroll {
        target: Target,
        dx: f32,
        dy: f32,
    },
    TypeText {
        text: String,
    },
    PressKeys {
        chords: Vec<KeyChord>,
    },
    /// Right-click `target` and report the nodes that appeared.
    OpenMenu {
        target: Target,
    },
    /// A send the composer handed to the agent path ([`UiSend`]) went out:
    /// clear the composer if it still holds `text` for `chat_id`. Answered
    /// at once.
    ComposerSent {
        account: crate::ids::AccountKey,
        chat_id: i64,
        text: String,
    },
}

impl UiCommand {
    /// Whether the command sends input to the window.
    pub fn is_input(&self) -> bool {
        !matches!(
            self,
            UiCommand::State | UiCommand::ReadTree | UiCommand::ComposerSent { .. }
        )
    }

    /// The tool's name in the activity log (`ui_click`), `None` for the
    /// commands that are not logged.
    pub fn log_name(&self) -> Option<&'static str> {
        Some(match self {
            UiCommand::Click { .. } => "ui_click",
            UiCommand::Hover { .. } => "ui_hover",
            UiCommand::Scroll { .. } => "ui_scroll",
            UiCommand::TypeText { .. } => "ui_type",
            UiCommand::PressKeys { .. } => "ui_keys",
            UiCommand::OpenMenu { .. } => "ui_menu",
            UiCommand::State | UiCommand::ReadTree | UiCommand::ComposerSent { .. } => {
                return None;
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiRequest {
    pub id: u64,
    /// The MCP client's name, for the log.
    pub agent: String,
    pub command: UiCommand,
    /// A screenshot after the command (`super::shot`): of the window for
    /// `ReadTree`, of the window the input left for an input command.
    pub shot: Option<ShotOptions>,
}

/// Whether Quill's main window can draw the frames the driver waits for, as
/// the UI reads it from the window (`QuillApp::driver_window_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowState {
    /// At least part of it is on screen.
    #[default]
    Visible,
    /// Shown but not presented: covered by other windows, on another
    /// desktop or Space, or on a sleeping display (as far as the platform
    /// tells; see GPUI's `WindowVisibility`).
    Hidden,
    /// Minimised to the Dock or taskbar.
    Minimised,
    /// No main window answers.
    NotOpen,
    /// The UI did not answer in time (its thread is busy or stuck); there
    /// may still be a window.
    NotAnswering,
}

impl WindowState {
    /// The value `quill_status` reports.
    pub fn as_str(self) -> &'static str {
        match self {
            WindowState::Visible => "visible",
            WindowState::Hidden => "hidden",
            WindowState::Minimised => "minimised",
            WindowState::NotOpen => "not open",
            WindowState::NotAnswering => "not answering",
        }
    }
}

/// What `UiCommand::State` answers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiState {
    pub open_chat: Option<i64>,
    pub window_active: bool,
    /// The tree is being built every frame right now.
    pub forced: bool,
    pub window: WindowState,
}

/// A message the composer was told to send while an agent drove: the UI
/// built the request as it would have sent it and kept the draft; the tool
/// thread sends it through the agent path (grants, pacing, confirmation,
/// activity log) and tells the UI with [`UiCommand::ComposerSent`].
#[derive(Debug, Clone, PartialEq)]
pub struct UiSend {
    /// The account the window showed when the composer was asked to send:
    /// the chat id means nothing in another account.
    pub account: crate::ids::AccountKey,
    pub chat_id: i64,
    pub chat_title: String,
    /// The composer's text, as the draft holds it.
    pub text: String,
    /// The `sendMessage` request, without `@extra`.
    pub request: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiReply {
    State(UiState),
    Tree(UiTree),
    /// `ReadTree` with a screenshot: the tree of the frame the screenshot
    /// shows.
    Shot {
        tree: UiTree,
        shot: Shot,
    },
    /// Input ran; `added` lists the nodes that appeared since, `refusals`
    /// what a handler refused to do for the agent, `ui_send` a composer
    /// send handed to the agent path.
    Done {
        tree: UiTree,
        added: Vec<UiNode>,
        refusals: Vec<String>,
        ui_send: Option<UiSend>,
        /// The screenshot asked for, or why there is none; `tree` is then
        /// the tree of the frame it shows.
        shot: Option<Result<Shot, String>>,
    },
    /// A command without a tree ran (`ComposerSent`).
    Ok,
    /// The UI did not run the command; the text says why and what to do.
    Refused(String),
}

/// A request the UI thread took and must answer.
pub struct Pending {
    pub request: UiRequest,
    reply: SyncSender<UiReply>,
    /// How far the command got, shared with the tool waiting on it.
    stage: Arc<Mutex<Stage>>,
}

/// How far one command got. The tool and the UI thread move it under one
/// lock, so "the tool gave up" and "the UI injected input" can't both be
/// true of the same moment: whichever comes first decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// No input went in yet and the tool has not given up (in the queue, or
    /// taken by the UI): whichever comes first decides.
    Undecided,
    /// The UI injected input (a click, keys, text) for it.
    Injected,
    /// The tool stopped waiting before any input went in.
    GaveUp,
    /// The tool stopped waiting after input went in: the command ran, its
    /// answer is lost.
    GaveUpAfterInjecting,
}

impl Stage {
    fn change(stage: &Mutex<Stage>, next: impl FnOnce(Stage) -> Stage) -> Stage {
        let mut stage = crate::locks::lock_or_recover(stage);
        *stage = next(*stage);
        *stage
    }
}

impl Pending {
    pub fn answer(self, reply: UiReply) {
        let _ = self.reply.try_send(reply);
    }

    /// Whether the tool gave up on this command (a retry may be on its way,
    /// so injecting now would act twice).
    pub fn cancelled(&self) -> bool {
        matches!(
            *crate::locks::lock_or_recover(&self.stage),
            Stage::GaveUp | Stage::GaveUpAfterInjecting
        )
    }

    /// The UI is about to inject input for this command. `false` when the
    /// tool gave up first, and nothing may be injected; otherwise the
    /// command counts as run, so a timeout after this is reported as such.
    pub fn begin_input(&self) -> bool {
        let now = Stage::change(&self.stage, |stage| match stage {
            Stage::Undecided | Stage::Injected => Stage::Injected,
            gave_up => gave_up,
        });
        now == Stage::Injected
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeError {
    /// Too many commands wait already.
    Busy,
    /// The UI thread did not answer in time and ran nothing.
    Timeout,
    /// The UI ran the command (input went in) but its answer did not come
    /// in time: it must not be sent again.
    RanNoAnswer,
}

static QUEUE: Mutex<VecDeque<Pending>> = Mutex::new(VecDeque::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(0);
/// Commands waiting at once, across agents.
const MAX_WAITING: usize = 8;

/// File `command` and wait up to `timeout` for the UI's answer. On timeout
/// the command is withdrawn or, if the UI took it already, cancelled (an
/// answer that raced the withdrawal still counts).
pub fn send(agent: &str, command: UiCommand, timeout: Duration) -> Result<UiReply, BridgeError> {
    post(agent, command)?.wait(timeout)
}

/// [`send`] with a screenshot after the command.
pub fn send_with_shot(
    agent: &str,
    command: UiCommand,
    shot: Option<ShotOptions>,
    timeout: Duration,
) -> Result<UiReply, BridgeError> {
    post_with_shot(agent, command, shot)?.wait(timeout)
}

/// A filed command, waiting for the UI's answer.
pub struct Ticket {
    id: u64,
    rx: Receiver<UiReply>,
    stage: Arc<Mutex<Stage>>,
}

impl Ticket {
    /// The answer, if it is in already.
    pub fn poll(&self) -> Option<UiReply> {
        self.rx.try_recv().ok()
    }

    /// Wait up to `timeout`; on timeout the command is withdrawn and
    /// cancelled.
    pub fn wait(self, timeout: Duration) -> Result<UiReply, BridgeError> {
        if let Ok(reply) = self.rx.recv_timeout(timeout) {
            return Ok(reply);
        }
        self.give_up()
    }

    /// Stop waiting now: the command is withdrawn and cancelled, unless its
    /// answer is in already.
    pub fn give_up(self) -> Result<UiReply, BridgeError> {
        let ran = Stage::change(&self.stage, |stage| match stage {
            Stage::Injected | Stage::GaveUpAfterInjecting => Stage::GaveUpAfterInjecting,
            _ => Stage::GaveUp,
        }) == Stage::GaveUpAfterInjecting;
        withdraw(self.id);
        self.rx.try_recv().map_err(|_| {
            if ran {
                BridgeError::RanNoAnswer
            } else {
                BridgeError::Timeout
            }
        })
    }
}

/// File `command` without waiting (the UI thread is woken).
pub fn post(agent: &str, command: UiCommand) -> Result<Ticket, BridgeError> {
    post_with_shot(agent, command, None)
}

/// [`post`] with a screenshot after the command.
pub fn post_with_shot(
    agent: &str,
    command: UiCommand,
    shot: Option<ShotOptions>,
) -> Result<Ticket, BridgeError> {
    let mut queue = crate::locks::lock_or_recover(&QUEUE);
    // The clear that follows a send that already went out is never turned
    // away: dropping it would leave the text in the composer to be sent again.
    let is_clear = matches!(command, UiCommand::ComposerSent { .. });
    if queue.len() >= MAX_WAITING && !is_clear {
        return Err(BridgeError::Busy);
    }
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let (reply, rx) = mpsc::sync_channel(1);
    let stage = Arc::new(Mutex::new(Stage::Undecided));
    queue.push_back(Pending {
        request: UiRequest {
            id,
            agent: agent.to_string(),
            command,
            shot,
        },
        reply,
        stage: stage.clone(),
    });
    drop(queue);
    crate::wake::AGENT.poke();
    Ok(Ticket { id, rx, stage })
}

fn withdraw(id: u64) {
    crate::locks::lock_or_recover(&QUEUE).retain(|p| p.request.id != id);
}

/// Every command waiting, oldest first. The UI thread answers each.
pub fn take() -> Vec<Pending> {
    crate::locks::lock_or_recover(&QUEUE).drain(..).collect()
}

/// How many commands wait for the UI.
pub fn waiting() -> usize {
    crate::locks::lock_or_recover(&QUEUE).len()
}

/// Answer every waiting command with `reason` (Agent access went off).
pub fn refuse_all(reason: &str) {
    for pending in take() {
        pending.answer(UiReply::Refused(reason.to_string()));
    }
}

/// When an agent last read or drove the window, and when the user last gave
/// it real input; `None` is "never".
struct DriverClock {
    drive: Option<Instant>,
    real_input: Option<Instant>,
}

static CLOCK: Mutex<DriverClock> = Mutex::new(DriverClock {
    drive: None,
    real_input: None,
});

/// How long after the last command the tree keeps being built.
pub const DRIVE_WINDOW: Duration = Duration::from_secs(30);

/// Record that an agent used the driver now.
pub fn note_drive() {
    crate::locks::lock_or_recover(&CLOCK).drive = Some(Instant::now());
}

/// Whether an agent used the driver within [`DRIVE_WINDOW`].
pub fn drove_recently() -> bool {
    crate::locks::lock_or_recover(&CLOCK)
        .drive
        .is_some_and(|at| at.elapsed() < DRIVE_WINDOW)
}

/// Whether the window should build its element tree every frame: the
/// switches are on, an agent is connected and one drove recently.
pub fn wants_forced() -> bool {
    crate::agent::access::enabled()
        && crate::agent::access::ui_driver()
        && !crate::agent::activity::connected().is_empty()
        && drove_recently()
}

/// Record input that came from the user, not from the driver.
pub fn note_real_input() {
    crate::locks::lock_or_recover(&CLOCK).real_input = Some(Instant::now());
}

/// Milliseconds since the user's last real input, `None` if never seen.
pub fn real_input_age_ms() -> Option<u64> {
    let at = crate::locks::lock_or_recover(&CLOCK).real_input?;
    Some(u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX))
}

/// Pause or resume the driver. Paused, every driver tool refuses. The
/// pause lives in the takeover record (`super::takeover`).
pub fn set_paused(on: bool) {
    if on {
        super::takeover::pause(super::takeover::PauseReason::Input);
    } else {
        super::takeover::let_continue();
    }
}

pub fn paused() -> bool {
    super::takeover::paused()
}

#[cfg(test)]
mod tests {
    use super::{BridgeError, UiCommand, UiReply, UiState, WindowState, post, send, take, waiting};
    use std::time::Duration;

    /// The queue is process-wide and turning the switch off drains it, so
    /// these tests take turns with the switch-turning tests.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        crate::locks::lock_or_recover(&crate::agent::access::TEST_LOCK)
    }

    #[test]
    fn a_timeout_after_input_went_in_says_it_ran() {
        let _guard = lock();
        // Taken, no input yet: giving up is a plain timeout and the UI may
        // not inject afterwards.
        let ticket = post("Test", UiCommand::State).unwrap_or_else(|e| panic!("post: {e:?}"));
        let pending = take().pop().unwrap_or_else(|| panic!("queued"));
        assert_eq!(ticket.wait(Duration::ZERO), Err(BridgeError::Timeout));
        assert!(pending.cancelled());
        assert!(!pending.begin_input(), "nothing injects after a give-up");
        // Input went in first: the tool is told the command ran.
        let ticket = post("Test", UiCommand::State).unwrap_or_else(|e| panic!("post: {e:?}"));
        let pending = take().pop().unwrap_or_else(|| panic!("queued"));
        assert!(pending.begin_input());
        assert_eq!(ticket.wait(Duration::ZERO), Err(BridgeError::RanNoAnswer));
        assert!(pending.cancelled(), "later steps stop");
        assert!(!pending.begin_input());
    }

    #[test]
    fn the_composer_clear_after_a_send_is_not_turned_away_when_the_queue_is_full() {
        let _guard = lock();
        let tickets: Vec<_> = (0..super::MAX_WAITING)
            .map(|_| post("Test", UiCommand::ReadTree))
            .collect();
        assert!(tickets.iter().all(Result::is_ok));
        assert_eq!(
            post("Test", UiCommand::ReadTree).err(),
            Some(BridgeError::Busy)
        );
        let clear = UiCommand::ComposerSent {
            account: crate::ids::AccountKey("a".into()),
            chat_id: 1,
            text: "hi".into(),
        };
        assert!(post("Test", clear).is_ok());
        let _ = take();
    }

    #[test]
    fn a_command_goes_in_and_its_reply_comes_out() {
        let _guard = lock();
        let ticket = post("Test", UiCommand::State).unwrap_or_else(|e| panic!("post: {e:?}"));
        let pending = take()
            .pop()
            .unwrap_or_else(|| panic!("the command is queued"));
        assert_eq!(pending.request.command, UiCommand::State);
        assert_eq!(pending.request.agent, "Test");
        assert!(!pending.cancelled());
        let state = UiState {
            open_chat: Some(7),
            window_active: true,
            forced: false,
            window: WindowState::Hidden,
        };
        pending.answer(UiReply::State(state.clone()));
        assert_eq!(ticket.poll(), Some(UiReply::State(state)));
        assert_eq!(waiting(), 0);
    }

    #[test]
    fn an_unanswered_command_times_out_and_is_withdrawn() {
        let _guard = lock();
        // Nobody answers, so a zero wait expires at once.
        let result = send("Test", UiCommand::ReadTree, Duration::ZERO);
        assert_eq!(result, Err(BridgeError::Timeout));
        assert_eq!(waiting(), 0, "withdrawn");
    }

    #[test]
    fn commands_know_their_log_names() {
        assert_eq!(UiCommand::ReadTree.log_name(), None);
        assert_eq!(
            UiCommand::TypeText { text: "a".into() }.log_name(),
            Some("ui_type")
        );
        assert!(
            !UiCommand::ComposerSent {
                account: crate::ids::AccountKey("a".into()),
                chat_id: 1,
                text: String::new()
            }
            .is_input()
        );
    }
}
