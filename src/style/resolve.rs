//! From what a file says to finished values: names looked up, references
//! followed, limits held, Compact mixed in, and the rules between values
//! applied. It runs once when a file is loaded; drawing code reads the
//! result as fields.

use super::file::{Entry, StyleFile};
use super::notes::{Note, NoteKind, Wants};
use super::value::{Kind, SAME, Taken, Value, whole_pixels_up};
use super::{PerSituation, Situation};
use crate::density::Density;
use crate::lang::Key;
use crate::layout_style::LayoutStyle;
use std::collections::{HashMap, HashSet};

/// The most references followed from one token.
const STEPS: usize = 8;

/// A set of finished values described by a table of tokens. The app has one,
/// `Shape`; tests bring their own to cover kinds nothing draws yet.
pub trait Table: Clone + PartialEq + Sized + 'static {
    const TOKENS: &'static [Token<Self>];
    /// Names that were tokens once and no longer change anything.
    const REMOVED: &'static [&'static str];

    /// The base's own values for `at`.
    fn built_in(at: Situation) -> Self;

    /// The lengths that differ from the base's are whole device pixels of a
    /// window drawn at `scale`.
    fn at_scale(&mut self, scale: f32);

    /// Apply the rules between values: the container grows, what is in it
    /// is never cut.
    fn settle(&mut self, changes: &mut Changes<'_>);
}

/// One entry of the table.
pub struct Token<T: 'static> {
    /// `part.element.property`, always with a dot in it.
    pub name: &'static str,
    /// What it was called before.
    pub old_names: &'static [&'static str],
    pub kind: Kind,
    pub help: &'static [&'static str],
    /// The Quill version that first knew it, or `after` the last one that did
    /// not.
    pub since: &'static str,
    /// Set for a value that only one base draws.
    pub only: Option<LayoutStyle>,
    /// Tokens with the same word here are added up to one length, so they are
    /// rounded together or not at all.
    pub sum: Option<&'static str>,
    /// Its `auto` is the smaller one in Compact, where a number without a
    /// value for Compact does not count.
    pub standard_only: bool,
    pub read: fn(&T) -> Value,
    /// Leaves the field alone when the value is of another kind, which the
    /// resolver never hands over.
    pub write: fn(&mut T, Value),
}

/// A case a value can be written for on its own, after `@`. Another one is a
/// variant here and an answer in each method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Qualifier {
    Compact,
}

impl Qualifier {
    pub const ALL: &'static [Self] = &[Self::Compact];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Compact => "compact",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|q| q.name() == name)
    }

    /// Whether `at` is this case.
    fn holds(self, at: Situation) -> bool {
        match self {
            Self::Compact => at.density == Density::Compact,
        }
    }

    /// The value in this case when a file gives only the plain one.
    /// `base` is the base's value in this case, `plain_base` outside it.
    fn when_only_plain(self, kind: Kind, plain: Value, base: &Value, plain_base: &Value) -> Value {
        match self {
            // Compact never makes anything larger. A kind without a size
            // follows the base where the base itself changes.
            // A weight or a corner is no size either.
            Self::Compact => kind.smaller(&plain, base).unwrap_or_else(|| {
                if base == plain_base {
                    plain
                } else {
                    base.clone()
                }
            }),
        }
    }
}

/// What a file wrote for one token.
#[derive(Clone, Default)]
struct Written<'a> {
    plain: Option<&'a Entry>,
    qualified: Vec<(Qualifier, &'a Entry)>,
}

impl<'a> Written<'a> {
    /// The entry that counts in `at`, and the case it was written for.
    fn at(&self, at: Situation) -> Option<(Option<Qualifier>, &'a Entry)> {
        self.qualified
            .iter()
            .rev()
            .find(|(qualifier, _)| qualifier.holds(at))
            .map(|(qualifier, entry)| (Some(*qualifier), *entry))
            .or_else(|| Some((None, self.plain?)))
    }

