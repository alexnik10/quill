//! The chat-list search field's motion. Its focus border and ring fade in
//! and out (tdesktop `InputField::_a_focused`, `st::dialogsFilter`'s
//! 150 ms `duration`, `lib_ui/ui/widgets/fields/input_field.cpp:3364`),
//! and as search opens the close button beside it fades in while it slides
//! the field narrower (tdesktop `_cancelSearch->toggle(shown,
//! anim::type::normal)`, `st::dialogsCancelSearch.duration` 150 ms,
//! `dialogs/dialogs_widget.cpp:3976`), the folder strip above folds away
//! and the results fade in. Both glide on the frame clock.
#![deny(clippy::indexing_slicing)]

use crate::ui::motion::{Glide, ease_out_cubic};
use gpui_kit::Pixels;
use quill::clock::Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// `st::dialogsFilter.duration` and `st::dialogsCancelSearch.duration`.
const DURATION: Duration = Duration::from_millis(150);

/// Where the field's two glides stand. Each starts settled where it is
/// first drawn, so a window opens without motion.
#[derive(Default)]
pub(in crate::ui) struct FieldMotion {
    focus: Cell<Option<Glide>>,
    open: Cell<Option<Glide>>,
    /// The folder strip's height when last drawn in full, which it folds
    /// from and unfolds to.
    pub(in crate::ui) strip_height: Rc<Cell<Option<Pixels>>>,
}

/// How far each part shows (`0..=1`), and whether either still moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui) struct FieldFrame {
    pub(in crate::ui) focus: f32,
    /// How far search is open: the close button shows, the folder strip
    /// is folded away and the results show.
    pub(in crate::ui) open: f32,
    pub(in crate::ui) moving: bool,
}

impl FieldMotion {
    /// Head for `focused` and `open` from wherever the glides are;
    /// they snap when `animate` is false.
    pub(in crate::ui) fn frame(
        &self,
        focused: bool,
        open: bool,
        animate: bool,
        now: Instant,
    ) -> FieldFrame {
        let (focus, focus_moving) = follow(&self.focus, focused, animate, now);
        let (open, open_moving) = follow(&self.open, open, animate, now);
        FieldFrame {
            focus,
            open,
            moving: focus_moving || open_moving,
        }
    }
}

fn follow(cell: &Cell<Option<Glide>>, on: bool, animate: bool, now: Instant) -> (f32, bool) {
    let to = if on { 1. } else { 0. };
    let mut glide = cell
        .get()
        .unwrap_or_else(|| Glide::settled(to, now, ease_out_cubic));
    glide.go(to, DURATION, animate, now);
    cell.set(Some(glide));
    (glide.value(now), glide.animating(now))
}

#[cfg(test)]
mod tests {
    use super::FieldMotion;
    use crate::ui::motion::ease_out_cubic;
    use quill::clock::Instant;
    use std::time::Duration;

    #[test]
    fn the_first_frame_shows_the_state_without_motion() {
        let motion = FieldMotion::default();
        let frame = motion.frame(true, false, true, Instant::now());
        assert_eq!((frame.focus, frame.open, frame.moving), (1., 0., false));
    }

    #[test]
    fn focus_fades_in_over_150_ms_and_reverses_from_where_it_is() {
        let motion = FieldMotion::default();
        let start = Instant::now();
        motion.frame(false, false, true, start);
        let half = motion.frame(true, true, true, start);
        assert_eq!((half.focus, half.moving), (0., true));
        let mid = motion.frame(true, true, true, start + Duration::from_millis(75));
        let expected_mid = ease_out_cubic(0.5);
        assert!((mid.focus - expected_mid).abs() < 0.01 && (mid.open - expected_mid).abs() < 0.01);
        // Blurred halfway: reverses continuously from current eased value.
        let back = motion.frame(false, false, true, start + Duration::from_millis(75));
        assert!((back.focus - expected_mid).abs() < 0.01);
        let done = motion.frame(false, false, true, start + Duration::from_millis(250));
        assert_eq!((done.focus, done.open, done.moving), (0., 0., false));
    }

    #[test]
    fn without_animation_it_snaps() {
        let motion = FieldMotion::default();
        let now = Instant::now();
        motion.frame(false, false, false, now);
        let frame = motion.frame(true, true, false, now);
        assert_eq!((frame.focus, frame.open, frame.moving), (1., 1., false));
    }
}
