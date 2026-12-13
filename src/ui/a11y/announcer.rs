//! Per-window screen-reader live-region announcer.
//!
//! Each native window (`FrameUi::announcer` for the main window, swapped per
//! chat window via `WindowSlot::announcer`) keeps two pre-mounted, visually
//! hidden `LiveRegion` nodes (`LIVE_POLITE_ID` and `LIVE_ASSERTIVE_ID`).
//! Pre-mounting guarantees platform adapters (VoiceOver, NVDA/UIA, Orca/AT-SPI)
//! observe property mutations on stable nodes without missing the first
//! announcement, and alternating a zero-width space suffix lets identical
//! consecutive phrases (e.g. copying two messages in a row) announce each time.
//!
//! Security boundary: transitioning between [`AnnouncerScope::Unlocked`] and
//! [`AnnouncerScope::Locked`] clears both channels so unlocked status text
//! never leaks into the lock screen's AccessKit tree, and lock-screen errors
//! never linger after unlock.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::status_note::{NoteKind, StatusNote};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::*;

/// Stable AccessKit `author_id` for the pre-mounted polite live channel.
pub(in crate::ui) const LIVE_POLITE_ID: &str = "quill-a11y-live-polite";
/// Stable AccessKit `author_id` for the pre-mounted assertive live channel.
pub(in crate::ui) const LIVE_ASSERTIVE_ID: &str = "quill-a11y-live-assertive";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum AnnouncerScope {
    #[default]
    Unlocked,
    Locked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RepeatParity {
    #[default]
    Even,
    Odd,
}

impl RepeatParity {
    fn flip(self) -> Self {
        match self {
            Self::Even => Self::Odd,
            Self::Odd => Self::Even,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum ChannelState {
    #[default]
    Silent,
    Spoken {
        text: SharedString,
        parity: RepeatParity,
    },
}

impl ChannelState {
    fn wire_text(&self) -> SharedString {
        match self {
            Self::Silent => SharedString::default(),
            Self::Spoken {
                text,
                parity: RepeatParity::Even,
            } => text.clone(),
            Self::Spoken {
                text,
                parity: RepeatParity::Odd,
            } => SharedString::from(format!("{text}\u{200B}")),
        }
    }
}

/// Live-region channel pairing the pending frame's state with the state last
/// emitted to AccessKit so repeat parity flips at most once per rendered frame.
#[derive(Clone, Debug, Default)]
struct Channel {
    current: ChannelState,
    rendered: ChannelState,
}

impl Channel {
    fn speak(&mut self, text: impl Into<SharedString>) {
        let text: SharedString = text.into();
        if text.trim().is_empty() {
            return;
        }
        let parity = match &self.rendered {
            ChannelState::Spoken {
                text: rendered_text,
                parity: rendered_parity,
            } if *rendered_text == text => rendered_parity.flip(),
            _ => RepeatParity::Even,
        };
        self.current = ChannelState::Spoken { text, parity };
    }

    fn clear(&mut self) {
        self.current = ChannelState::Silent;
    }

    fn wire_text(&self) -> SharedString {
        self.current.wire_text()
    }

    fn commit_render(&mut self) {
        self.rendered = self.current.clone();
    }
}

/// Window-scoped polite and assertive screen-reader live-region state.
#[derive(Clone, Debug, Default)]
pub(in crate::ui) struct A11yAnnouncer {
    scope: AnnouncerScope,
    polite: Channel,
    assertive: Channel,
}

impl A11yAnnouncer {
    /// Enter the lock-screen scope. On `Unlocked -> Locked`, clears both
    /// channels so pre-lock text never enters the locked AccessKit tree;
    /// repeated calls while already locked preserve lock-screen messages.
    pub(in crate::ui) fn enter_locked(&mut self) {
        if self.scope != AnnouncerScope::Locked {
            self.scope = AnnouncerScope::Locked;
            self.clear();
        }
    }

    /// Enter the unlocked scope. On `Locked -> Unlocked`, clears both
    /// channels so lock-screen errors do not linger after unlock.
    pub(in crate::ui) fn enter_unlocked(&mut self) {
        if self.scope != AnnouncerScope::Unlocked {
            self.scope = AnnouncerScope::Unlocked;
            self.clear();
        }
    }

    /// Announce a polite status update without interrupting current speech.
    pub(in crate::ui) fn announce_polite(&mut self, text: impl Into<SharedString>) {
        self.polite.speak(text);
    }

    /// Announce an urgent update (e.g. error), interrupting current speech.
    pub(in crate::ui) fn announce_assertive(&mut self, text: impl Into<SharedString>) {
        self.assertive.speak(text);
    }

    /// Route a [`StatusNote`] to the matching live channel (`Info` -> polite,
    /// `Error` -> assertive, `Silent` -> no-op).
    pub(in crate::ui) fn announce_status_note(&mut self, note: &StatusNote) {
        match note.kind() {
            NoteKind::Info => self.announce_polite(note.text().to_string()),
            NoteKind::Error => self.announce_assertive(note.text().to_string()),
            NoteKind::Silent => {}
        }
    }

    /// Silence both live channels.
    pub(in crate::ui) fn clear(&mut self) {
        self.polite.clear();
        self.assertive.clear();
    }

    /// Current wire text emitted on the polite live-region node.
    pub(in crate::ui) fn polite_wire_text(&self) -> SharedString {
        self.polite.wire_text()
    }

    /// Current wire text emitted on the assertive live-region node.
    pub(in crate::ui) fn assertive_wire_text(&self) -> SharedString {
        self.assertive.wire_text()
    }

    /// Render the visually hidden, always-mounted polite and assertive
    /// `LiveRegion` nodes for the current window and commit their rendered
    /// parity so subsequent frames detect identical repeats.
    pub(in crate::ui) fn render(&mut self) -> AnyElement {
        self.polite.commit_render();
        self.assertive.commit_render();
        div()
            .absolute()
            .size_0()
            .overflow_hidden()
            .child(
                LiveRegion::new(LIVE_POLITE_ID, self.polite_wire_text())
                    .accessibility_id(LIVE_POLITE_ID),
            )
            .child(
                LiveRegion::new(LIVE_ASSERTIVE_ID, self.assertive_wire_text())
                    .accessibility_id(LIVE_ASSERTIVE_ID)
                    .assertive(),
            )
            .into_any_element()
    }
}

impl QuillApp {
    /// Post a polite screen-reader announcement on the active window's live channel.
    #[allow(dead_code)]
    pub(in crate::ui) fn announce_polite(
        &mut self,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.frame.announcer.announce_polite(text);
        cx.notify();
    }

    /// Post an assertive screen-reader announcement on the active window's live channel.
    #[allow(dead_code)]
    pub(in crate::ui) fn announce_assertive(
        &mut self,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.frame.announcer.announce_assertive(text);
        cx.notify();
    }

    /// Drain queued status notes targeting the active window scope into its
    /// [`A11yAnnouncer`].
    pub(in crate::ui) fn drain_window_a11y_notes(&mut self) {
        let scope = self.windows.scope;
        let notes = self.connection.toasts.drain_a11y_notes(scope);
        for note in notes {
            self.frame.announcer.announce_status_note(&note);
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::A11yAnnouncer;
    use crate::ui::status_note::StatusNote;

    #[test]
    fn repeat_announcement_flips_wire_text_and_lock_transitions_clear_channels() {
        let mut announcer = A11yAnnouncer::default();
        assert_eq!(announcer.polite_wire_text().as_ref(), "");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");

        // First rendered announcement emits plain text.
        announcer.announce_polite("Copied");
        assert_eq!(announcer.polite_wire_text().as_ref(), "Copied");
        let _ = announcer.render();

        // Calling the same announcement multiple times before the next render
        // flips parity once relative to the last rendered wire text (never
        // Even -> Odd -> Even back to a no-op).
        announcer.announce_polite("Copied");
        announcer.announce_polite("Copied");
        assert_eq!(announcer.polite_wire_text().as_ref(), "Copied\u{200B}");
        // Even an interleaved distinct message followed by the same text before
        // render still differs from the last rendered wire text.
        announcer.announce_polite("Pinned");
        announcer.announce_polite("Copied");
        assert_eq!(announcer.polite_wire_text().as_ref(), "Copied\u{200B}");
        let _ = announcer.render();

        // Across-frame third identical repeat flips back; distinct text resets parity.
        announcer.announce_polite("Copied");
        assert_eq!(announcer.polite_wire_text().as_ref(), "Copied");
        let _ = announcer.render();

        announcer.announce_polite("Pinned");
        assert_eq!(announcer.polite_wire_text().as_ref(), "Pinned");
        let _ = announcer.render();

        // Empty or whitespace-only text is ignored without clobbering the channel.
        announcer.announce_polite("");
        announcer.announce_polite("   \t\n");
        assert_eq!(announcer.polite_wire_text().as_ref(), "Pinned");

        // StatusNote routing: Info -> polite, Error -> assertive, Silent -> no-op.
        announcer.announce_status_note(&StatusNote::info("Saved"));
        assert_eq!(announcer.polite_wire_text().as_ref(), "Saved");
        announcer.announce_status_note(&StatusNote::error("Failed"));
        assert_eq!(announcer.assertive_wire_text().as_ref(), "Failed");
        announcer.announce_status_note(&StatusNote::silent("Sending..."));
        assert_eq!(announcer.polite_wire_text().as_ref(), "Saved");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "Failed");
        let _ = announcer.render();

        // Unlocked -> Locked clears both channels (privacy boundary).
        announcer.enter_locked();
        assert_eq!(announcer.polite_wire_text().as_ref(), "");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");
        let _ = announcer.render();

        // Repeated enter_locked while locked preserves lock-screen announcements.
        announcer.announce_assertive("Wrong passcode");
        announcer.enter_locked();
        assert_eq!(announcer.assertive_wire_text().as_ref(), "Wrong passcode");
        let _ = announcer.render();

        // Locked -> Unlocked clears lock-screen text.
        announcer.enter_unlocked();
        assert_eq!(announcer.polite_wire_text().as_ref(), "");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");
        let _ = announcer.render();

        // Repeated enter_unlocked preserves unlocked announcements, and clear() silences both.
        announcer.announce_polite("Reconnected");
        announcer.enter_unlocked();
        assert_eq!(announcer.polite_wire_text().as_ref(), "Reconnected");
        announcer.clear();
        assert_eq!(announcer.polite_wire_text().as_ref(), "");
        assert_eq!(announcer.assertive_wire_text().as_ref(), "");
    }
}
