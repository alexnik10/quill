//! The shape of Quill: every size, gap and corner a style decides, in one
//! resolved, shared object (docs/decisions/style-files.md).
//!
//! [`Shape`] is what drawing code reads: plain fields, one finished value
//! per token for one look and one density. [`Style`] is a whole style, the
//! shapes of every [`Situation`]. Classic and Floating are the two built-in
//! styles; their values stand in the table in `tokens.rs`, the only place
//! that knows them. Colors are not here: they belong to the theme.
//!
//! A style file (`file.rs`) goes through `resolve.rs`, which follows the same
//! table, and comes out as a [`Style`] like the built-in ones. Everything a
//! file needs from a token stands in its entry, so there is no second list.
#![deny(clippy::indexing_slicing)]

mod bars;
mod bubble;
mod choices;
mod controls;
mod file;
mod load;
mod notes;
mod resolve;
mod rows;
mod rules;
pub mod start;
pub mod store;
mod tokens;
mod value;
mod words;
mod write;

pub use bars::{BarButton, CounterSizes, HeaderSizes, PinnedSizes, RailSizes, TabSizes};
pub use bubble::{BubbleShadow, BubbleSizes, LARGEST_SETTING, MenuSizes, ReplySizes, TailSize};
pub use choices::*;
pub use controls::ControlSizes;
pub use file::{FILE_LIMIT, Refused, StyleFile};
pub use load::{
    FILE_VARIABLE, load, named_file, read, read_itself, report, shown_file_name, shown_words,
};
pub use notes::{NOTES_SHOWN, Note, NoteKind};
pub use resolve::{Qualifier, Table};
pub use rows::{RowSizes, RowText};
pub use tokens::Shape;
pub use value::{Corner, FontName, Paddings};

use crate::density::Density;
use crate::layout_style::{LayoutStyle, Look};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// What a window draws for, beside its style: each combination has its own
/// finished [`Shape`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Situation {
    pub look: Look,
    pub density: Density,
}

impl Situation {
    pub const ALL: [Self; 4] = [
        Self::of(Look::Lines, Density::Standard),
        Self::of(Look::Lines, Density::Compact),
        Self::of(Look::Cards, Density::Standard),
        Self::of(Look::Cards, Density::Compact),
    ];

    pub const fn of(look: Look, density: Density) -> Self {
        Self { look, density }
    }
}

/// One value for each [`Situation`].
#[derive(Clone, Debug, PartialEq)]
struct PerSituation<T> {
    lines: T,
    lines_compact: T,
    cards: T,
    cards_compact: T,
}

impl<T> PerSituation<T> {
    fn new(mut value: impl FnMut(Situation) -> T) -> Self {
        let mut at = |look, density| value(Situation::of(look, density));
        Self {
            lines: at(Look::Lines, Density::Standard),
            lines_compact: at(Look::Lines, Density::Compact),
            cards: at(Look::Cards, Density::Standard),
            cards_compact: at(Look::Cards, Density::Compact),
        }
    }

    fn map<U>(self, mut to: impl FnMut(T) -> U) -> PerSituation<U> {
        PerSituation {
            lines: to(self.lines),
            lines_compact: to(self.lines_compact),
            cards: to(self.cards),
            cards_compact: to(self.cards_compact),
        }
    }

    fn get(&self, at: Situation) -> &T {
        match (at.look, at.density) {
            (Look::Lines, Density::Standard) => &self.lines,
            (Look::Lines, Density::Compact) => &self.lines_compact,
            (Look::Cards, Density::Standard) => &self.cards,
            (Look::Cards, Density::Compact) => &self.cards_compact,
        }
    }
}

/// A whole style. Never changed once made: another style is another object.
#[derive(Clone, Debug)]
pub struct Style {
    /// Tells two styles apart without comparing every value.
    number: u64,
    name: Option<String>,
    /// The frame it draws in: lines or cards, the drawer, the width limits
    /// (`layout_style`). A narrow Floating window draws lines, so a style
    /// has shapes for both looks whatever its base is.
    base: LayoutStyle,
    shapes: PerSituation<Arc<Shape>>,
}

/// Two styles are equal when they draw the same.
impl PartialEq for Style {
    fn eq(&self, other: &Self) -> bool {
        self.base == other.base && self.shapes == other.shapes
    }
}

// No value is ever NaN: files cannot write one and limits clamp the rest.
impl Eq for Style {}

/// A style from a file, and what its author should know about it.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub style: Arc<Style>,
    pub notes: Vec<Note>,
    /// The line that names a font.
    font_line: Option<u32>,
}

