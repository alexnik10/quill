//! The sentences about a style file. Settings shows them in the interface
//! language; the log and a written-out file have them in English.

use super::file::{ENTRY_LIMIT, FILE_LIMIT, FORMAT, NAME_LIMIT, Refused, Slip};
use super::notes::{Note, NoteKind, Wants};
use super::value::{AUTO, Kind, Limits, ROUND, WEIGHTS};
use crate::lang::{self, Key, keys};

/// Where the text of a key comes from.
#[derive(Clone, Copy)]
pub(super) enum Words {
    English,
    Current,
}

impl Words {
    fn text(self, key: Key) -> &'static str {
        match self {
            Self::English => lang::english(key),
            Self::Current => lang::tr(key),
        }
    }

    fn with(self, key: Key, tags: &[(&str, &str)]) -> String {
        lang::format::substitute(self.text(key), tags)
    }

    fn range(self, key: Key, limits: Limits, more: &[(&str, &str)]) -> String {
        let (least, most) = (limits.least.to_string(), limits.most.to_string());
        let mut tags = vec![("least", least.as_str()), ("most", most.as_str())];
        tags.extend_from_slice(more);
        self.with(key, &tags)
    }
}

/// Names are cut: a stranger's file may have very long ones.
fn short(name: &str) -> String {
    name.chars().take(NAME_LIMIT).collect()
}

impl Kind {
    pub(super) fn wants(self, words: Words) -> String {
        match self {
            Self::Length(limits) => words.range(keys::Q_STYLE_WANTS_NUMBER, limits, &[]),
            Self::LineHeight(limits) => {
                words.range(keys::Q_STYLE_WANTS_LINE, limits, &[("auto", AUTO)])
            }
            Self::Corner(limits) => words.range(
                keys::Q_STYLE_WANTS_CORNER,
                limits,
                &[("auto", AUTO), ("round", ROUND)],
            ),
            Self::Ratio(limits) => words.range(keys::Q_STYLE_WANTS_FACTOR, limits, &[]),
            Self::Time(limits) => words.range(keys::Q_STYLE_WANTS_TIME, limits, &[]),
            Self::Weight => words.range(keys::Q_STYLE_WANTS_WEIGHT, WEIGHTS, &[]),
            Self::Paddings(limits) => words.range(keys::Q_STYLE_WANTS_PADDINGS, limits, &[]),
            Self::Text { size, line_height } => {
                let number = |number: f32| number.to_string();
                words.range(
                    keys::Q_STYLE_WANTS_TEXT,
                    size,
                    &[
                        ("line_least", &number(line_height.least)),
                        ("line_most", &number(line_height.most)),
                        ("word", AUTO),
                        ("weight_least", &number(WEIGHTS.least)),
                        ("weight_most", &number(WEIGHTS.most)),
                    ],
                )
            }
            Self::Font => words.text(keys::Q_STYLE_WANTS_FONT).to_string(),
            Self::Choice(choices) => words.with(
                keys::Q_STYLE_WANTS_CHOICE,
                &[("words", &choices.join(", "))],
            ),
        }
    }
}

impl Wants {
    fn text(self, words: Words) -> String {
        match self {
            Self::Kind(kind) => kind.wants(words),
            Self::Quoted => words.text(keys::Q_STYLE_WANTS_QUOTED).to_string(),
            Self::Base => words.text(keys::Q_STYLE_WANTS_BASE).to_string(),
        }
    }
}

impl Note {
    /// The note in the interface language, without its line.
    pub fn sentence(&self) -> String {
        self.sentence_in(Words::Current)
    }

