//! Deterministic state machine for the interactive WASM demo's autonomous
//! attract-mode tour.
//!
//! No wall-clock reads or sleeps live here: callers pass monotonic millisecond
//! timestamps (`now_ms`), keeping every transition 100% deterministic in tests.

/// How long after the user's last interaction the tour waits before gently
/// resuming autonomous playback.
pub const IDLE_RESUME_MS: u64 = 18_000;

/// Each scripted beat in the autonomous tour loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourStep {
    /// Initial view: Weekend Hikers group chat with built-in wallpaper.
    WelcomeChat,
    /// Scroll up slightly through the chat history to show smooth GPU scrolling.
    ScrollHistory,
    /// Switch to the second demo chat with a different wallpaper.
    SwitchChatSecond,
    /// Type a mock reply into the composer.
    TypeReply,
    /// Commit the mock reply into the conversation.
    SubmitReply,
    /// Open the Full-Pane Pinned Messages view.
    OpenPinnedMessages,
    /// Return to the active chat from Pinned Messages.
    ClosePinnedMessages,
    /// Open Newsfeed with its Navigator sidebar.
    OpenNewsfeed,
    /// Toggle Newsfeed post density (Collapsed <-> Expanded).
    ToggleNewsfeedExpanded,
    /// Return from Newsfeed and toggle Floating vs Classic layout look.
    ToggleLayoutLook,
    /// Toggle Light <-> Dark theme before looping back to the start.
    ToggleTheme,
}

impl TourStep {
    /// How long to dwell on this step before advancing to the next beat.
    pub const fn dwell_ms(self) -> u64 {
        match self {
            Self::WelcomeChat => 3_500,
            Self::ScrollHistory => 2_800,
            Self::SwitchChatSecond => 3_200,
            Self::TypeReply => 2_200,
            Self::SubmitReply => 2_800,
            Self::OpenPinnedMessages => 3_400,
            Self::ClosePinnedMessages => 1_800,
            Self::OpenNewsfeed => 3_400,
            Self::ToggleNewsfeedExpanded => 3_400,
            Self::ToggleLayoutLook => 3_600,
            Self::ToggleTheme => 3_600,
        }
    }

    /// The next beat in the endless attract-mode loop.
    pub const fn next(self) -> Self {
        match self {
            Self::WelcomeChat => Self::ScrollHistory,
            Self::ScrollHistory => Self::SwitchChatSecond,
            Self::SwitchChatSecond => Self::TypeReply,
            Self::TypeReply => Self::SubmitReply,
            Self::SubmitReply => Self::OpenPinnedMessages,
            Self::OpenPinnedMessages => Self::ClosePinnedMessages,
            Self::ClosePinnedMessages => Self::OpenNewsfeed,
            Self::OpenNewsfeed => Self::ToggleNewsfeedExpanded,
            Self::ToggleNewsfeedExpanded => Self::ToggleLayoutLook,
            Self::ToggleLayoutLook => Self::ToggleTheme,
            Self::ToggleTheme => Self::WelcomeChat,
        }
    }

    /// Short human-readable caption for the tour status indicator.
    pub const fn caption(self) -> &'static str {
        match self {
            Self::WelcomeChat => "Group chat",
            Self::ScrollHistory => "Scrolling history",
            Self::SwitchChatSecond => "Switching chats",
            Self::TypeReply => "Composing a reply",
            Self::SubmitReply => "Sending message",
            Self::OpenPinnedMessages => "Pinned messages",
            Self::ClosePinnedMessages => "Back to chat",
            Self::OpenNewsfeed => "Newsfeed",
            Self::ToggleNewsfeedExpanded => "Expanded posts",
            Self::ToggleLayoutLook => "Classic & Floating looks",
            Self::ToggleTheme => "Light & dark themes",
        }
    }
}

/// Explicit state machine for the demo tour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoTourState {
    /// Driving Quill automatically; `step` is active until `next_at_ms`.
    Auto { step: TourStep, next_at_ms: u64 },
    /// Visitor interacted with the app; paused until `IDLE_RESUME_MS` elapses.
    UserActive {
        resume_step: TourStep,
        last_input_at_ms: u64,
    },
    /// Visitor explicitly clicked "Pause tour".
    PausedByUser { resume_step: TourStep },
    /// `prefers-reduced-motion: reduce` is active: stay static and interactive.
    PausedReducedMotion,
}

/// Action emitted by [`DemoTourState::tick`] when a beat should be applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourTick {
    /// Nothing to apply right now.
    Idle,
    /// Apply this tour beat to the live Quill UI.
    Apply(TourStep),
}

