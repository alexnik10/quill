//! The kinds of value a token can have, and how each is written in a file.

use super::file::{LinePart, Raw};
use std::sync::Arc;

/// Four paddings: top, right, bottom, left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Paddings {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// How a piece of text is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    /// `None` is the font's own.
    pub line_height: Option<f32>,
    pub weight: f32,
}

/// The name of an installed font; empty is Quill's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontName(pub Arc<str>);

/// How round something is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    /// The layout's own: the theme's corner, or the one that fits the card
    /// around it.
    Auto,
    /// Half a circle at each end, whatever the height.
    Round,
    Pixels(f32),
}

/// A value of any kind, as it travels between a file and a field.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f32),
    /// `auto`: the font's own line height, the layout's own corner.
    Auto,
    /// `round`: a corner of half the height.
    Round,
    Paddings(Paddings),
    Text(TextStyle),
    Font(FontName),
    Choice(&'static str),
}

/// The lowest and highest number a value may have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub least: f32,
    pub most: f32,
}

pub const fn limits(least: f32, most: f32) -> Limits {
    Limits { least, most }
}

// The table's limits are plain numbers, never NaN.
impl Eq for Limits {}

impl std::hash::Hash for Limits {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        [self.least.to_bits(), self.most.to_bits()].hash(state);
    }
}

impl Limits {
    fn hold(self, value: f32) -> f32 {
        value.clamp(self.least, self.most)
    }
}

/// Font weights, thin to black.
pub(super) const WEIGHTS: Limits = limits(100., 900.);
/// `auto` in a file.
pub(super) const AUTO: &str = "auto";
/// `round` in a file.
pub(super) const ROUND: &str = "round";
/// The longest font name taken.
const FONT_NAME: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Pixels, before the interface scale.
    Length(Limits),
    /// Pixels, or `auto` for the font's own.
    LineHeight(Limits),
    /// Pixels, `auto` for the layout's own, or `round`.
    Corner(Limits),
    /// A plain factor.
    Ratio(Limits),
    /// Milliseconds.
    Time(Limits),
    Weight,
    Paddings(Limits),
    Text {
        size: Limits,
        line_height: Limits,
    },
    Font,
    Choice(&'static [&'static str]),
}

/// What became of a value a file wrote.
#[derive(Clone, Debug, PartialEq)]
pub enum Taken {
    AsWritten(Value),
    /// Outside the limits: the nearest value inside them.
    Limited(Value),
    WrongKind,
}

impl Kind {
    /// Whether one token of this kind may stand for one of `other`.
    /// Limits may differ, they are applied after the reference.
    pub fn same_as(self, other: Self) -> bool {
        match (self, other) {
            (Self::Choice(ours), Self::Choice(theirs)) => ours == theirs,
            (Self::Length(_) | Self::LineHeight(_), Self::Length(_) | Self::LineHeight(_)) => true,
            _ => std::mem::discriminant(&self) == std::mem::discriminant(&other),
        }
    }

    /// Read what a file wrote. `base` fills the parts of a text style the
    /// file leaves out.
    pub fn take(self, raw: &Raw, base: &Value) -> Taken {
        let value = match (self, raw) {
            (
                Self::Length(_)
                | Self::LineHeight(_)
                | Self::Corner(_)
                | Self::Ratio(_)
                | Self::Time(_),
                Raw::Number(number),
            )
            | (Self::Weight, Raw::Number(number)) => Value::Number(*number),
            (Self::LineHeight(_) | Self::Corner(_), Raw::Word(word)) if word == AUTO => Value::Auto,
            (Self::Corner(_), Raw::Word(word)) if word == ROUND => Value::Round,
            (Self::Paddings(_), Raw::Number(all)) => Value::Paddings(Paddings {
                top: *all,
                right: *all,
                bottom: *all,
                left: *all,
            }),
            (Self::Paddings(_), Raw::Numbers(top, right, bottom, left)) => {
                Value::Paddings(Paddings {
                    top: *top,
                    right: *right,
                    bottom: *bottom,
                    left: *left,
                })
            }
            (Self::Text { .. }, raw) => match (raw.text_parts(AUTO), base) {
                (Some(parts), Value::Text(base)) => Value::Text(TextStyle {
                    size: parts.size,
                    line_height: match parts.line_height {
                        LinePart::Absent => base.line_height,
                        LinePart::Auto => None,
                        LinePart::Pixels(line) => Some(line),
                    },
                    weight: parts.weight.unwrap_or(base.weight),
                }),
                _ => return Taken::WrongKind,
            },
            (Self::Font, Raw::Quoted(name)) => {
                let name: String = name.trim().chars().take(FONT_NAME).collect();
                Value::Font(FontName(name.into()))
            }
            (Self::Choice(choices), Raw::Word(word)) => {
                match choices.iter().find(|choice| *choice == word) {
                    Some(choice) => Value::Choice(choice),
                    None => return Taken::WrongKind,
                }
            }
            _ => return Taken::WrongKind,
        };
        match self.hold(&value) {
            Some(held) if held == value => Taken::AsWritten(value),
            Some(held) => Taken::Limited(held),
            None => Taken::WrongKind,
        }
    }

