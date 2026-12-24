//! Which marker characters of an edit's field were already in the message as
//! text. The field is followed change by change, so a marker stays text
//! whatever changes around it, and one the user typed or pasted does not.
//!
//! Only the marker characters are kept track of, as one flag each in the
//! order they stand in the text.

/// The characters a marker starts with.
pub(super) const MARKERS: [char; 7] = ['*', '_', '~', '|', '`', '[', '>'];

/// States remembered from before a marker came or went, so that an undo
/// brings the flags back with the text.
const PAST: usize = 32;
/// Above this many pairs of markers the alignment takes the first that fits.
const ALIGN_CELLS: usize = 1_000_000;
/// Characters compared on each side to tell two equal markers apart.
const CONTEXT: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    text: String,
    /// One per marker character of `text`: it was in the message.
    old: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageMarks {
    /// The message's own text, kept for good.
    original: String,
    now: State,
    past: std::collections::VecDeque<State>,
}

/// Each marker character of `text` with its byte offset.
fn markers(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    text.char_indices().filter(|(_, ch)| MARKERS.contains(ch))
}

impl MessageMarks {
    /// The field as the message filled it.
    pub fn new(text: &str) -> Self {
        Self {
            original: text.to_string(),
            now: State {
                text: text.to_string(),
                old: vec![true; markers(text).count()],
            },
            past: Default::default(),
        }
    }

    /// The field now reads `text`, with the cursor at byte `cursor`.
    pub fn follow(&mut self, text: &str, cursor: usize) {
        if self.now.text == text {
            return;
        }
        let next = State {
            text: text.to_string(),
            old: self.flags(text, cursor),
        };
        let moved = !same_markers(&self.now.text, text);
        let last = std::mem::replace(&mut self.now, next);
        // Typing around the markers would push the states that matter out.
        if !moved {
            return;
        }
        self.past.push_back(last);
        if self.past.len() > PAST {
            self.past.pop_front();
        }
    }

    /// The flags `text` would have, without following it.
    pub fn flags(&self, text: &str, cursor: usize) -> Vec<bool> {
        let before = &self.now;
        if before.text == text {
            return before.old.clone();
        }
        // The message as it was: however the field got back to it, every
        // marker is its own.
        if text == self.original {
            return vec![true; markers(text).count()];
        }
        // Several characters back at once, to a state the field had: an undo.
        let grew_by_one = text.chars().count() == before.text.chars().count() + 1;
        if !grew_by_one && let Some(state) = self.past.iter().rev().find(|s| s.text == text) {
            return state.old.clone();
        }
        // The same markers in the same order: nobody added or removed one.
        if same_markers(&before.text, text) {
            return before.old.clone();
        }
        // An undo to a text that was not remembered: one step of the field
        // holds several edits, and only the states a marker moved from are
        // kept.
        if !grew_by_one
            && let Some(state) = self.past.iter().rev().find(|state| {
                same_markers(&state.text, text) && markers_outside_change(&state.text, text)
            })
        {
            return state.old.clone();
        }
        one_edit(before, text, cursor).unwrap_or_else(|| aligned(before, text))
    }
}

fn same_markers(a: &str, b: &str) -> bool {
    markers(a).map(|m| m.1).eq(markers(b).map(|m| m.1))
}

/// Whether every marker stands in what `a` and `b` share at their start and
/// end, so none sits in the stretch where they differ. A marker pasted
/// somewhere else than one was removed from does sit there.
fn markers_outside_change(a: &str, b: &str) -> bool {
    let shared = |x: &mut dyn Iterator<Item = char>, y: &mut dyn Iterator<Item = char>| {
        x.zip(y)
            .take_while(|(x, y)| x == y)
            .map(|(x, _)| x.len_utf8())
            .sum::<usize>()
    };
    let shorter = a.len().min(b.len());
    let head = shared(&mut a.chars(), &mut b.chars());
    let tail = shared(&mut a.chars().rev(), &mut b.chars().rev()).min(shorter - head);
    let differing = |text: &str| {
        text.get(head..text.len() - tail)
            .is_none_or(|middle| markers(middle).next().is_some())
    };
    !differing(a) && !differing(b)
}

