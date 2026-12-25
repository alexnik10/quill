use super::MessageMarks;
use crate::composer::{FormattedText, apply_typed_markdown};

/// A fixed sequence of numbers (xorshift), so a failure repeats.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }
}

const PIECES: [&str; 16] = [
    "a", "word", " ", "\n", ".", "(", ")", "é", "👍", "*", "**", "__", "~~", "||", "`", "> ",
];
/// The first of them hold no marker.
const PLAIN: usize = 9;

fn some(numbers: &mut Numbers, pieces: usize, most: usize) -> String {
    (0..numbers.below(most))
        .map(|_| PIECES.get(numbers.below(pieces)).copied().unwrap_or("a"))
        .collect()
}

/// Replace a stretch without markers with other text without markers.
/// Returns where the cursor ends up.
fn edit_outside_markers(numbers: &mut Numbers, text: &mut String) -> usize {
    let starts: Vec<usize> = (0..=text.len())
        .filter(|&at| text.is_char_boundary(at))
        .collect();
    let from = starts
        .get(numbers.below(starts.len()))
        .copied()
        .unwrap_or(0);
    let mut to = from;
    let mut left = numbers.below(4);
    for ch in text.get(from..).unwrap_or_default().chars() {
        if left == 0 || super::MARKERS.contains(&ch) {
            break;
        }
        to += ch.len_utf8();
        left -= 1;
    }
    let new = some(numbers, PLAIN, 4);
    text.replace_range(from..to, &new);
    from + new.len()
}

fn unchanged(marks: &MessageMarks, text: &str, cursor: usize, what: &str) {
    let field = FormattedText::new(text, Vec::new());
    let out = apply_typed_markdown(&field, &marks.flags(text, cursor));
    assert_eq!(out, field, "{what}");
}

/// Remove one marker and what stands beside it, if the text holds one.
fn remove_a_marker(numbers: &mut Numbers, text: &mut String) -> Option<usize> {
    let marks: Vec<usize> = super::markers(text).map(|(at, _)| at).collect();
    let at = *marks.get(numbers.below(marks.len()))?;
    text.remove(at);
    Some(at)
}

/// However a message with literal markers is edited around them, with undo
/// and redo, none turns into formatting.
#[test]
fn an_untouched_marker_never_formats() {
    let mut numbers = Numbers(0x9E37_79B9_7F4A_7C15);
    for round in 0..2_000 {
        let original = some(&mut numbers, PIECES.len(), 30);
        let mut followed = MessageMarks::new(&original);
        let at_once = followed.clone();
        let mut undo = vec![original.clone()];
        let mut redo: Vec<String> = Vec::new();
        let mut text = original.clone();
        for _ in 0..numbers.below(12) {
            let step = numbers.below(6);
            let cursor = match (step, undo.len(), redo.pop()) {
                (0, 2.., waiting) => {
                    redo.extend(waiting);
                    redo.extend(undo.pop());
                    text = undo.last().cloned().unwrap_or_default();
                    text.len()
                }
                (1, _, Some(again)) => {
                    text = again;
                    undo.push(text.clone());
                    text.len()
                }
                (_, _, waiting) => {
                    drop(waiting);
                    let cursor = edit_outside_markers(&mut numbers, &mut text);
                    redo.clear();
                    undo.push(text.clone());
                    cursor
                }
            };
            followed.follow(&text, cursor);
        }
        let what = format!("round {round}: {original:?} -> {text:?}");
        unchanged(&followed, &text, text.len(), &what);
        unchanged(&at_once, &text, 0, &what);
        // A marker removed, more typing, and everything undone.
        if let Some(cursor) = remove_a_marker(&mut numbers, &mut text) {
            followed.follow(&text, cursor);
            for _ in 0..numbers.below(40) {
                let cursor = edit_outside_markers(&mut numbers, &mut text);
                followed.follow(&text, cursor);
            }
        }
        followed.follow(&original, original.len());
        unchanged(&followed, &original, original.len(), &what);
    }
}

fn typed(marks: &mut MessageMarks, text: &mut String, at: usize, new: &str) {
    let mut at = at;
    for ch in new.chars() {
        text.insert(at, ch);
        at += ch.len_utf8();
        marks.follow(text, at);
    }
}

#[test]
fn typed_markers_are_new_where_old_ones_are_the_same() {
    let mut marks = MessageMarks::new("**a**");
    let mut text = String::from("**a**");
    typed(&mut marks, &mut text, 0, "**x** ");
    assert_eq!(text, "**x** **a**");
    let new: Vec<bool> = marks.flags(&text, 6);
    assert_eq!(new, [false, false, false, false, true, true, true, true]);
}