    /// `value` inside the limits; `None` when it is no value of this kind.
    pub fn hold(self, value: &Value) -> Option<Value> {
        Some(match (self, value) {
            (
                Self::Length(limits)
                | Self::LineHeight(limits)
                | Self::Corner(limits)
                | Self::Ratio(limits)
                | Self::Time(limits),
                Value::Number(number),
            ) => Value::Number(limits.hold(*number)),
            (Self::Weight, Value::Number(number)) => Value::Number(WEIGHTS.hold(*number)),
            (Self::LineHeight(_) | Self::Corner(_), Value::Auto) => Value::Auto,
            (Self::Corner(_), Value::Round) => Value::Round,
            (Self::Paddings(limits), Value::Paddings(sides)) => Value::Paddings(Paddings {
                top: limits.hold(sides.top),
                right: limits.hold(sides.right),
                bottom: limits.hold(sides.bottom),
                left: limits.hold(sides.left),
            }),
            (Self::Text { size, line_height }, Value::Text(text)) => Value::Text(TextStyle {
                size: size.hold(text.size),
                line_height: text.line_height.map(|line| line_height.hold(line)),
                weight: WEIGHTS.hold(text.weight),
            }),
            (Self::Font, Value::Font(name)) => Value::Font(name.clone()),
            (Self::Choice(choices), Value::Choice(choice)) if choices.contains(choice) => {
                Value::Choice(choice)
            }
            _ => return None,
        })
    }

    /// The value at an end of the limits, for kinds that have ends.
    #[cfg(test)]
    pub fn extreme(self, least: bool) -> Option<Value> {
        let end = |limits: Limits| if least { limits.least } else { limits.most };
        match self {
            Self::Length(limits)
            | Self::LineHeight(limits)
            | Self::Corner(limits)
            | Self::Ratio(limits)
            | Self::Time(limits) => Some(Value::Number(end(limits))),
            _ => None,
        }
    }

    /// The smaller of two values, part by part; `None` for kinds that say
    /// nothing about size.
    pub fn smaller(self, value: &Value, other: &Value) -> Option<Value> {
        match self {
            Self::Weight | Self::Corner(_) => None,
            _ => value.smaller(other),
        }
    }

    /// Lengths in whole device pixels of a window drawn at `scale`, other
    /// values as they are.
    pub fn whole_pixels(self, value: Value, scale: f32) -> Value {
        let whole = |length: f32| whole_pixels(length, scale);
        match (self, value) {
            (Self::Length(_) | Self::LineHeight(_) | Self::Corner(_), Value::Number(length)) => {
                Value::Number(whole(length))
            }
            (_, Value::Paddings(sides)) => Value::Paddings(Paddings {
                top: whole(sides.top),
                right: whole(sides.right),
                bottom: whole(sides.bottom),
                left: whole(sides.left),
            }),
            (_, Value::Text(text)) => Value::Text(TextStyle {
                size: whole(text.size),
                line_height: text.line_height.map(whole),
                ..text
            }),
            (_, value) => value,
        }
    }
}

/// `length` counted in whole device pixels of a window drawn at `scale`. GPUI's
/// rule, so a length means the same wherever it is rounded: halves go down.
pub(super) fn device_pixels(length: f32, scale: f32) -> f32 {
    (length * scale - 0.5).ceil().max(0.)
}

/// `length` in whole device pixels, back in interface pixels. Something never
/// becomes nothing.
fn whole_pixels(length: f32, scale: f32) -> f32 {
    if length <= 0. {
        return length;
    }
    device_pixels(length, scale).max(1.) / scale
}