impl Loaded {
    /// The font the style names is not on this computer: say so.
    pub fn font_is_missing(&mut self) {
        let font = self.style.font().to_string();
        self.notes.push(Note {
            line: self.font_line,
            name: FONT.to_string(),
            kind: NoteKind::FontNotInstalled { font },
        });
        self.notes.sort_by_key(|note| note.line);
    }
}

/// The value that names a font.
const FONT: &str = "font.family";

static CLASSIC: LazyLock<Arc<Style>> = LazyLock::new(|| Style::built(LayoutStyle::Classic));
static FLOATING: LazyLock<Arc<Style>> = LazyLock::new(|| Style::built(LayoutStyle::Floating));

fn next_number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Style {
    fn built(base: LayoutStyle) -> Arc<Self> {
        Arc::new(Self {
            number: next_number(),
            name: None,
            base,
            shapes: PerSituation::new(|at| Arc::new(Shape::built_in(at))),
        })
    }

    /// The style a file's bytes give. Never fails half way: it is a whole
    /// style, with notes, or the file is refused.
    pub fn parse(bytes: &[u8]) -> Result<Loaded, Refused> {
        let file = StyleFile::parse(bytes)?;
        let font_line = file
            .entries
            .iter()
            .rfind(|entry| entry.name == FONT)
            .map(|entry| entry.line);
        let (shapes, notes) = resolve::resolve::<Shape>(&file);
        let style = Self {
            number: next_number(),
            name: file.name,
            base: file.base,
            shapes: shapes.map(Arc::new),
        };
        Ok(Loaded {
            style: Arc::new(style),
            notes,
            font_line,
        })
    }

    /// The style written out as a file, each value under its help.
    pub fn to_file(&self, name: &str) -> String {
        write::file(
            self.base,
            name,
            &self.shapes.clone().map(Arc::unwrap_or_clone),
        )
    }

    /// Every value a style file can set, as a Markdown table.
    pub fn value_list() -> String {
        write::value_list::<Shape>()
    }

    pub fn number(&self) -> u64 {
        self.number
    }

    /// The font it names; empty where it leaves Quill's.
    pub fn font(&self) -> &str {
        &self.at_full_width(Density::Standard).font_family.0
    }

    /// The name its author gave it.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The values for a window drawn at `scale` device pixels to one: the
    /// lengths this style changes become whole device pixels, so what is
    /// added up from them (rows, the list's scroll) is what is drawn. This
    /// is the only place that rounds. Built-in values stay as they are.
    pub fn shape_at_scale(&self, at: Situation, scale: f32) -> Arc<Shape> {
        let shape = self.shape(at);
        resolve::in_whole_pixels(&**shape, at, scale).map_or_else(|| shape.clone(), Arc::new)
    }

    /// Classic or Floating.
    pub fn built_in(base: LayoutStyle) -> &'static Arc<Self> {
        match base {
            LayoutStyle::Classic => &CLASSIC,
            LayoutStyle::Floating => &FLOATING,
        }
    }

    pub fn base(&self) -> LayoutStyle {
        self.base
    }

    /// The finished values in the look its base has when the window is wide
    /// enough: for what all windows share.
    pub fn at_full_width(&self, density: Density) -> &Arc<Shape> {
        self.shape(Situation::of(self.base.widest_look(), density))
    }

    /// The finished values for `at`.
    pub fn shape(&self, at: Situation) -> &Arc<Shape> {
        self.shapes.get(at)
    }
}

/// The built-in shape of `look` at `density`: Classic's for lines,
/// Floating's for cards.
pub fn built_in(look: Look, density: Density) -> &'static Arc<Shape> {
    CLASSIC.shape(Situation::of(look, density))
}

/// Classic's shape at `density`: what a window draws that has no style of
/// its own yet.
pub fn classic(density: Density) -> &'static Arc<Shape> {
    built_in(Look::Lines, density)
}

#[cfg(test)]
#[path = "built_in_tests.rs"]
mod built_in_tests;

#[cfg(test)]
#[path = "file_tests.rs"]
mod file_tests;

#[cfg(test)]
#[path = "row_tests.rs"]
mod row_tests;

#[cfg(test)]
#[path = "bar_tests.rs"]
mod bar_tests;

#[cfg(test)]
#[path = "message_tests.rs"]
mod message_tests;

#[cfg(test)]
#[path = "controls_tests.rs"]
mod controls_tests;
#[cfg(test)]
#[path = "motion_tests.rs"]
mod motion_tests;
#[cfg(test)]
#[path = "skill_tests.rs"]
mod skill_tests;

#[cfg(test)]
#[path = "kind_tests.rs"]
mod kind_tests;

#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
