//! The font, the press, the shade of a bubble and the movements: what they are
//! where no file sets them, and what a file may write.

use super::resolve::{Table, Token};
use super::tokens::MOTION;
use super::value::{Kind, Value};
use super::*;

const BASES: [(&str, usize); 2] = [("classic", 0), ("floating", 1)];

/// What Quill drew before each of these could be set, in Classic and in
/// Floating. Written down by hand from the places that draw it.
const BEFORE: &[(&str, [&str; 2])] = &[
    ("bubble.shadow", ["none", "none"]),
    ("bubble.shadow.size", ["2", "2"]),
    ("bubble.shadow.strength", ["0.2", "0.2"]),
    ("menu.opening", ["rise", "pop"]),
    ("font.family", ["\"\"", "\"\""]),
    ("icon.set", ["outlined", "outlined"]),
    ("press.effect", ["fill", "fill"]),
    ("motion.length", ["1", "1"]),
];

fn load(body: &str) -> Loaded {
    Style::parse(format!("format: 1;\n{body}").as_bytes()).expect("used")
}

fn token(name: &str) -> &'static Token<Shape> {
    let mut all = Shape::TOKENS.iter();
    all.find(|token| token.name == name).expect(name)
}

fn written(name: &str, loaded: &Loaded, density: Density) -> String {
    (token(name).read)(loaded.style.at_full_width(density)).written()
}

#[test]
fn without_a_value_each_is_what_quill_drew_before() {
    for (base, at) in BASES {
        let loaded = load(&format!("base: {base};"));
        for (name, before) in BEFORE {
            for density in [Density::Standard, Density::Compact] {
                assert_eq!(written(name, &loaded, density), before[at], "{base} {name}");
            }
        }
        let shape = loaded.style.at_full_width(Density::Standard);
        assert_eq!(shape.control_sizes(), ControlSizes::default(), "{base}");
        assert_eq!(shape.bubble_sizes(14.).shadow, None, "{base}");
        assert_eq!(loaded.style.font(), "");
    }
    let new = Shape::TOKENS.iter().filter(|token| token.since == MOTION);
    assert_eq!(
        new.count(),
        BEFORE.len(),
        "each new value has its line above"
    );
}

#[test]
fn limits_words_and_wrong_values() {
    for (base, at) in BASES {
        for (name, before) in BEFORE {
            let kind = token(name).kind;
            let usual = before[at];
            for least in [true, false] {
                let Some(Value::Number(end)) = kind.extreme(least) else {
                    continue;
                };
                let taken = load(&format!("base: {base}; {name}: {end};"));
                assert_eq!(taken.notes, [], "{name} {end}");
                assert_eq!(written(name, &taken, Density::Standard), end.to_string());
                let beyond = if least { end / 2. } else { end * 2. };
                let held = load(&format!("base: {base}; {name}: {beyond};"));
                assert_eq!(held.notes.len(), 1, "{name} {beyond}");
                assert_eq!(written(name, &held, Density::Standard), end.to_string());
            }
            if let Kind::Choice(words) = kind {
                for word in words {
                    let taken = load(&format!("base: {base}; {name}: {word};"));
                    assert_eq!(taken.notes, [], "{name} {word}");
                    assert_eq!(written(name, &taken, Density::Standard), *word);
                }
            }
            for wrong in ["sideways", "1 2 3 4"] {
                let noted = load(&format!("base: {base}; {name}: {wrong};"));
                assert_eq!(noted.notes.len(), 1, "{name}: {wrong}");
                assert_eq!(written(name, &noted, Density::Standard), usual, "{name}");
            }
        }
    }
}

#[test]
fn what_differs_reaches_the_kit_and_the_bubbles() {
    let loaded = load(
        "base: floating; icon.set: filled; press.effect: ripple; menu.opening: rise; motion.length: 0.5;
        bubble.shadow: soft; bubble.shadow.size: 3; bubble.shadow.strength: 0.4;",
    );
    assert_eq!(loaded.notes, []);
    let shape = loaded.style.at_full_width(Density::Standard);
    let expected = ControlSizes {
        filled_icons: true,
        ripples: true,
        menu_opening: Some(MenuOpening::Rise),
        motion_length: Some(0.5),
        ..ControlSizes::default()
    };
    assert_eq!(shape.control_sizes(), expected);
    let shadow = BubbleShadow {
        size: 3.,
        strength: 0.4,
    };
    assert_eq!(shape.bubble_sizes(14.).shadow, Some(shadow));
}

#[test]
fn a_font_that_is_not_there_is_noted_with_its_line() {
    let mut loaded = load("base: classic;\nfont.family: \"Curly Letters\";\nmenu.opening: nix;");
    assert_eq!(loaded.style.font(), "Curly Letters");
    loaded.font_is_missing();
    let lines: Vec<_> = loaded.notes.iter().map(|note| note.line).collect();
    assert_eq!(lines, [Some(3), Some(4)]);
    let font = "Curly Letters".to_string();
    assert_eq!(loaded.notes[0].kind, NoteKind::FontNotInstalled { font });
    // A name without quotes is no font.
    assert_eq!(load("base: classic; font.family: curly;").notes.len(), 1);
}
