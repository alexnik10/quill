//! A style file as text: `name: value;` pairs under a short head. This
//! reads what is written; which names exist and which values fit is
//! `resolve.rs`.
//!
//! The text comes from strangers: nothing here can panic, run anything or
//! name a path, and every size has a limit.

use super::notes::{Note, NoteKind, Wants};
use crate::layout_style::LayoutStyle;
use crate::name_value::{PairError, Rules, Uncommented};

/// The largest file read, in bytes.
pub const FILE_LIMIT: usize = 256 * 1024;
/// The most entries read, those of the head included.
pub const ENTRY_LIMIT: usize = 4000;
/// The longest name of an entry.
pub const NAME_LIMIT: usize = 64;
/// The `format:` this build reads.
pub const FORMAT: u32 = 1;
/// Ends an entry's name when the value is for one situation only:
/// `chat_row.height@compact`.
pub const QUALIFIER_MARK: char = '@';

const RULES: Rules = Rules {
    name_byte: |byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'@'),
    quotes: true,
};

/// Why a file is not used at all. The style before it stays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It could not be opened or read; the reason is the system's.
    Unreadable(String),
    Gone,
    /// A folder, a pipe or a device.
    NotAFile,
    /// Import takes no links.
    Link,
    TooLarge,
    TooManyEntries,
    NotText,
    NoFormat,
    NewerFormat,
    Syntax {
        line: u32,
        slip: Slip,
    },
}

/// What is wrong with a line that cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slip {
    NoName,
    NoColon { name: String },
    NoValue { name: String },
    NoEnd { name: String },
    OpenComment,
}

/// A value as written, before anyone knows which kind is wanted.
#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    Number(f32),
    /// Two or three values in a row, as a text style has.
    Few(Vec<Part>),
    Numbers(f32, f32, f32, f32),
    /// A choice, `auto` or, with a dot in it, another token's name.
    Word(String),
    Quoted(String),
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Number(f32),
    Word(String),
}

impl Part {
    fn read(text: &str) -> Option<Self> {
        if let Some(number) = number(text) {
            return Some(Self::Number(number));
        }
        text.bytes()
            .all(RULES.name_byte)
            .then(|| Self::Word(text.to_string()))
    }
}

/// Digits with at most one point and a leading minus. `parse` alone would
/// also take `inf`, `nan` and `1e5`.
fn number(text: &str) -> Option<f32> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let plain = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && digits.bytes().any(|b| b.is_ascii_digit());
    if !plain {
        return None;
    }
    let value: f32 = text.parse().ok()?;
    // Very many digits read as infinite; the limits bring it back.
    Some(value.clamp(f32::MIN, f32::MAX))
}

/// A text style as written: only the size has to be there.
pub(super) struct TextParts {
    pub size: f32,
    pub line_height: LinePart,
    pub weight: Option<f32>,
}

pub(super) enum LinePart {
    Absent,
    Auto,
    Pixels(f32),
}

impl Raw {
    fn read(text: &str) -> Self {
        if let Some(rest) = text.strip_prefix('"') {
            return unquoted(rest).map_or(Self::Other, Self::Quoted);
        }
        // One more than any kind takes tells "too many" apart.
        let parts: Option<Vec<Part>> = text
            .split_ascii_whitespace()
            .take(5)
            .map(Part::read)
            .collect();
        match parts.as_deref() {
            Some([Part::Number(number)]) => Self::Number(*number),
            Some([Part::Word(word)]) => Self::Word(word.clone()),
            Some(
                [
                    Part::Number(a),
                    Part::Number(b),
                    Part::Number(c),
                    Part::Number(d),
                ],
            ) => Self::Numbers(*a, *b, *c, *d),
            Some(parts @ ([_, _] | [_, _, _])) => Self::Few(parts.to_vec()),
            _ => Self::Other,
        }
    }