    /// Put `entry` in its place; the one it replaces comes back.
    fn set(&mut self, qualifier: Option<Qualifier>, entry: &'a Entry) -> Option<&'a Entry> {
        let Some(qualifier) = qualifier else {
            return self.plain.replace(entry);
        };
        match self.qualified.iter_mut().find(|(q, _)| *q == qualifier) {
            Some((_, old)) => Some(std::mem::replace(old, entry)),
            None => {
                self.qualified.push((qualifier, entry));
                None
            }
        }
    }
}

/// Notes in line order, each once however many situations it came up in.
#[derive(Default)]
struct Notes {
    listed: Vec<Note>,
    seen: HashSet<Note>,
}

impl Notes {
    fn add(&mut self, line: Option<u32>, name: &str, kind: NoteKind) {
        self.push(Note {
            line,
            name: name.to_string(),
            kind,
        });
    }

    fn push(&mut self, note: Note) {
        if self.seen.insert(note.clone()) {
            self.listed.push(note);
        }
    }
}

struct Resolver<'a, T: Table> {
    base: LayoutStyle,
    names: HashMap<&'static str, usize>,
    written: Vec<Written<'a>>,
    built_in: PerSituation<T>,
}

impl<'a, T: Table> Resolver<'a, T> {
    fn new(file: &'a StyleFile, notes: &mut Notes) -> Self {
        let mut names = HashMap::new();
        let mut old = HashMap::new();
        for (index, token) in T::TOKENS.iter().enumerate() {
            names.insert(token.name, index);
            for name in token.old_names {
                old.insert(*name, index);
            }
        }
        let mut written = vec![Written::default(); T::TOKENS.len()];
        for entry in &file.entries {
            let mut note = |kind| notes.add(Some(entry.line), &entry.name, kind);
            let name = entry.name.as_str();
            let index = match (names.get(name), old.get(name)) {
                (Some(index), _) => *index,
                (None, Some(index)) => {
                    if let Some(token) = T::TOKENS.get(*index) {
                        note(NoteKind::Renamed { to: token.name });
                    }
                    *index
                }
                (None, None) => {
                    note(if T::REMOVED.contains(&name) {
                        NoteKind::Removed
                    } else {
                        NoteKind::UnknownName
                    });
                    continue;
                }
            };
            let qualifier = match entry.qualifier.as_deref() {
                None => None,
                Some(name) => match Qualifier::named(name) {
                    Some(qualifier) => Some(qualifier),
                    None => {
                        note(NoteKind::UnknownQualifier {
                            qualifier: name.to_string(),
                        });
                        continue;
                    }
                },
            };
            let (Some(token), Some(slot)) = (T::TOKENS.get(index), written.get_mut(index)) else {
                continue;
            };
            if let Some(only) = token.only
                && only != file.base
            {
                note(NoteKind::OnlyForBase { base: only.word() });
                continue;
            }
            if let Some(replaced) = slot.set(qualifier, entry) {
                notes.add(Some(replaced.line), &replaced.name, NoteKind::SetTwice);
            }
        }
        // Old names lead to the token in references too.
        names.extend(old);
        Self {
            base: file.base,
            names,
            written,
            built_in: PerSituation::new(T::built_in),
        }
    }

    fn base_value(&self, token: &Token<T>, at: Situation) -> Value {
        (token.read)(self.built_in.get(at))
    }

