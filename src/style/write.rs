//! What is made from the table: a style written out as a file, and the list
//! of values for people who write styles.

use super::resolve::{Qualifier, Table};
use super::words::Words;
use super::{PerSituation, Situation};
use crate::density::Density;
use crate::layout_style::LayoutStyle;

/// `shapes` as a style file on `base`, every value with its help over it.
/// Loading it gives the same values.
pub(super) fn file<T: Table>(base: LayoutStyle, name: &str, shapes: &PerSituation<T>) -> String {
    let mut out = format!(
        "format: {};\nname: {};\nbase: {};\n",
        super::file::FORMAT,
        super::file::quoted(name),
        base.word()
    );
    let plain = shapes.get(Situation::of(base.widest_look(), Density::Standard));
    let compact = shapes.get(Situation::of(base.widest_look(), Density::Compact));
    for token in T::TOKENS {
        if token.only.is_some_and(|only| only != base) {
            continue;
        }
        out.push('\n');
        for line in token.help {
            out.push_str(&format!("//{line}\n"));
        }
        out.push_str(&format!(
            "// {}\n",
            capital(&token.kind.wants(Words::English))
        ));
        let (value, tight) = ((token.read)(plain), (token.read)(compact));
        out.push_str(&format!("{}: {};\n", token.name, value.written()));
        if tight != value {
            out.push_str(&format!(
                "{}{}{}: {};\n",
                token.name,
                super::file::QUALIFIER_MARK,
                Qualifier::Compact.name(),
                tight.written()
            ));
        }
    }
    out
}

/// The table of every value as Markdown.
pub(super) fn value_list<T: Table>() -> String {
    let mut out = String::from(
        "| Name | Takes | Classic | Floating | What it is |\n| --- | --- | --- | --- | --- |\n",
    );
    let shapes = PerSituation::new(T::built_in);
    for token in T::TOKENS {
        let both = |base: LayoutStyle| {
            if token.only.is_some_and(|only| only != base) {
                return "not used".to_string();
            }
            let at = |density| {
                let shape = shapes.get(Situation::of(base.widest_look(), density));
                (token.read)(shape).written()
            };
            let (plain, compact) = (at(Density::Standard), at(Density::Compact));
            if plain == compact {
                plain
            } else {
                format!("{plain}, compact {compact}")
            }
        };
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} |\n",
            token.name,
            capital(&token.kind.wants(Words::English)),
            both(LayoutStyle::Classic),
            both(LayoutStyle::Floating),
            token.help.concat().trim()
        ));
    }
    out
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}