    fn sentence_in(&self, words: Words) -> String {
        let name = short(&self.name);
        let name = ("name", name.as_str());
        match &self.kind {
            NoteKind::UnknownName => words.with(keys::Q_STYLE_NOTE_UNKNOWN, &[name]),
            NoteKind::UnknownQualifier { qualifier } => words.with(
                keys::Q_STYLE_NOTE_UNKNOWN_CASE,
                &[name, ("case", &short(qualifier))],
            ),
            NoteKind::WrongKind { wants } => words.with(
                keys::Q_STYLE_NOTE_WRONG_KIND,
                &[name, ("wants", &wants.text(words))],
            ),
            NoteKind::OutsideLimits { used, wants } => words.with(
                keys::Q_STYLE_NOTE_OUTSIDE,
                &[name, ("wants", &wants.text(words)), ("used", used)],
            ),
            NoteKind::Circle => words.with(keys::Q_STYLE_NOTE_CIRCLE, &[name]),
            NoteKind::TooManySteps => words.with(keys::Q_STYLE_NOTE_STEPS, &[name]),
            NoteKind::SetTwice => words.with(keys::Q_STYLE_NOTE_TWICE, &[name]),
            NoteKind::Renamed { to } => words.with(keys::Q_STYLE_NOTE_RENAMED, &[name, ("to", to)]),
            NoteKind::Removed => words.with(keys::Q_STYLE_NOTE_REMOVED, &[name]),
            NoteKind::OnlyForBase { base } => {
                words.with(keys::Q_STYLE_NOTE_ONLY_FOR, &[name, ("base", base)])
            }
            NoteKind::Adjusted { used, why } => words.with(
                keys::Q_STYLE_NOTE_ADJUSTED,
                &[name, ("used", used), ("why", words.text(*why))],
            ),
            NoteKind::FontNotInstalled { font } => {
                words.with(keys::Q_STYLE_NOTE_FONT, &[name, ("font", font)])
            }
        }
    }
}

impl Note {
    /// The note without its line, in English, for the command line.
    pub fn sentence_in_english(&self) -> String {
        self.sentence_in(Words::English)
    }
}

impl std::fmt::Display for Note {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let note = self.sentence_in(Words::English);
        match self.line {
            None => f.write_str(&note),
            Some(line) => f.write_str(&Words::English.with(
                keys::Q_STYLE_LINE,
                &[("line", &line.to_string()), ("note", &note)],
            )),
        }
    }
}

impl Refused {
    /// Why, in the interface language: what follows "is not used:".
    pub fn sentence(&self) -> String {
        self.sentence_in(Words::Current)
    }

    fn sentence_in(&self, words: Words) -> String {
        let limit = |key, limit: usize| words.with(key, &[("limit", &limit.to_string())]);
        match self {
            Self::Gone => words.text(keys::Q_STYLE_REFUSED_GONE).to_string(),
            Self::Unreadable(reason) => {
                words.with(keys::Q_STYLE_REFUSED_UNREADABLE, &[("reason", reason)])
            }
            Self::NotAFile => words.text(keys::Q_STYLE_REFUSED_NOT_A_FILE).to_string(),
            Self::Link => words.text(keys::Q_STYLE_REFUSED_LINK).to_string(),
            Self::TooLarge => limit(keys::Q_STYLE_REFUSED_TOO_LARGE, FILE_LIMIT / 1024),
            Self::TooManyEntries => limit(keys::Q_STYLE_REFUSED_TOO_MANY, ENTRY_LIMIT),
            Self::NotText => words.text(keys::Q_STYLE_REFUSED_NOT_TEXT).to_string(),
            Self::NoFormat => words.with(
                keys::Q_STYLE_REFUSED_NO_FORMAT,
                &[("format", &FORMAT.to_string())],
            ),
            Self::NewerFormat => words.text(keys::Q_STYLE_REFUSED_NEWER).to_string(),
            Self::Syntax { line, slip } => words.with(
                keys::Q_STYLE_REFUSED_LINE,
                &[("line", &line.to_string()), ("slip", &slip.text(words))],
            ),
        }
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.sentence_in(Words::English))
    }
}

impl Slip {
    fn text(&self, words: Words) -> String {
        let after = |key, name: &str| words.with(key, &[("name", &short(name))]);
        match self {
            Self::NoName => words.text(keys::Q_STYLE_SLIP_NO_NAME).to_string(),
            Self::NoColon { name } => after(keys::Q_STYLE_SLIP_NO_COLON, name),
            Self::NoValue { name } => after(keys::Q_STYLE_SLIP_NO_VALUE, name),
            Self::NoEnd { name } => after(keys::Q_STYLE_SLIP_NO_END, name),
            Self::OpenComment => words.text(keys::Q_STYLE_SLIP_COMMENT).to_string(),
        }
    }
}