    /// The finished value of the token at `index` in `at`.
    fn value(&self, index: usize, at: Situation, notes: &mut Notes) -> Option<Value> {
        let first = T::TOKENS.get(index)?;
        let mut path = vec![index];
        let mut here = index;
        // Follow references to the token that has a value of its own.
        let found = loop {
            let token = T::TOKENS.get(here)?;
            let Some((qualifier, entry)) = self.written.get(here)?.at(at) else {
                break self.base_value(token, at);
            };
            let Some(name) = entry.value.reference() else {
                break self.literal(token, qualifier, entry, at, notes);
            };
            let Some(next) = self.names.get(name).copied() else {
                if here == index {
                    notes.add(Some(entry.line), name, NoteKind::UnknownName);
                }
                break self.base_value(token, at);
            };
            if !T::TOKENS
                .get(next)
                .is_some_and(|next| token.kind.same_as(next.kind))
            {
                if here == index {
                    notes.add(
                        Some(entry.line),
                        first.name,
                        NoteKind::WrongKind {
                            wants: Wants::Kind(token.kind),
                        },
                    );
                }
                break self.base_value(token, at);
            }
            let kind = if let Some(start) = path.iter().position(|seen| *seen == next) {
                if start > 0 {
                    // The circle is further on; its members have the base's
                    // values, and this token takes the first of them.
                    here = next;
                    break self.base_value(T::TOKENS.get(here)?, at);
                }
                NoteKind::Circle
            } else if path.len() > STEPS {
                NoteKind::TooManySteps
            } else {
                path.push(next);
                here = next;
                continue;
            };
            let line = self.written.get(index)?.at(at).map(|(_, entry)| entry.line);
            notes.add(line, first.name, kind);
            return Some(self.base_value(first, at));
        };
        if here == index {
            return Some(found);
        }
        // What a reference brought still keeps this token's own limits.
        let line = self.written.get(index)?.at(at).map(|(_, entry)| entry.line);
        let Some(held) = first.kind.hold(&found) else {
            notes.add(
                line,
                first.name,
                NoteKind::WrongKind {
                    wants: Wants::Kind(first.kind),
                },
            );
            return Some(self.base_value(first, at));
        };
        if held != found {
            notes.add(line, first.name, outside(first.kind, &held));
        }
        Some(held)
    }

    /// A value written out, for the token it stands under.
    fn literal(
        &self,
        token: &Token<T>,
        qualifier: Option<Qualifier>,
        entry: &Entry,
        at: Situation,
        notes: &mut Notes,
    ) -> Value {
        let base = self.base_value(token, at);
        // A plain entry is measured against the base's plain value, in the
        // base's own look.
        let own = Situation::of(self.base.widest_look(), Density::Standard);
        let plain_base = self.base_value(token, own);
        let filled = if qualifier.is_some() {
            &base
        } else {
            &plain_base
        };
        let value = match token.kind.take(&entry.value, filled) {
            Taken::AsWritten(value) => value,
            Taken::Limited(value) => {
                notes.add(Some(entry.line), &entry.name, outside(token.kind, &value));
                value
            }
            Taken::WrongKind => {
                notes.add(
                    Some(entry.line),
                    &entry.name,
                    NoteKind::WrongKind {
                        wants: Wants::Kind(token.kind),
                    },
                );
                return base;
            }
        };
        if qualifier.is_some() {
            return value;
        }
        // Writing the base's own value changes nothing, so its Compact and
        // narrow values stay too: a base written out loads as itself.
        if value == plain_base {
            return base;
        }
        Qualifier::ALL
            .iter()
            .filter(|qualifier| qualifier.holds(at))
            .fold(value, |value, qualifier| {
                if token.standard_only && base == Value::Auto {
                    return base.clone();
                }
                qualifier.when_only_plain(token.kind, value, &base, &plain_base)
            })
    }
}

fn outside(kind: Kind, used: &Value) -> NoteKind {
    NoteKind::OutsideLimits {
        used: used.written(),
        wants: Wants::Kind(kind),
    }
}

