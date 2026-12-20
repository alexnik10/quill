//! Pure decisions behind the folder tab strip fitting its sidebar: which
//! edges show a fade and when the selected tab must be scrolled into view.
#![deny(clippy::indexing_slicing)]

/// Width of the fade drawn over a clipped edge of the strip.
pub(super) const FADE_WIDTH: f32 = 28.;
/// Scroll distance below which an edge counts as reached.
const EDGE_EPSILON: f32 = 0.5;

/// Fade widths in px on each clipped edge of the strip (`0.` when hidden).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(super) struct FadeEdges {
    pub start: f32,
    pub end: f32,
}

/// `offset` is the scroll offset (zero or negative while scrolled right) and
/// `max_offset` the overflow width (zero when everything fits).
pub(super) fn fade_edges(offset: f32, max_offset: f32) -> FadeEdges {
    if max_offset <= EDGE_EPSILON {
        return FadeEdges::default();
    }
    let scrolled = (-offset).clamp(0., max_offset);
    let remaining = (max_offset - scrolled).max(0.);
    FadeEdges {
        start: if scrolled > EDGE_EPSILON {
            scrolled.min(FADE_WIDTH)
        } else {
            0.
        },
        end: if remaining > EDGE_EPSILON {
            remaining.min(FADE_WIDTH)
        } else {
            0.
        },
    }
}

/// What the last reveal was computed for. The selected tab is scrolled into
/// view only when this changes, so the user's own scrolling is not undone on
/// every render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RevealKey {
    pub selected: usize,
    pub tab_count: usize,
    pub strip_width: i32,
}

pub(super) fn needs_reveal(last: Option<RevealKey>, now: RevealKey) -> bool {
    last != Some(now)
}

#[cfg(test)]
mod tests {
    use super::{FADE_WIDTH, FadeEdges, RevealKey, fade_edges, needs_reveal};

    #[test]
    fn no_fade_when_everything_fits() {
        assert_eq!(fade_edges(0., 0.), FadeEdges::default());
    }

    #[test]
    fn fades_follow_scroll_position_proportionally() {
        assert_eq!(
            fade_edges(0., 120.),
            FadeEdges {
                start: 0.,
                end: FADE_WIDTH,
            }
        );
        assert_eq!(
            fade_edges(-6., 120.),
            FadeEdges {
                start: 6.,
                end: FADE_WIDTH,
            }
        );
        assert_eq!(
            fade_edges(-60., 120.),
            FadeEdges {
                start: FADE_WIDTH,
                end: FADE_WIDTH,
            }
        );
        assert_eq!(
            fade_edges(-120., 120.),
            FadeEdges {
                start: FADE_WIDTH,
                end: 0.,
            }
        );
        // Slight end overflow scales proportionally too, and overscroll is clamped.
        assert_eq!(
            fade_edges(-112., 120.),
            FadeEdges {
                start: FADE_WIDTH,
                end: 8.,
            }
        );
        assert_eq!(fade_edges(-200., 120.).end, 0.);
    }

    #[test]
    fn reveal_only_when_inputs_change() {
        let key = RevealKey {
            selected: 2,
            tab_count: 5,
            strip_width: 240,
        };
        assert!(needs_reveal(None, key));
        assert!(!needs_reveal(Some(key), key));
        assert!(needs_reveal(Some(key), RevealKey { selected: 3, ..key }));
        assert!(needs_reveal(
            Some(key),
            RevealKey {
                strip_width: 300,
                ..key
            }
        ));
    }
}
