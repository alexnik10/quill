//! What a person who wrote a style file should know about it. A note never
//! stops the file from being used.

use super::value::Kind;
use crate::lang::Key;

/// The most notes shown for one file; the rest are counted.
pub const NOTES_SHOWN: usize = 50;

/// What an entry takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wants {
    Kind(Kind),
    /// Text in quotes, as the name in the head.
    Quoted,
    /// The name of a layout.
    Base,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    /// Perhaps from a newer Quill: ignored, the file keeps it.
    UnknownName,
    UnknownQualifier {
        qualifier: String,
    },
    WrongKind {
        wants: Wants,
    },
    OutsideLimits {
        used: String,
        wants: Wants,
    },
    /// References that lead back to where they began.
    Circle,
    TooManySteps,
    SetTwice,
    Renamed {
        to: &'static str,
    },
    /// Once a token, no longer drawn.
    Removed,
    /// The value belongs to the frame of the other base.
    OnlyForBase {
        base: &'static str,
    },
    /// Changed so that something fits in it.
    Adjusted {
        used: String,
        why: Key,
    },
    FontNotInstalled {
        font: String,
    },
}

/// One thing about a file, with the line it is about.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Note {
    pub line: Option<u32>,
    pub name: String,
    pub kind: NoteKind,
}

/// The notes one per line, at most [`NOTES_SHOWN`].
pub fn listed(notes: &[Note]) -> String {
    let mut out = String::new();
    for note in notes.iter().take(NOTES_SHOWN) {
        out.push_str(&format!("\n  {note}"));
    }
    if let Some(more) = notes
        .len()
        .checked_sub(NOTES_SHOWN)
        .filter(|more| *more > 0)
    {
        out.push_str(&format!("\n  and {more} more"));
    }
    out
}
