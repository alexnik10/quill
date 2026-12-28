//! The values of the kit's parts and of what came with them: what they are
//! where no file sets them, what a file may write, and what grows with them.

use super::resolve::{Table, Token};
use super::value::{Kind, Value};
use super::*;

const BASES: [&str; 2] = ["classic", "floating"];

fn load(body: &str) -> Loaded {
    Style::parse(format!("format: 1;\n{body}").as_bytes()).expect("used")
}

fn shape(body: &str, density: Density) -> Arc<Shape> {
    load(body).style.at_full_width(density).clone()
}

fn standard(body: &str) -> Arc<Shape> {
    shape(body, Density::Standard)
}

/// What Quill drew before each of these could be set, in Classic and in
/// Floating, and in Compact where that is another. Written down by hand from
/// the places that draw it.
const BEFORE: &[(&str, &str, &str)] = &[
    ("sidebar.bottom_padding", "12", "8"),
    ("avatar.line", "shown", "shown"),
    ("chat_row.name.emoji.size", "14", "14"),
    ("chat_row.muted.bell", "shown", "shown"),
    ("chat_row.label.color", "muted", "muted"),
    ("chat_row.album", "one", "one"),
    ("header.narrow_photo", "hidden", "hidden"),
    ("pinned_bar.preview.color", "text", "text"),
    ("pinned_bar.picture", "hidden", "hidden"),
    ("message.time.color", "quiet", "quiet"),
    ("message.checks.color", "quiet", "quiet"),
    ("message.media.time", "on_picture", "on_picture"),
    ("message.media.reactions", "under", "under"),
    ("message.album.edge", "padded", "padded"),
    ("message.code.fill", "filled", "filled"),
    ("message.link_preview.fill", "own", "own"),
    ("menu.new_window.line", "hidden", "hidden"),
    ("button.corner", "auto", "auto"),
    ("button.height", "32", "32"),
    ("button.side_padding", "10", "10"),
    ("button.text.size", "14", "14"),
    ("button.text.weight", "400", "400"),
    ("field.corner", "auto", "auto"),
    ("field.height", "32", "32"),
    ("field.side_padding", "10", "10"),
    ("switch.width", "36", "36"),
    ("switch.height", "20", "20"),
    ("check.size", "16", "16"),
    ("check.corner", "auto", "auto"),
    ("radio.size", "16", "16"),
    ("slider.track.height", "6", "6"),
    ("slider.thumb.size", "16", "16"),
    ("dialog.corner", "auto", "auto"),
    ("dialog.padding", "16", "16"),
    ("dialog.title.text.size", "16", "16"),
    ("dialog.title.text.weight", "600", "600"),
    ("dialog.buttons", "filled", "filled"),
    ("tooltip.corner", "auto", "auto"),
    ("tooltip.side_padding", "8", "8"),
    ("tooltip.vertical_padding", "2", "2"),
    ("tooltip.text.size", "14", "14"),
    ("scrollbar.width", "6", "6"),
    ("scrollbar.inset", "4", "4"),
    ("scrollbar.corner", "auto", "auto"),
    ("dropdown.corner", "auto", "auto"),
    ("dropdown.padding", "4", "4"),
    ("dropdown.row.height", "26", "26"),
    ("dropdown.row.corner", "auto", "auto"),
    ("dropdown.row.text.size", "14", "14"),
];

fn token(name: &str) -> &'static Token<Shape> {
    let found = Shape::TOKENS.iter().find(|token| token.name == name);
    found.unwrap_or_else(|| panic!("{name}"))
}

fn written(name: &str, shape: &Shape) -> String {
    (token(name).read)(shape).written()
}

#[test]
fn without_a_file_each_is_what_quill_drew_before() {
    for look in [Look::Lines, Look::Cards] {
        for (name, usual, compact) in BEFORE {
            let at = |density| written(name, built_in(look, density));
            assert_eq!(at(Density::Standard), *usual, "{name} {look:?}");
            assert_eq!(at(Density::Compact), *compact, "{name} {look:?}");
        }
    }
    let new = Shape::TOKENS
        .iter()
        .filter(|token| token.since == super::tokens::CONTROLS);
    assert_eq!(
        new.count(),
        BEFORE.len(),
        "each new value has its line above"
    );
}

#[test]
fn both_limits_are_taken_and_what_is_beyond_them_is_noted() {
    for base in BASES {
        for (name, ..) in BEFORE {
            for least in [true, false] {
                let Some(end) = token(name).kind.extreme(least) else {
                    continue;
                };
                let body = format!("base: {base}; {name}: {};", end.written());
                let loaded = load(&body);
                // What holds it may grow; the value itself is taken.
                let about = loaded.notes.iter().filter(|note| note.name == *name);
                assert_eq!(about.count(), 0, "{body} {:?}", loaded.notes);
                let shape = loaded.style.at_full_width(Density::Standard);
                assert_eq!(written(name, shape), end.written(), "{body}");
                let Value::Number(end) = end else {
                    panic!("{name}")
                };
                let beyond = if least { end - 1. } else { end + 1. };
                let loaded = load(&format!("base: {base}; {name}: {beyond};"));
                let mut about = loaded.notes.iter().filter(|note| note.name == *name);
                assert_eq!(about.next().and_then(|note| note.line), Some(2), "{name}");
                assert_eq!(about.next(), None, "{name} {beyond}");
                let shape = loaded.style.at_full_width(Density::Standard);
                assert_eq!(written(name, shape), end.to_string(), "{name}");
            }
        }
    }
}