#[test]
fn a_marker_removed_and_written_elsewhere_is_new() {
    let mut marks = MessageMarks::new("**a** tail");
    marks.follow("tail", 0);
    let mut text = String::from("tail");
    typed(&mut marks, &mut text, 4, " **b**");
    assert_eq!(marks.flags(&text, text.len()), [false; 4]);
}

#[test]
fn an_undo_brings_the_markers_back_as_they_were() {
    let mut marks = MessageMarks::new("**a** tail");
    marks.follow("tail", 0);
    marks.follow("**a** tail", 6);
    assert_eq!(marks.flags("**a** tail", 6), [true; 4]);
}

/// The review's undo examples: the message's own text is its own again.
#[test]
fn undoing_back_to_the_message_keeps_its_markers() {
    // Select **a**, delete it, type 31 letters, undo.
    let mut marks = MessageMarks::new("say **a** now");
    let mut text = String::from("say  now");
    marks.follow(&text, 4);
    typed(&mut marks, &mut text, 4, "abcdefghijklmnopqrstuvwxyzabcde");
    marks.follow("say  now", 4);
    marks.follow("say **a** now", 9);
    assert_eq!(marks.flags("say **a** now", 9), [true; 4]);
    // Two underscores deleted one at a time, both undone.
    let mut marks = MessageMarks::new("_a_ b");
    marks.follow("a_ b", 0);
    marks.follow("a b", 1);
    marks.follow("a_ b", 2);
    marks.follow("_a_ b", 1);
    assert_eq!(marks.flags("_a_ b", 1), [true; 2]);
}

/// Delete `count` characters at byte `at`, one follow each: backspace before
/// it, or delete after it.
fn run(marks: &mut MessageMarks, text: &mut String, mut at: usize, count: usize, back: bool) {
    for _ in 0..count {
        let ch = if back {
            text.get(..at).and_then(|head| head.chars().next_back())
        } else {
            text.get(at..).and_then(|tail| tail.chars().next())
        };
        let Some(ch) = ch else { return };
        if back {
            at -= ch.len_utf8();
        }
        text.remove(at);
        marks.follow(text, at);
    }
}

/// The review's example: fix a typo, backspace seven characters, undo once.
#[test]
fn an_undo_of_a_run_of_deletes_gives_the_markers_back() {
    let mut marks = MessageMarks::new("sya _a_ now");
    let mut text = String::from("say _a_ now");
    marks.follow(&text, 3);
    let end = text.len();
    run(&mut marks, &mut text, end, 7, true);
    assert_eq!(text, "say ");
    assert_eq!(marks.flags("say _a_ now", end), [true, true]);
}

/// A marker removed and one pasted elsewhere is still the user's.
#[test]
fn a_marker_pasted_after_a_removal_is_not_taken_for_an_undo() {
    let mut marks = MessageMarks::new("**a** tail");
    marks.follow("tail", 0);
    assert_eq!(marks.flags("tail **b**", 10), [false; 4]);
}

/// The field groups adjacent edits: a run of deletes, or several edits, is
/// undone and redone in one step, and every marker is as it was.
#[test]
fn a_grouped_undo_gives_every_marker_back() {
    let mut numbers = Numbers(0x2545_F491_4F6C_DD1D);
    for round in 0..3_000 {
        let original = some(&mut numbers, PIECES.len(), 30);
        let mut marks = MessageMarks::new(&original);
        let mut text = original.clone();
        for _ in 0..numbers.below(4) {
            let cursor = edit_outside_markers(&mut numbers, &mut text);
            marks.follow(&text, cursor);
        }
        let before = text.clone();
        let starts: Vec<usize> = (0..=text.len())
            .filter(|&at| text.is_char_boundary(at))
            .collect();
        let at = starts
            .get(numbers.below(starts.len()))
            .copied()
            .unwrap_or(0);
        let back = numbers.below(2) == 0;
        run(&mut marks, &mut text, at, numbers.below(12) + 1, back);
        let after = text.clone();
        // One character back can't be told from that character typed.
        if before.chars().count() == after.chars().count() + 1 {
            continue;
        }
        let what = format!("round {round}: {original:?}, {before:?} -> {after:?}");
        let kept = marks.flags(&after, at.min(after.len()));
        marks.follow(&before, at);
        assert!(
            marks.flags(&before, at).iter().all(|&old| old),
            "undo, {what}"
        );
        marks.follow(&after, at.min(after.len()));
        assert_eq!(
            marks.flags(&after, at.min(after.len())),
            kept,
            "redo, {what}"
        );
    }
}
