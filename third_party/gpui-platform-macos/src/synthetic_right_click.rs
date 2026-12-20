// Added by the Quill project (2026) to gpui_platform_macos 0.3.0 (Apache-2.0).
// See third_party/gpui-platform-macos/QUILL-CHANGES.md. Standard library only,
// so scripts/test-synthetic-right-click.sh runs its tests on any host.

//! Tracks whether a pressed physical left mouse button was synthesized as a
//! right-click via `Control` on macOS, so its matching release emits a right
//! release even if `Control` is released before the mouse button.

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyntheticRightClick {
    #[default]
    Idle,
    Pressed,
}

impl SyntheticRightClick {
    /// Returns `true` when a left mouse press should be emitted as a right
    /// press (with `control` cleared and `click_count = 1`).
    pub(crate) fn map_left_down(&mut self, control_held: bool) -> bool {
        if control_held {
            *self = Self::Pressed;
            true
        } else {
            *self = Self::Idle;
            false
        }
    }

    /// Returns `true` when a left mouse release should be emitted as a right
    /// release (with `control` cleared and `click_count = 1`).
    pub(crate) fn map_left_up(&mut self, control_held: bool) -> bool {
        let was_pressed = *self == Self::Pressed;
        *self = Self::Idle;
        was_pressed || control_held
    }

    /// Clears any pending press (window deactivation, drag end).
    pub(crate) fn reset(&mut self) {
        *self = Self::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_stays_right_after_control_is_released_first() {
        let mut tracker = SyntheticRightClick::default();
        assert!(tracker.map_left_down(true));
        // Control released before mouse button: still emits Right on release.
        assert!(tracker.map_left_up(false));
        // Subsequent plain left click stays Left.
        assert!(!tracker.map_left_down(false));
        assert!(!tracker.map_left_up(false));
    }

    #[test]
    fn normal_ctrl_click_and_reset_behave_cleanly() {
        let mut tracker = SyntheticRightClick::default();
        assert!(tracker.map_left_down(true));
        assert!(tracker.map_left_up(true));

        assert!(tracker.map_left_down(true));
        tracker.reset();
        assert!(!tracker.map_left_up(false));

        // A lost release followed by a plain press resets cleanly.
        assert!(tracker.map_left_down(true));
        assert!(!tracker.map_left_down(false));
        assert!(!tracker.map_left_up(false));
    }
}
