//! Every kind of value a style file can have, also those no token has yet:
//! a table made for these tests, through the same resolver.

use super::resolve::{Table, resolve};
use super::value::{FontName, Kind, Paddings, TextStyle, choices, limits};
use super::*;

choices! {
    pub enum Tail {
        None = "none",
        LastInRun = "last_in_run",
    }
}

const SIDES: Paddings = Paddings {
    top: 6.,
    right: 10.,
    bottom: 6.,
    left: 10.,
};
const TIGHT: Paddings = Paddings {
    top: 2.,
    right: 10.,
    bottom: 2.,
    left: 10.,
};
const BODY: TextStyle = TextStyle {
    size: 14.,
    line_height: None,
    weight: 400.,
};

tokens::tokens! {
    pub struct Sample;
    removed &["bubble.shine"];
    settle |_, _| {};

    /// A length.
    row: f32 = "row.height", Kind::Length(limits(10., 100.)), since "1",
        classic 64., 40.; floating 72., 40.; was &["row.size", "line.height"];
    /// A ratio.
    faded: f32 = "row.faded", Kind::Ratio(limits(0., 1.)), since "1",
        classic 0.5, 0.5; floating 0.5, 0.5;
    /// A time.
    short: f32 = "motion.short", Kind::Time(limits(0., 1000.)), since "1",
        classic 200., 200.; floating 200., 200.;
    /// A weight.
    heavy: f32 = "row.title.weight", Kind::Weight, since "1",
        classic 600., 600.; floating 600., 600.;
    /// Four paddings.
    padding: Paddings = "bubble.padding", Kind::Paddings(limits(0., 40.)), since "1",
        classic SIDES, TIGHT; floating SIDES, TIGHT;
    /// A text style.
    body: TextStyle = "text.body", Kind::Text { size: limits(12., 24.), line_height: limits(14., 40.) }, since "1",
        classic BODY, BODY; floating BODY, BODY;
    /// Another text style.
    menu: TextStyle = "menu.row.text", Kind::Text { size: limits(10., 20.), line_height: limits(14., 40.) }, since "1",
        classic BODY, BODY; floating BODY, BODY;
    /// A font.
    font: FontName = "font.family", Kind::Font, since "1",
        classic FontName::default(), FontName::default(); floating FontName::default(), FontName::default();
    /// A choice.
    tail: Tail = "bubble.tail", Kind::Choice(Tail::NAMES), since "1",
        classic Tail::None, Tail::None; floating Tail::LastInRun, Tail::LastInRun;
}

fn load(body: &str) -> (PerSituation<Sample>, Vec<Note>) {
    let file = StyleFile::parse(format!("format: 1;\n{body}").as_bytes()).expect("used");
    resolve::<Sample>(&file)
}

fn at(density: Density) -> Situation {
    Situation::of(Look::Lines, density)
}

fn sample(body: &str) -> Sample {
    let (shapes, notes) = load(body);
    assert_eq!(notes, [], "{body}");
    shapes.get(at(Density::Standard)).clone()
}

fn kinds(body: &str) -> Vec<NoteKind> {
    load(body).1.into_iter().map(|note| note.kind).collect()
}

#[test]
fn each_kind_is_read() {
    let got = sample(
        "row.height: 62.5; row.faded: .25; motion.short: 120; row.title.weight: 500;
        bubble.padding: 1 2 3 4; text.body: 13 18 300; font.family: \"Open Sans\";
        bubble.tail: last_in_run;",
    );
    assert_eq!(
        (got.row, got.faded, got.short, got.heavy),
        (62.5, 0.25, 120., 500.)
    );
    let Paddings {
        top,
        right,
        bottom,
        left,
    } = got.padding;
    assert_eq!((top, right, bottom, left), (1., 2., 3., 4.));
    assert_eq!(
        got.body,
        TextStyle {
            size: 13.,
            line_height: Some(18.),
            weight: 300.
        }
    );
    assert_eq!(&*got.font.0, "Open Sans");
    assert_eq!(got.tail, Tail::LastInRun);
}

#[test]
fn one_padding_is_all_four_and_a_text_size_leaves_the_rest() {
    let got = sample("bubble.padding: 5; text.body: 15; menu.row.text: 13 auto;");
    assert_eq!(got.padding.left, 5.);
    assert_eq!(got.padding.top, 5.);
    assert_eq!(got.body, TextStyle { size: 15., ..BODY });
    assert_eq!(got.menu, TextStyle { size: 13., ..BODY });
}