impl DemoTourState {
    /// Initial state at `now_ms`, honoring `prefers-reduced-motion`.
    pub const fn start(now_ms: u64, reduced_motion: bool) -> Self {
        if reduced_motion {
            Self::PausedReducedMotion
        } else {
            Self::Auto {
                step: TourStep::WelcomeChat,
                next_at_ms: now_ms.saturating_add(TourStep::WelcomeChat.dwell_ms()),
            }
        }
    }

    /// Immediate handover on any user click, drag, scroll, or keypress inside
    /// the demo.
    pub fn on_user_input(&mut self, now_ms: u64) {
        match *self {
            Self::Auto { step, .. } => {
                *self = Self::UserActive {
                    resume_step: step,
                    last_input_at_ms: now_ms,
                };
            }
            Self::UserActive { resume_step, .. } => {
                *self = Self::UserActive {
                    resume_step,
                    last_input_at_ms: now_ms,
                };
            }
            Self::PausedByUser { .. } | Self::PausedReducedMotion => {}
        }
    }

    /// Explicit Pause button clicked outside the bezel.
    pub fn pause_by_user(&mut self) {
        match *self {
            Self::Auto { step, .. } => {
                *self = Self::PausedByUser { resume_step: step };
            }
            Self::UserActive { resume_step, .. } => {
                *self = Self::PausedByUser { resume_step };
            }
            Self::PausedByUser { .. } | Self::PausedReducedMotion => {}
        }
    }

    /// Explicit Resume button clicked outside the bezel.
    pub fn resume_by_user(&mut self, now_ms: u64) -> TourTick {
        let step = match *self {
            Self::Auto { .. } => return TourTick::Idle,
            Self::UserActive { resume_step, .. } | Self::PausedByUser { resume_step } => {
                resume_step
            }
            Self::PausedReducedMotion => TourStep::WelcomeChat,
        };
        let next = step.next();
        *self = Self::Auto {
            step: next,
            next_at_ms: now_ms.saturating_add(next.dwell_ms()),
        };
        TourTick::Apply(next)
    }

    /// React to a live change in `prefers-reduced-motion`.
    pub fn set_reduced_motion(&mut self, reduced: bool, now_ms: u64) {
        if reduced {
            *self = Self::PausedReducedMotion;
        } else if matches!(*self, Self::PausedReducedMotion) {
            *self = Self::start(now_ms, false);
        }
    }

    /// Advance the state machine to `now_ms`.
    pub fn tick(&mut self, now_ms: u64) -> TourTick {
        match *self {
            Self::Auto { step, next_at_ms } => {
                if now_ms < next_at_ms {
                    return TourTick::Idle;
                }
                let next = step.next();
                *self = Self::Auto {
                    step: next,
                    next_at_ms: now_ms.saturating_add(next.dwell_ms()),
                };
                TourTick::Apply(next)
            }
            Self::UserActive {
                resume_step,
                last_input_at_ms,
            } => {
                if now_ms.saturating_sub(last_input_at_ms) < IDLE_RESUME_MS {
                    return TourTick::Idle;
                }
                let next = resume_step.next();
                *self = Self::Auto {
                    step: next,
                    next_at_ms: now_ms.saturating_add(next.dwell_ms()),
                };
                TourTick::Apply(next)
            }
            Self::PausedByUser { .. } | Self::PausedReducedMotion => TourTick::Idle,
        }
    }