/// The least whole number of device pixels that holds `length`, in interface
/// pixels.
pub(super) fn whole_pixels_up(length: f32, scale: f32) -> f32 {
    (length * scale - SAME).ceil() / scale
}

/// Lengths closer than this are the same: a whole number of device pixels
/// divided by the scale and multiplied again is not always exactly itself.
pub(super) const SAME: f32 = 1e-3;

impl Value {
    /// The value as a file writes it.
    pub fn written(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Auto => AUTO.to_string(),
            Self::Round => ROUND.to_string(),
            Self::Paddings(sides) => format!(
                "{} {} {} {}",
                sides.top, sides.right, sides.bottom, sides.left
            ),
            Self::Text(text) => {
                let line = text
                    .line_height
                    .map_or(AUTO.to_string(), |line| line.to_string());
                format!("{} {line} {}", text.size, text.weight)
            }
            Self::Font(name) => super::file::quoted(&name.0),
            Self::Choice(choice) => (*choice).to_string(),
        }
    }

    /// The smaller of two values of one kind, part by part. `None` for
    /// kinds that have no size. `auto` counts as larger than any number: a
    /// line height is written where the font's own takes too much room.
    fn smaller(&self, other: &Self) -> Option<Self> {
        let line = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        Some(match (self, other) {
            (Self::Number(a), Self::Number(b)) => Self::Number(a.min(*b)),
            (Self::Auto, Self::Auto) => Self::Auto,
            (Self::Auto, Self::Number(n)) | (Self::Number(n), Self::Auto) => Self::Number(*n),
            (Self::Paddings(a), Self::Paddings(b)) => Self::Paddings(Paddings {
                top: a.top.min(b.top),
                right: a.right.min(b.right),
                bottom: a.bottom.min(b.bottom),
                left: a.left.min(b.left),
            }),
            (Self::Text(a), Self::Text(b)) => Self::Text(TextStyle {
                size: a.size.min(b.size),
                line_height: line(a.line_height, b.line_height),
                weight: a.weight,
            }),
            _ => return None,
        })
    }
}

/// A field's type: how it is read into a [`Value`] and written from one.
pub trait Field: Sized {
    fn value(&self) -> Value;
    /// `None` when the value is of another kind.
    fn from_value(value: Value) -> Option<Self>;
}

impl Field for f32 {
    fn value(&self) -> Value {
        Value::Number(*self)
    }

    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Number(number) => Some(number),
            _ => None,
        }
    }
}

impl Field for Option<f32> {
    fn value(&self) -> Value {
        self.map_or(Value::Auto, Value::Number)
    }

    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Number(number) => Some(Some(number)),
            Value::Auto => Some(None),
            _ => None,
        }
    }
}

impl Field for Corner {
    fn value(&self) -> Value {
        match self {
            Self::Auto => Value::Auto,
            Self::Round => Value::Round,
            Self::Pixels(length) => Value::Number(*length),
        }
    }

    fn from_value(value: Value) -> Option<Self> {
        match value {
            Value::Auto => Some(Self::Auto),
            Value::Round => Some(Self::Round),
            Value::Number(length) => Some(Self::Pixels(length)),
            _ => None,
        }
    }
}

macro_rules! plain_fields {
    ($($ty:ident => $variant:ident;)+) => {$(
        impl Field for $ty {
            fn value(&self) -> Value {
                Value::$variant(self.clone())
            }

            fn from_value(value: Value) -> Option<Self> {
                match value {
                    Value::$variant(value) => Some(value),
                    _ => None,
                }
            }
        }
    )+};
}

plain_fields! {
    Paddings => Paddings;
    TextStyle => Text;
    FontName => Font;
}

/// Declare a named choice: an enum whose names in a file stand beside its
/// variants.
macro_rules! choices {
    ($(#[$meta:meta])* pub enum $name:ident { $($(#[$about:meta])* $variant:ident = $word:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($(#[$about])* $variant,)+ }

        impl $name {
            pub const NAMES: &'static [&'static str] = &[$($word,)+];
        }

        impl $crate::style::value::Field for $name {
            fn value(&self) -> $crate::style::value::Value {
                $crate::style::value::Value::Choice(match self { $(Self::$variant => $word,)+ })
            }

            fn from_value(value: $crate::style::value::Value) -> Option<Self> {
                match value {
                    $($crate::style::value::Value::Choice($word) => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}
pub(super) use choices;