/// The flags after text was only inserted or only deleted at `cursor`: typing,
/// pasting, deleting. Anything else is aligned marker by marker.
fn one_edit(before: &State, text: &str, cursor: usize) -> Option<Vec<bool>> {
    let tail = text.get(cursor..)?;
    if !before.text.ends_with(tail) {
        return None;
    }
    let head: usize = before
        .text
        .chars()
        .zip(text.get(..cursor)?.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let head = head.min(before.text.len() - tail.len());
    let resumed = before.text.len() - tail.len();
    if resumed != head && cursor != head {
        return None;
    }
    let count = |part: Option<&str>| part.map_or(0, |part| markers(part).count());
    let kept_head = count(before.text.get(..head));
    let added = count(text.get(head..cursor));
    let skipped = count(before.text.get(..resumed));
    Some(
        before
            .old
            .iter()
            .copied()
            .take(kept_head)
            .chain(std::iter::repeat_n(false, added))
            .chain(before.old.iter().copied().skip(skipped))
            .collect(),
    )
}

/// The flags when the field changed in several places at once: the longest
/// run of markers both texts share, equal ones told apart by what stands
/// around them.
fn aligned(before: &State, text: &str) -> Vec<bool> {
    let old: Vec<_> = markers(&before.text).collect();
    let new: Vec<_> = markers(text).collect();
    let mut flags = vec![false; new.len()];
    let width = new.len() + 1;
    let cells = (old.len() + 1).saturating_mul(width);
    if cells > ALIGN_CELLS {
        // Too many to weigh: every old marker goes to the first that fits.
        let mut old = old.iter().zip(&before.old).peekable();
        for ((_, ch), flag) in new.iter().zip(flags.iter_mut()) {
            if let Some(((_, _), kept)) = old.next_if(|((_, was), _)| was == ch) {
                *flag = *kept;
            }
        }
        return flags;
    }
    // Enough for the number of matches to count before what stands around.
    let each = (2 * CONTEXT * old.len().min(new.len()) + 1) as u64;
    let around = |at: usize, other: usize| -> u64 {
        let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
            a.take(CONTEXT).zip(b).take_while(|(a, b)| a == b).count() as u64
        };
        let (Some((a, b)), Some((c, d))) = (
            before.text.split_at_checked(at),
            text.split_at_checked(other),
        ) else {
            return 0;
        };
        same(&mut a.chars().rev(), &mut c.chars().rev())
            + same(&mut b.chars().skip(1), &mut d.chars().skip(1))
    };
    // `best[i][j]`: the best score of `old[i..]` against `new[j..]`.
    let mut best = vec![0u64; cells];
    let mut takes = vec![false; cells];
    let get = |best: &[u64], i: usize, j: usize| best.get(i * width + j).copied().unwrap_or(0);
    for (i, &(at, ch)) in old.iter().enumerate().rev() {
        for (j, &(other, found)) in new.iter().enumerate().rev() {
            let skip = get(&best, i + 1, j).max(get(&best, i, j + 1));
            let take = (ch == found).then(|| get(&best, i + 1, j + 1) + each + around(at, other));
            let index = i * width + j;
            if let (Some(cell), Some(taken)) = (best.get_mut(index), takes.get_mut(index)) {
                *taken = take.is_some_and(|take| take >= skip);
                *cell = take.map_or(skip, |take| take.max(skip));
            }
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if takes.get(i * width + j).copied().unwrap_or(false) {
            if let (Some(flag), Some(kept)) = (flags.get_mut(j), before.old.get(i)) {
                *flag = *kept;
            }
            (i, j) = (i + 1, j + 1);
        } else if get(&best, i + 1, j) >= get(&best, i, j + 1) {
            i += 1;
        } else {
            j += 1;
        }
    }
    flags
}

#[cfg(test)]
#[path = "edit_marks_tests.rs"]
mod tests;