    /// The parts of a text style.
    pub(super) fn text_parts(&self, auto: &str) -> Option<TextParts> {
        let line = |part: &Part| match part {
            Part::Number(line) => Some(LinePart::Pixels(*line)),
            Part::Word(word) if word == auto => Some(LinePart::Auto),
            Part::Word(_) => None,
        };
        let parts = |size: &f32, line_height, weight| TextParts {
            size: *size,
            line_height,
            weight,
        };
        match self {
            Self::Number(size) => Some(parts(size, LinePart::Absent, None)),
            Self::Few(few) => match few.as_slice() {
                [Part::Number(size), height] => Some(parts(size, line(height)?, None)),
                [Part::Number(size), height, Part::Number(weight)] => {
                    Some(parts(size, line(height)?, Some(*weight)))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The name of another token, when that is what the value is. Every
    /// token's name has a dot in it and no choice has one.
    pub(super) fn reference(&self) -> Option<&str> {
        match self {
            Self::Word(word)
                if word.contains('.') && word.starts_with(|c: char| c.is_ascii_alphabetic()) =>
            {
                Some(word)
            }
            _ => None,
        }
    }
}

/// The text between quotes; `rest` begins after the first one.
fn unquoted(rest: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = rest.chars();
    loop {
        match chars.next()? {
            '"' => break,
            '\\' => out.push(chars.next().filter(|c| matches!(c, '"' | '\\'))?),
            c if c.is_control() => return None,
            c => out.push(c),
        }
    }
    chars.as_str().is_empty().then_some(out)
}

/// `text` in quotes, as [`unquoted`] reads it back.
pub(super) fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars().filter(|c| !c.is_control()) {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub line: u32,
    pub name: String,
    /// What follows [`QUALIFIER_MARK`].
    pub qualifier: Option<String>,
    pub value: Raw,
}

/// A style file as written.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleFile {
    /// Safe to show and as a file name.
    pub name: Option<String>,
    pub author: Option<String>,
    pub base: LayoutStyle,
    pub entries: Vec<Entry>,
    pub(super) notes: Vec<Note>,
}

fn syntax(error: PairError) -> Refused {
    let (line, slip) = match error {
        PairError::NoName { line } => (line, Slip::NoName),
        PairError::NoColon { line, name } => (line, Slip::NoColon { name }),
        PairError::NoValue { line, name } => (line, Slip::NoValue { name }),
        PairError::NoEnd { line, name } => (line, Slip::NoEnd { name }),
    };
    Refused::Syntax { line, slip }
}

/// Whether a value ran on into the next entry because its `;` is missing.
fn ran_on(value: &str) -> bool {
    match value.strip_prefix('"') {
        None => value.contains(':'),
        // Quoted text ends on its own line.
        Some(quoted) => match after_quote(quoted) {
            Some(rest) => rest.contains(':'),
            None => true,
        },
    }
}

/// What follows the closing quote; `quoted` begins after the first one.
fn after_quote(quoted: &str) -> Option<&str> {
    let mut chars = quoted.chars();
    loop {
        match chars.next()? {
            '"' => return Some(chars.as_str()),
            '\\' => {
                chars.next()?;
            }
            '\n' => return None,
            _ => {}
        }
    }
}

impl StyleFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, Refused> {
        if bytes.len() > FILE_LIMIT {
            return Err(Refused::TooLarge);
        }
        // Windows editors may put a byte order mark in front.
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        if std::str::from_utf8(bytes).is_err() || bytes.contains(&0) {
            return Err(Refused::NotText);
        }
        let text = Uncommented::new(bytes, RULES);
        let mut pairs = text.pairs(RULES).map(|pair| {
            let pair = pair.map_err(syntax)?;
            let read = |bytes| std::str::from_utf8(bytes).map_err(|_| Refused::NotText);
            let (name, value) = (read(pair.name)?, read(pair.value)?);
            if ran_on(value) {
                return Err(syntax(PairError::NoEnd {
                    line: pair.line,
                    name: name.to_string(),
                }));
            }
            Ok((pair.line, name, value))
        });
        // The format first: a newer one may be written in a way this build
        // would call broken.
        match pairs.next() {
            Some(Ok((_, "format", value))) => match value.parse::<u32>() {
                Ok(FORMAT) => {}
                Ok(newer) if newer > FORMAT => return Err(Refused::NewerFormat),
                _ => return Err(Refused::NoFormat),
            },
            _ => return Err(Refused::NoFormat),
        }
        let mut file = Self {
            name: None,
            author: None,
            base: LayoutStyle::Classic,
            entries: Vec::new(),
            notes: Vec::new(),
        };
        // The head counts too: each line of it can leave a note.
        for (read, pair) in (1..).zip(pairs) {
            let (line, name, value) = pair?;
            if read >= ENTRY_LIMIT {
                return Err(Refused::TooManyEntries);
            }
            file.take(line, name, Raw::read(value));
        }
        if let Some(line) = text.open_comment {
            return Err(Refused::Syntax {
                line,
                slip: Slip::OpenComment,
            });
        }
        Ok(file)
    }

    fn take(&mut self, line: u32, name: &str, value: Raw) {
        let shown = |text: &str| Some(super::store::tidy_name(text));
        let wants = match (name, &value) {
            ("name", Raw::Quoted(text)) => {
                self.name = shown(text);
                return;
            }
            ("author", Raw::Quoted(text)) => {
                self.author = shown(text);
                return;
            }
            ("base", Raw::Word(word)) if let Some(base) = LayoutStyle::parse(word) => {
                self.base = base;
                return;
            }
            ("name" | "author", _) => Wants::Quoted,
            ("base", _) => Wants::Base,
            _ => {
                let (name, qualifier) = match name.split_once(QUALIFIER_MARK) {
                    Some((name, qualifier)) => (name, Some(qualifier.to_string())),
                    None => (name, None),
                };
                self.entries.push(Entry {
                    line,
                    name: name.to_string(),
                    qualifier,
                    value,
                });
                return;
            }
        };
        self.notes.push(Note {
            line: Some(line),
            name: name.to_string(),
            kind: NoteKind::WrongKind { wants },
        });
    }
}
