//! The values of a list row: what the rules do when text, places and
//! counters need more room than the row has, and who follows the chats' rows.

use super::*;

const BASES: [&str; 2] = ["classic", "floating"];

fn parse(body: &str) -> Loaded {
    Style::parse(format!("format: 1;\n{body}").as_bytes()).expect("used")
}

fn shape(loaded: &Loaded, density: Density) -> Arc<Shape> {
    loaded.style.at_full_width(density).clone()
}

fn standard(body: &str) -> Arc<Shape> {
    shape(&parse(body), Density::Standard)
}

/// Nothing in the row overlaps or is cut, with two lines and with three.
fn check_holds(m: &Shape, what: &str) {
    let row = m.chat_sizes();
    let slack = 0.01;
    assert!(m.chat_row_height + slack >= row.photo, "{what}");
    assert!(m.chat_row_height + slack >= m.text_room(&row), "{what}");
    assert!(m.chat_row_extra_line + slack >= m.extra_line_room(&row));
    if m.chat_row_lines == RowLines::Fixed {
        let tops = [0, 1, 2].map(|line| m.line_top(&row, line));
        assert!(tops[0] + row.name_line() <= tops[1] + slack, "{what}");
        assert!(tops[1] + row.preview_line() <= tops[2] + slack, "{what}");
        assert!(tops[1] + row.preview_line() <= m.chat_row_height + slack);
        let three = m.chat_row_height + m.chat_row_extra_line;
        assert!(tops[2] + row.preview_line() <= three + slack, "{what}");
    }
    // A written line is as high as its text needs, 16 for 14.
    for row in [row, m.contact_sizes(), m.saved_sizes(), m.result_sizes()] {
        for text in [row.name, row.preview, row.time] {
            let line = row.line.unwrap_or(f32::INFINITY);
            assert!(line + slack >= text.size * 8. / 7., "{row:?} {what}");
        }
    }
    for own in [m.contact_sizes(), m.saved_sizes()] {
        assert!(own.height + slack >= m.text_room(&own), "{what}");
        assert!(own.height + slack >= own.photo, "{what}");
    }
}