    /// Whether the tour is currently running automatically.
    pub const fn is_auto(self) -> bool {
        matches!(self, Self::Auto { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_in_auto_when_motion_allowed_and_advances_on_schedule() {
        let mut state = DemoTourState::start(1_000, false);
        assert!(state.is_auto());
        assert_eq!(state.tick(1_000), TourTick::Idle);
        assert_eq!(
            state.tick(1_000 + TourStep::WelcomeChat.dwell_ms() - 1),
            TourTick::Idle
        );
        let first_advance = 1_000 + TourStep::WelcomeChat.dwell_ms();
        assert_eq!(
            state.tick(first_advance),
            TourTick::Apply(TourStep::ScrollHistory)
        );
    }

    #[test]
    fn respects_prefers_reduced_motion_and_stays_static() {
        let mut state = DemoTourState::start(0, true);
        assert_eq!(state, DemoTourState::PausedReducedMotion);
        assert!(!state.is_auto());
        assert_eq!(state.tick(100_000), TourTick::Idle);
        state.on_user_input(100_000);
        assert_eq!(state, DemoTourState::PausedReducedMotion);
        assert_eq!(state.tick(200_000), TourTick::Idle);
    }

    #[test]
    fn immediate_handover_on_user_input_and_gentle_idle_resume() {
        let mut state = DemoTourState::start(0, false);
        state.on_user_input(500);
        assert_eq!(
            state,
            DemoTourState::UserActive {
                resume_step: TourStep::WelcomeChat,
                last_input_at_ms: 500,
            }
        );
        // Repeated input extends the idle window.
        state.on_user_input(5_000);
        assert_eq!(state.tick(5_000 + IDLE_RESUME_MS - 1), TourTick::Idle);
        // After IDLE_RESUME_MS of quiet, the tour resumes on the next step.
        assert_eq!(
            state.tick(5_000 + IDLE_RESUME_MS),
            TourTick::Apply(TourStep::ScrollHistory)
        );
        assert!(state.is_auto());
    }

    #[test]
    fn pause_and_resume_by_user_control() {
        let mut state = DemoTourState::start(0, false);
        state.pause_by_user();
        assert!(!state.is_auto());
        // Stays paused indefinitely even past IDLE_RESUME_MS.
        assert_eq!(state.tick(IDLE_RESUME_MS * 10), TourTick::Idle);
        // Explicit resume immediately advances to the next beat.
        assert_eq!(
            state.resume_by_user(50_000),
            TourTick::Apply(TourStep::ScrollHistory)
        );
        assert!(state.is_auto());
    }

    #[test]
    fn tour_loops_through_all_steps_and_returns_to_start() {
        let mut state = DemoTourState::start(0, false);
        let mut now = 0u64;
        let mut seen = Vec::new();
        for _ in 0..11 {
            now = now.saturating_add(10_000);
            if let TourTick::Apply(step) = state.tick(now) {
                seen.push(step);
            }
        }
        assert_eq!(seen.len(), 11);
        assert_eq!(seen.last(), Some(&TourStep::WelcomeChat));
        assert!(seen.contains(&TourStep::OpenNewsfeed));
        assert!(seen.contains(&TourStep::ToggleNewsfeedExpanded));
        assert!(seen.contains(&TourStep::OpenPinnedMessages));
        assert!(seen.contains(&TourStep::ToggleLayoutLook));
        assert!(seen.contains(&TourStep::ToggleTheme));
    }

    #[test]
    fn set_reduced_motion_transitions_preserve_user_pause() {
        let mut state = DemoTourState::start(1_000, false);
        state.set_reduced_motion(true, 2_000);
        assert_eq!(state, DemoTourState::PausedReducedMotion);
        state.set_reduced_motion(false, 3_000);
        assert_eq!(
            state,
            DemoTourState::Auto {
                step: TourStep::WelcomeChat,
                next_at_ms: 3_000 + TourStep::WelcomeChat.dwell_ms(),
            }
        );

        // If the user explicitly paused, turning reduced motion off must keep PausedByUser.
        state.pause_by_user();
        state.set_reduced_motion(false, 4_000);
        assert_eq!(
            state,
            DemoTourState::PausedByUser {
                resume_step: TourStep::WelcomeChat,
            }
        );

        // If the user is actively interacting, turning reduced motion off must keep UserActive.
        let mut active = DemoTourState::start(0, false);
        active.on_user_input(500);
        active.set_reduced_motion(false, 600);
        assert_eq!(
            active,
            DemoTourState::UserActive {
                resume_step: TourStep::WelcomeChat,
                last_input_at_ms: 500,
            }
        );
    }

    #[test]
    fn user_handover_pauses_immediately_from_any_step_and_resumes_in_order() {
        let mut state = DemoTourState::start(0, false);
        let mut now = 0u64;
        let mut step = TourStep::WelcomeChat;
        for expected_next in [
            TourStep::ScrollHistory,
            TourStep::SwitchChatSecond,
            TourStep::TypeReply,
            TourStep::SubmitReply,
            TourStep::OpenPinnedMessages,
            TourStep::ClosePinnedMessages,
            TourStep::OpenNewsfeed,
            TourStep::ToggleNewsfeedExpanded,
            TourStep::ToggleLayoutLook,
            TourStep::ToggleTheme,
            TourStep::WelcomeChat,
        ] {
            let input_at = now + 200;
            state.on_user_input(input_at);
            assert!(!state.is_auto());
            assert_eq!(
                state,
                DemoTourState::UserActive {
                    resume_step: step,
                    last_input_at_ms: input_at,
                }
            );
            assert_eq!(state.tick(input_at + IDLE_RESUME_MS - 1), TourTick::Idle);
            now = input_at + IDLE_RESUME_MS;
            assert_eq!(state.tick(now), TourTick::Apply(expected_next));
            assert!(state.is_auto());
            step = expected_next;
        }
    }

    #[test]
    fn explicit_resume_steps_out_of_reduced_motion_only_after_preference_change() {
        let mut state = DemoTourState::start(0, true);
        state.pause_by_user();
        assert_eq!(state, DemoTourState::PausedReducedMotion);
        state.set_reduced_motion(false, 2_000);
        assert!(state.is_auto());
        state.set_reduced_motion(true, 2_500);
        assert_eq!(state, DemoTourState::PausedReducedMotion);
    }
}