#[test]
fn the_parts_of_a_value_are_held_to_the_limits() {
    let (shapes, notes) = load("bubble.padding: 1 99 -3 4;\ntext.body: 5 18 4000;\nrow.faded: 7;");
    let got = shapes.get(at(Density::Standard));
    assert_eq!(got.padding.right, 40.);
    assert_eq!(got.padding.bottom, 0.);
    assert_eq!((got.body.size, got.body.weight), (12., 900.));
    assert_eq!(got.faded, 1.);
    let lines: Vec<_> = notes.iter().map(|note| note.line).collect();
    assert_eq!(lines, [Some(2), Some(3), Some(4)]);
}

#[test]
fn a_wrong_value_of_any_kind_is_the_bases() {
    for body in [
        "row.height: 1 2;",
        "row.faded: last_in_run;",
        "motion.short: \"200\";",
        "row.title.weight: bold;",
        "bubble.padding: 1 2;",
        "bubble.padding: 1 2 3;",
        "bubble.padding: 1 2 3 4 5;",
        "bubble.padding: 1 2 3 x;",
        "text.body: 13 18 bold;",
        "text.body: auto;",
        "text.body: 1 2 3 4;",
        "font.family: Arial;",
        "font.family: \"Arial\" 3;",
        "bubble.tail: first;",
        "bubble.tail: \"none\";",
    ] {
        let (shapes, notes) = load(body);
        assert_eq!(
            *shapes.get(at(Density::Standard)),
            Sample::built_in(at(Density::Standard)),
            "{body}"
        );
        assert!(
            matches!(
                notes.as_slice(),
                [Note {
                    line: Some(2),
                    kind: NoteKind::WrongKind { .. },
                    ..
                }]
            ),
            "{body}: {notes:?}"
        );
    }
}

#[test]
fn references_work_between_tokens_of_one_kind() {
    let got = sample("menu.row.text: text.body; text.body: 13 18;");
    assert_eq!(got.menu, got.body);
    assert_eq!(got.menu.size, 13.);
    assert!(matches!(
        kinds("menu.row.text: font.family;").as_slice(),
        [NoteKind::WrongKind { .. }]
    ));
    assert!(matches!(
        kinds("bubble.tail: row.height;").as_slice(),
        [NoteKind::WrongKind { .. }]
    ));
}

#[test]
fn compact_takes_the_smaller_part_by_part() {
    let body = "bubble.padding: 4 4 4 20; bubble.tail: last_in_run; font.family: \"A\";";
    let (shapes, _) = load(body);
    let got = shapes.get(at(Density::Compact));
    assert_eq!(
        got.padding,
        Paddings {
            top: 2.,
            right: 4.,
            bottom: 2.,
            left: 10.
        }
    );
    // Kinds without a size stay as the style has them.
    assert_eq!(got.tail, Tail::LastInRun);
    assert_eq!(&*got.font.0, "A");
}

#[test]
fn an_old_name_still_works_and_a_removed_one_is_harmless() {
    let (shapes, notes) = load("row.size: 50;\nbubble.shine: 3;\nmotion.short: 10;");
    assert_eq!(shapes.get(at(Density::Standard)).row, 50.);
    let kinds: Vec<_> = notes.into_iter().map(|note| note.kind).collect();
    assert_eq!(
        kinds,
        [NoteKind::Renamed { to: "row.height" }, NoteKind::Removed]
    );
}

#[test]
fn lengths_inside_other_kinds_are_whole_device_pixels_too() {
    let (shapes, _) = load("bubble.padding: 3; text.body: 13 18; row.faded: 0.3;");
    let place = at(Density::Standard);
    let got = resolve::in_whole_pixels(shapes.get(place), place, 1.25).expect("something differs");
    // 3.75, 16.25 and 22.5 device pixels; a ratio is no length.
    assert_eq!(got.padding.top * 1.25, 4.);
    assert_eq!(got.body.size * 1.25, 16.);
    assert_eq!(got.body.line_height.map(|line| line * 1.25), Some(22.));
    assert_eq!(got.faded, 0.3);
    assert_eq!(got.row, 64.);
}

#[test]
fn a_table_written_out_loads_as_itself() {
    for base in [LayoutStyle::Classic, LayoutStyle::Floating] {
        let built_in = PerSituation::new(Sample::built_in);
        let text = write::file(base, "Sample", &built_in);
        let file = StyleFile::parse(text.as_bytes()).expect("used");
        let (shapes, notes) = resolve::<Sample>(&file);
        assert_eq!(notes, [], "{text}");
        assert_eq!(shapes, built_in);
    }
}