#[test]
fn a_row_holds_its_text_at_every_size() {
    for base in BASES {
        for lines in ["centred", "fixed"] {
            for size in ["10", "14", "18"] {
                for line in ["auto", "16", "32"] {
                    for top in ["0", "30", "100"] {
                        let body = format!(
                            "base: {base}; chat_row.lines: {lines};
                            chat_row.height: 32; chat_row.height@compact: 32;
                            chat_row.name.text.size: {size}; chat_row.name.text.size@compact: {size};
                            chat_row.preview.text.size: {size}; chat_row.time.text.size: {size};
                            chat_row.text.line_height: {line}; chat_row.text.line_height@compact: {line};
                            chat_row.name.top: {top}; chat_row.preview.top: {top};
                            chat_row.counter.height: 28; chat_row.mention.size: 10;"
                        );
                        let loaded = parse(&body);
                        for at in Situation::ALL {
                            check_holds(loaded.style.shape(at), &body);
                            for scale in [1., 1.25, 1.5, 2.] {
                                check_holds(&loaded.style.shape_at_scale(at, scale), &body);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_fixed_line_moves_down_and_the_note_names_its_line() {
    let loaded = parse(
        "chat_row.lines: fixed;
        chat_row.name.top: 10;
        chat_row.preview.top: 20;
        chat_row.extra_line: 22;",
    );
    let m = shape(&loaded, Density::Standard);
    // 22.7 for the name at 14, and a quarter for the counter of 20 over a
    // line of 19.5.
    assert!((m.chat_row_preview_top - 32.95).abs() < 0.01);
    assert_eq!(m.chat_row_height, 64.);
    let noted: Vec<_> = loaded
        .notes
        .iter()
        .map(|note| (note.line, note.name.as_str()))
        .collect();
    assert!(
        noted.contains(&(Some(4), "chat_row.preview.top")),
        "{noted:?}"
    );

    // Low places make the row grow.
    let m = standard("chat_row.lines: fixed; chat_row.preview.top: 60;");
    assert!((m.chat_row_height - 79.75).abs() < 0.01);
    // In the middle the places say nothing.
    let m = standard("chat_row.preview.top: 60;");
    assert_eq!(m.chat_row_height, 64.);
}

#[test]
fn a_line_and_a_counter_hold_their_text() {
    let m = standard("chat_row.text.line_height: 16; chat_row.name.text.size: 18;");
    assert!(m.chat_row_line_height.is_some_and(|line| line > 20.5));
    let m = standard("chat_row.counter.height: 14; chat_row.counter.text.size: 16;");
    assert!(m.chat_row_counter_height > 18.2);
    // 16 for text of 14 is as tight as it was allowed to be.
    let m = standard("chat_row.text.line_height: 16;");
    assert_eq!(m.chat_row_line_height, Some(16.));
}

/// Contacts keep names of 16 where a file only lowers the line.
#[test]
fn a_low_line_grows_with_the_larger_text_of_other_rows() {
    let loaded = parse("chat_row.text.line_height: 16;");
    let at = Situation::of(Look::Lines, Density::Standard);
    let m = loaded.style.shape(at);
    assert_eq!(m.chat_sizes().line, Some(16.));
    assert_eq!(m.saved_sizes().line, Some(16.));
    assert_eq!(m.contact_sizes().line, Some(19.));
    // 18.3 in whole device pixels: 23 at 1.25.
    let m = loaded.style.shape_at_scale(at, 1.25);
    assert_eq!(m.contact_sizes().line, Some(23. / 1.25));
}

#[test]
fn weights_corners_and_choices_stay_in_compact() {
    for base in BASES {
        let loaded = parse(&format!(
            "base: {base}; chat_row.name.text.weight: 700; chat_row.corner: 30;
            search.corner: 3; chat_row.lines: fixed; search.fill: filled;
            chat_row.name.text.size: 17; chat_row.counter.height: 28;"
        ));
        let m = shape(&loaded, Density::Compact);
        assert_eq!(m.chat_row_name_weight, 700.);
        assert_eq!(m.chat_row_corner, Corner::Pixels(30.));
        assert_eq!(m.search_corner, Corner::Pixels(3.));
        assert_eq!(m.chat_row_lines, RowLines::Fixed);
        assert_eq!(m.search_fill, FieldFill::Filled);
        // Sizes are the smaller ones.
        assert_eq!(m.chat_row_name_size, 14.);
        assert_eq!(m.chat_row_counter_height, 20.);
    }
}

#[test]
fn a_corner_is_a_number_auto_or_round() {
    let corner = |value: &str| {
        let loaded = parse(&format!("base: floating; search.corner: {value};"));
        (
            shape(&loaded, Density::Standard).search_corner,
            loaded.notes.len(),
        )
    };
    assert_eq!(corner("6"), (Corner::Pixels(6.), 0));
    assert_eq!(corner("auto"), (Corner::Auto, 0));
    assert_eq!(corner("round"), (Corner::Round, 0));
    assert_eq!(corner("99"), (Corner::Pixels(36.), 1));
    assert_eq!(corner("square"), (Corner::Round, 1));
    // The search field takes the rows' corner by name.
    let m = standard("chat_row.corner: 4; search.corner: chat_row.corner;");
    assert_eq!(m.search_corner, Corner::Pixels(4.));
}

#[test]
fn rows_with_sizes_of_their_own_follow_what_a_file_changes() {
    for base in BASES {
        let m = standard(&format!(
            "base: {base}; chat_row.height: 66; chat_row.photo: 40; chat_row.side_padding: 10;
            chat_row.name.text.size: 13; chat_row.name.text.weight: 700;
            chat_row.preview.text.size: 13; chat_row.online.size: 10;"
        ));
        for row in [m.contact_sizes(), m.saved_sizes()] {
            assert_eq!((row.height, row.photo, row.side_padding), (66., 40., 10.));
            assert_eq!((row.name.size, row.name.weight), (13., 700.));
            assert_eq!((row.preview.size, row.online), (13., 14.));
            // What the file leaves alone stays theirs.
            assert_eq!((row.time.size, row.gap), (12., 12.));
        }
        assert_eq!(m.result_sizes().name.weight, 700.);
        let m = standard(&format!("base: {base}; chat_row.name.text.size: 13;"));
        assert_eq!(m.contact_sizes().height, 56.);
        assert_eq!(m.result_sizes().name.weight, 500.);
    }
}