/// The finished values of `file` for every situation, and what its author
/// should know.
pub(super) fn resolve<T: Table>(file: &StyleFile) -> (PerSituation<T>, Vec<Note>) {
    let mut notes = Notes::default();
    for note in &file.notes {
        notes.push(note.clone());
    }
    let resolver = Resolver::<T>::new(file, &mut notes);
    let shapes = PerSituation::new(|at| {
        let mut shape = T::built_in(at);
        // The look only the other base has is never drawn.
        if !file.base.draws(at.look) {
            return shape;
        }
        for (index, token) in T::TOKENS.iter().enumerate() {
            // A Floating window too narrow for cards has none of their values.
            if token.only.is_some_and(|only| only.widest_look() != at.look) {
                continue;
            }
            if let Some(value) = resolver.value(index, at, &mut notes) {
                (token.write)(&mut shape, value);
            }
        }
        let line = |name: &str| {
            let index = resolver.names.get(name)?;
            let (_, entry) = resolver.written.get(*index)?.at(at)?;
            Some(entry.line)
        };
        shape.settle(&mut Changes {
            line: &line,
            changed: &mut |line, name, kind| notes.add(Some(line), name, kind),
            scale: None,
        });
        shape
    });
    let mut notes = notes.listed;
    notes.sort_by_key(|note| note.line);
    (shapes, notes)
}

/// `shape` with every length that differs from the base's in whole device
/// pixels of a window drawn at `scale`. The base's own values stay as they
/// are, so Classic and Floating look the same at every scale. `None` when
/// nothing differs.
pub(super) fn in_whole_pixels<T: Table>(shape: &T, at: Situation, scale: f32) -> Option<T> {
    let base = T::built_in(at);
    if *shape == base || !scale.is_finite() || scale <= 0. {
        return None;
    }
    let mut out = shape.clone();
    // Twice: the rules may raise a value that was still the base's, and then
    // the ones added to it have to be whole too.
    for _ in 0..2 {
        round_what_differs(&mut out, &base, scale);
        settle_silently(&mut out, Some(scale));
    }
    out.at_scale(scale);
    Some(out)
}

/// Round every length that differs from the base's, and the ones it is added
/// to. Rounding a whole number again leaves it as it is.
fn round_what_differs<T: Table>(shape: &mut T, base: &T, scale: f32) {
    let differs = |token: &Token<T>| (token.read)(shape) != (token.read)(base);
    let sums: Vec<&str> = T::TOKENS
        .iter()
        .filter(|token| differs(token))
        .filter_map(|token| token.sum)
        .collect();
    let rounded: Vec<(&Token<T>, Value)> = T::TOKENS
        .iter()
        .filter(|token| differs(token) || token.sum.is_some_and(|sum| sums.contains(&sum)))
        .map(|token| (token, token.kind.whole_pixels((token.read)(shape), scale)))
        .collect();
    for (token, value) in rounded {
        (token.write)(shape, value);
    }
}

/// The rules between values with nobody to tell. With a `scale`, what they
/// raise becomes whole device pixels.
pub(super) fn settle_silently<T: Table>(shape: &mut T, scale: Option<f32>) {
    shape.settle(&mut Changes {
        // Everything counts as written: what follows another value was
        // settled when the file was loaded.
        line: &|_| Some(0),
        changed: &mut |_, _, _| {},
        scale,
    });
}

/// How the rules between values change them, and tell the author.
pub struct Changes<'a> {
    /// The line a token was written on, if the file has it.
    line: &'a dyn Fn(&str) -> Option<u32>,
    changed: &'a mut dyn FnMut(u32, &str, NoteKind),
    /// Set while the values are made for a window drawn at this scale.
    scale: Option<f32>,
}

impl Changes<'_> {
    pub fn is_written(&self, name: &str) -> bool {
        (self.line)(name).is_some()
    }

    /// Raise the token `name` to at least `room`, because of `why`. The note
    /// goes to the line of the first of `name` and `for_these` the file has.
    pub fn grow(
        &mut self,
        name: &'static str,
        value: &mut f32,
        room: f32,
        for_these: &[&str],
        why: Key,
    ) {
        if *value + SAME >= room {
            return;
        }
        let room = self
            .scale
            .map_or(room, |scale| whole_pixels_up(room, scale));
        *value = room;
        let line = std::iter::once(&name)
            .chain(for_these)
            .find_map(|name| (self.line)(name));
        if let Some(line) = line {
            let used = Value::Number((room * 100.).round() / 100.).written();
            (self.changed)(line, name, NoteKind::Adjusted { used, why });
        }
    }
}