#[test]
fn every_word_is_taken_and_a_wrong_value_is_noted() {
    for base in BASES {
        for (name, usual, _) in BEFORE {
            let kind = token(name).kind;
            if let Kind::Choice(words) = kind {
                for word in words {
                    let loaded = load(&format!("base: {base}; {name}: {word};"));
                    assert!(loaded.notes.is_empty(), "{name}: {word}");
                    let shape = loaded.style.at_full_width(Density::Standard);
                    assert_eq!(written(name, shape), *word);
                }
            }
            for wrong in ["sideways", "\"text\"", "1 2 3 4"] {
                let loaded = load(&format!("base: {base}; {name}: {wrong};"));
                assert_eq!(loaded.notes.len(), 1, "{name}: {wrong}");
                let shape = loaded.style.at_full_width(Density::Standard);
                assert_eq!(written(name, shape), *usual, "{name}: {wrong}");
            }
        }
    }
}

/// The kit draws its parts itself unless a value is another than the base's.
#[test]
fn a_value_the_base_has_too_is_left_to_the_kit() {
    for base in BASES {
        let all: String = BEFORE
            .iter()
            .map(|(name, usual, _)| format!("{name}: {usual};\n"))
            .collect();
        for density in [Density::Standard, Density::Compact] {
            let named = shape(&format!("base: {base};\n{all}"), density);
            assert_eq!(named.control_sizes(), ControlSizes::default(), "{base}");
            let none = shape(&format!("base: {base};"), density);
            assert_eq!(none.control_sizes(), ControlSizes::default(), "{base}");
        }
        let own = standard(&format!(
            "base: {base}; button.height: 40; dialog.corner: 3; switch.height: 24;
            dialog.buttons: text; scrollbar.corner: round; avatar.line: hidden;"
        ));
        let expected = ControlSizes {
            button_height: Some(40.),
            dialog_corner: Some(3.),
            switch_height: Some(24.),
            dialog_words: true,
            scrollbar_corner: Some(Corner::Round),
            hides_avatar_line: true,
            ..ControlSizes::default()
        };
        assert_eq!(own.control_sizes(), expected);
    }
}

/// An older file that sets the side bar's padding keeps both ends.
#[test]
fn the_side_bar_s_bottom_follows_until_it_has_a_value() {
    for base in BASES {
        let both = format!("base: {base}; sidebar.vertical_padding: 20;");
        assert_eq!(standard(&both).sidebar_bottom_padding, 20.);
        assert_eq!(shape(&both, Density::Compact).sidebar_bottom_padding, 8.);
        let own = standard(&format!("{both} sidebar.bottom_padding: 0;"));
        assert_eq!(own.sidebar_vertical_padding, 20.);
        assert_eq!(own.sidebar_bottom_padding, 0.);
    }
}

#[test]
fn a_part_grows_to_hold_what_is_in_it() {
    let shape = standard(
        "button.height: 24; button.text.size: 16; switch.width: 28; switch.height: 28;
        dropdown.row.height: 24; dropdown.row.text.size: 18; dialog.padding: 8;
        dialog.corner: 36; tooltip.side_padding: 2; tooltip.corner: 16;
        chat_row.height: 32; chat_row.photo: 24; chat_row.name.emoji.size: 24;
        chat_row.preview.text.size: 18; chat_row.counter.height: 14;",
    );
    // The largest text fits the lowest button.
    assert!(shape.button_height >= shape.button_text_size * 1.25 + 2.);
    assert_eq!(shape.switch_width, 32.);
    assert!(shape.dropdown_row_height > 18. * 1.6);
    assert!(shape.dialog_padding > 10. && shape.tooltip_side_padding > 4.);
    // The name's line is as high as the emoji in it.
    let row = shape.chat_sizes();
    assert_eq!(row.name_line(), 24.);
    assert!(shape.chat_row_height >= 24. + row.preview_line() + shape.chat_row_text_gap);
}

/// Compact is never larger, and keeps every choice.
#[test]
fn compact_keeps_the_choices() {
    let body = "button.height: 44; button.text.size: 16; dialog.buttons: text;
        chat_row.album: three; message.time.color: accent; button.corner: round;";
    let shape = shape(body, Density::Compact);
    assert_eq!((shape.button_height, shape.button_text_size), (32., 14.));
    assert_eq!(shape.dialog_buttons, DialogButtons::Text);
    assert_eq!(shape.chat_row_album, AlbumLine::Three);
    assert_eq!(shape.message_time_color, MetaColor::Accent);
    assert_eq!(shape.button_corner, Corner::Round);
}
