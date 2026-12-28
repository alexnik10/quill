//! Style files as people write them: broken, partial, out of bounds. The
//! table is the real one.

use super::*;

const HEAD: &str = "format: 1;\n";

fn parse(body: &str) -> Loaded {
    Style::parse(format!("{HEAD}{body}").as_bytes()).expect("the file is used")
}

/// Classic's look at a density of the style `body` gives.
fn lines(body: &str, density: Density) -> Arc<Shape> {
    let loaded = parse(body);
    loaded
        .style
        .shape(Situation::of(Look::Lines, density))
        .clone()
}

fn standard(body: &str) -> Arc<Shape> {
    lines(body, Density::Standard)
}

fn notes(body: &str) -> Vec<(Option<u32>, String)> {
    parse(body)
        .notes
        .iter()
        .map(|note| (note.line, note.to_string()))
        .collect()
}

fn refused(bytes: &[u8]) -> Refused {
    Style::parse(bytes).expect_err("the file is refused")
}

#[test]
fn a_missing_value_is_the_bases() {
    for base in [LayoutStyle::Classic, LayoutStyle::Floating] {
        let loaded = parse(&format!("base: {};", base.word()));
        assert_eq!(loaded.style, *Style::built_in(base));
        assert_eq!(loaded.notes, []);
    }
    assert_eq!(parse("").style.base(), LayoutStyle::Classic);
}

#[test]
fn a_value_is_set_and_the_rest_stays() {
    let shape = standard("chat_row.height: 62; controls.size: small; chat_row.text.gap: 1.5;");
    let mut wanted = Shape::built_in(shape.at);
    wanted.chat_row_height = 62.;
    wanted.controls = ControlSize::Small;
    wanted.chat_row_text_gap = 1.5;
    assert_eq!(*shape, wanted);
}

#[test]
fn an_unknown_value_is_noted_with_its_line_and_ignored() {
    let body = "\nchat_row.flavour: 3;\nchat_row.height@tiny: 40;";
    assert_eq!(
        notes(body),
        [
            (
                Some(3),
                "line 3: chat_row.flavour is not a value this Quill knows; ignored".into()
            ),
            (
                Some(4),
                "line 4: chat_row.height: @tiny is not a case this Quill knows; ignored".into()
            ),
        ]
    );
    assert_eq!(parse(body).style, *Style::built_in(LayoutStyle::Classic));
}

#[test]
fn the_wrong_kind_of_value_is_the_bases_and_noted() {
    for (body, name) in [
        ("chat_row.height: tall;", "chat_row.height"),
        ("chat_row.height: \"62\";", "chat_row.height"),
        ("chat_row.height: 62 62;", "chat_row.height"),
        ("chat_row.height: 62px;", "chat_row.height"),
        ("chat_row.height: ;", "chat_row.height"),
        ("chat_row.height: auto;", "chat_row.height"),
        ("chat_row.height: nan;", "chat_row.height"),
        ("chat_row.height: inf;", "chat_row.height"),
        ("chat_row.height: 1e2;", "chat_row.height"),
        ("chat_row.height: 1.2.3;", "chat_row.height"),
        ("chat_row.height: controls.size;", "chat_row.height"),
        ("chat_row.height: #ff0000;", "chat_row.height"),
        ("controls.size: huge;", "controls.size"),
        ("controls.size: 3;", "controls.size"),
        ("base: compact;", "base"),
        ("name: Mine;", "name"),
    ] {
        let loaded = parse(body);
        assert_eq!(
            loaded.style,
            *Style::built_in(LayoutStyle::Classic),
            "{body}"
        );
        let [note] = loaded.notes.as_slice() else {
            panic!("{body}: {:?}", loaded.notes);
        };
        assert_eq!((note.line, note.name.as_str()), (Some(2), name), "{body}");
        assert!(matches!(note.kind, NoteKind::WrongKind { .. }), "{body}");
    }
}

#[test]
fn outside_the_limits_the_nearest_allowed_value_is_used() {
    let long = format!("search.height: {};", "9".repeat(200));
    for (body, height) in [
        ("search.height: 3;", 24.),
        ("search.height: -10;", 24.),
        ("search.height: 300;", 56.),
        (long.as_str(), 56.),
    ] {
        assert_eq!(standard(body).search_height, height, "{body}");
        assert_eq!(
            notes(body),
            [(
                Some(2),
                format!("line 2: search.height takes a number, 24 to 56; used {height}")
            )]
        );
    }
}

#[test]
fn a_reference_takes_the_other_value_in_every_case() {
    let body =
        "topic_row.height: chat_row.height; chat_row.height: 62; chat_row.height@compact: 44;";
    assert_eq!(standard(body).topic_row_height, 62.);
    assert_eq!(lines(body, Density::Compact).topic_row_height, 44.);
    // A value the file leaves out can be referred to as well.
    assert_eq!(
        standard("search.height: chat_row.photo;").search_height,
        46.
    );
}

#[test]
fn a_reference_keeps_its_own_limits() {
    let body = "search.height: chat_row.height; chat_row.height: 100;";
    assert_eq!(standard(body).search_height, 56.);
    assert_eq!(
        notes(body),
        [(
            Some(2),
            "line 2: search.height takes a number, 24 to 56; used 56".into()
        )]
    );
}

#[test]
fn a_reference_to_nothing_is_the_bases_and_noted() {
    let body = "search.height: chat_row.nothing;";
    assert_eq!(standard(body).search_height, 40.);
    assert_eq!(notes(body)[0].0, Some(2));
}

#[test]
fn a_circle_gives_each_the_bases_value_and_notes_each() {
    let body = "chat_row.height: topic_row.height;
        topic_row.height: chat_row.height;
        search.height: search.height;
        chat_row.photo: topic_row.height;";
    let shape = standard(body);
    assert_eq!(shape.chat_row_height, 64.);
    assert_eq!(shape.topic_row_height, 64.);
    assert_eq!(shape.search_height, 40.);
    // Leads into the circle without being part of it.
    assert_eq!(shape.chat_row_photo, 64.);
    let circles: Vec<_> = parse(body)
        .notes
        .iter()
        .filter(|note| note.kind == NoteKind::Circle)
        .map(|note| note.line)
        .collect();
    assert_eq!(circles, [Some(2), Some(3), Some(4)]);
}

#[test]
fn references_stop_after_eight_steps() {
    let names = [
        "chat_list.side_padding",
        "sidebar.vertical_padding",
        "sidebar.gap",
        "chat_row.side_padding",
        "chat_row.gap",
        "header.side_padding",
        "header.vertical_padding",
        "composer.gap",
        "message.gap",
        "message.run_gap",
    ];
    let mut body = String::new();
    for pair in names.windows(2) {
        body.push_str(&format!("{}: {};\n", pair[0], pair[1]));
    }
    body.push_str("message.run_gap: 20;");
    let shape = standard(&body);
    assert_eq!(shape.sidebar_vertical_padding, 20., "eight steps");
    assert_eq!(shape.chat_list_side_padding, 12., "nine steps");
    let long: Vec<_> = parse(&body)
        .notes
        .into_iter()
        .filter(|note| note.kind == NoteKind::TooManySteps)
        .map(|note| note.name)
        .collect();
    assert_eq!(long, ["chat_list.side_padding"]);
}

#[test]
fn compact_never_makes_a_value_larger_unless_the_file_says_so() {
    let compact = |body: &str| lines(body, Density::Compact).chat_row_height;
    assert_eq!(compact(""), 40.);
    assert_eq!(compact("chat_row.height: 100;"), 40.);
    assert_eq!(compact("chat_row.height: 39;"), 39.);
    assert_eq!(compact("chat_row.height@compact: 50;"), 50.);
    assert_eq!(
        standard("chat_row.height@compact: 50;").chat_row_height,
        64.
    );
    // Line height: the base's Compact number beats the font's own.
    let line = |body: &str| lines(body, Density::Compact).chat_row_line_height;
    assert_eq!(line("chat_row.text.line_height: 24;"), Some(18.));
    assert_eq!(line("chat_row.text.line_height@compact: auto;"), None);
    // A choice follows the base where the base itself changes.
    let controls = |body: &str| lines(body, Density::Compact).controls;
    assert_eq!(controls("controls.size: small;"), ControlSize::Small);
    assert_eq!(
        controls("controls.size@compact: medium; title_bar.height@compact: 34;"),
        ControlSize::Medium
    );
}

#[test]
fn the_values_of_cards_need_the_floating_base() {
    let body = "card.margin: 8;";
    assert_eq!(
        notes(body),
        [(
            Some(2),
            "line 2: card.margin works only with \"base: floating;\"; ignored".into()
        )]
    );
    let floating = parse("base: floating; card.margin: 8;");
    let shape = |look| floating.style.shape(Situation::of(look, Density::Standard));
    assert_eq!(shape(Look::Cards).card_margin, 8.);
    assert_eq!(shape(Look::Lines).card_margin, 0., "too narrow for cards");
    assert_eq!(floating.notes, []);
}

#[test]
fn a_narrow_floating_window_takes_the_files_values() {
    let loaded = parse("base: floating; chat_row.height: 60;");
    for look in [Look::Lines, Look::Cards] {
        let shape = loaded.style.shape(Situation::of(look, Density::Standard));
        assert_eq!(shape.chat_row_height, 60.);
    }
}

#[test]
fn the_later_of_two_entries_counts() {
    let body = "search.height: 30;\nsearch.height: 34;";
    assert_eq!(standard(body).search_height, 34.);
    assert_eq!(
        notes(body),
        [(
            Some(2),
            "line 2: search.height is set again further down; this one is ignored".into()
        )]
    );
}

#[test]
fn classic_and_floating_written_out_load_as_themselves() {
    for base in [LayoutStyle::Classic, LayoutStyle::Floating] {
        let built_in = Style::built_in(base);
        let text = built_in.to_file("Mine");
        let loaded = Style::parse(text.as_bytes()).expect("the example is used");
        assert_eq!(loaded.notes, [], "{text}");
        assert_eq!(loaded.style, *built_in);
        assert_eq!(loaded.style.name(), Some("Mine"));
        // And draws the same at a scale that rounds.
        for at in Situation::ALL {
            assert_eq!(loaded.style.shape_at_scale(at, 1.25), *built_in.shape(at));
        }
    }
}

#[test]
fn any_style_written_out_loads_as_itself() {
    let loaded = parse(
        "base: floating; chat_row.height: 90; chat_row.height@compact: 52;
        controls.size: small; header.text.line_height: 21.25; card.corner: 0.5;",
    );
    let again = Style::parse(loaded.style.to_file("A \"quoted\" name").as_bytes());
    let again = again.expect("used");
    for density in [Density::Standard, Density::Compact] {
        let at = Situation::of(Look::Cards, density);
        assert_eq!(again.style.shape(at), loaded.style.shape(at));
    }
}

#[test]
fn a_file_that_is_no_style_is_refused() {
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    assert_eq!(refused(png), Refused::NotText);
    assert_eq!(refused(b"PK\x03\x04\0\0"), Refused::NotText);
    // UTF-16, as some Windows tools save.
    assert_eq!(refused(b"\xFF\xFEf\0o\0"), Refused::NotText);
    assert_eq!(refused(b""), Refused::NoFormat);
    assert_eq!(refused(b"chat_row.height: 62;"), Refused::NoFormat);
    assert_eq!(refused(b"format: one;"), Refused::NoFormat);
    assert_eq!(refused(b"format: 0;"), Refused::NoFormat);
    let large = vec![b' '; FILE_LIMIT + 1];
    assert_eq!(refused(&large), Refused::TooLarge);
    // Every line counts, the head's too.
    for line in ["a.b: 1;\n", "base: tiny;\n", "name: Mine;\n"] {
        let many = format!("{HEAD}{}", line.repeat(4000));
        assert_eq!(refused(many.as_bytes()), Refused::TooManyEntries, "{line}");
        let most = format!("{HEAD}{}", line.repeat(3999));
        assert!(Style::parse(most.as_bytes()).is_ok(), "{line}");
    }
}

#[test]
fn a_newer_format_is_refused_whatever_follows() {
    assert_eq!(
        refused(b"format: 2;\n{ new : [syntax] }"),
        Refused::NewerFormat
    );
    assert_eq!(refused(b"format: 2; /* open"), Refused::NewerFormat);
}

#[test]
fn a_syntax_error_is_refused_with_its_line() {
    let line = |text: &str| match refused(format!("{HEAD}{text}").as_bytes()) {
        Refused::Syntax { line, .. } => line,
        other => panic!("{text}: {other}"),
    };
    assert_eq!(line("search.height 30;"), 2);
    assert_eq!(line("\nsearch.height: 30\nsidebar.gap: 4;"), 3);
    assert_eq!(line("search.height: 30;\nsidebar.g"), 3);
    assert_eq!(line("search.height: 30;\n\n/* never closed"), 4);
    assert_eq!(line("name: \"open;\n"), 2);
    assert_eq!(line("}"), 2);
    // A quoted value without its `;` does not take the next line with it.
    assert_eq!(line("\nname: \"x\"\nbase: floating;"), 3);
    assert_eq!(line("name: \"x\\\"y\" base: floating;"), 2);
    assert_eq!(line("name: \"x;\nbase: floating;"), 2);
}

#[test]
fn quoted_text_may_hold_what_ends_a_value() {
    let loaded = parse("author: \"a: b; c\"; name: \"Mine\" ;");
    assert_eq!(loaded.notes, []);
    assert_eq!(loaded.style.name(), Some("Mine"));
}

#[test]
fn a_byte_order_mark_and_windows_lines_are_read() {
    let loaded = Style::parse(b"\xEF\xBB\xBFformat: 1;\r\nsearch.height: 30;\r\n").expect("used");
    let shape = loaded.style.at_full_width(Density::Standard).clone();
    assert_eq!(shape.search_height, 30.);
}

#[test]
fn names_are_cleaned_before_anyone_sees_them() {
    let loaded = parse("name: \"../../etc/passwd\";");
    assert_eq!(loaded.style.name(), Some("etcpasswd"));
}

#[test]
fn the_report_names_the_file_and_not_its_folder() {
    let path = std::path::Path::new("/home/someone/mine.quill-style");
    assert_eq!(report(path, Ok(&[])), None);
    let loaded = parse("a.b: 1;");
    assert_eq!(
        report(path, Ok(&loaded.notes)).as_deref(),
        Some(
            "Style file mine.quill-style:\n  line 2: a.b is not a value this Quill knows; ignored"
        )
    );
    assert_eq!(
        report(path, Err(&Refused::NewerFormat)).as_deref(),
        Some("Style file mine.quill-style is not used: it was made for a newer Quill")
    );
    let many = parse(&"a.b: 1;\n".repeat(200));
    let text = report(path, Ok(&many.notes)).unwrap_or_default();
    assert!(text.ends_with("and 150 more"), "{text}");
}

#[test]
fn a_font_that_is_not_there_has_its_note() {
    let note = Note {
        line: Some(4),
        name: "font.family".into(),
        kind: NoteKind::FontNotInstalled {
            font: "Open Sans".into(),
        },
    };
    assert_eq!(
        note.to_string(),
        "line 4: font.family: font not installed: Open Sans"
    );
}

// Rules between values.

fn adjusted(body: &str) -> Vec<(Option<u32>, String)> {
    parse(body)
        .notes
        .into_iter()
        .filter(|note| matches!(note.kind, NoteKind::Adjusted { .. }))
        .map(|note| (note.line, note.name))
        .collect()
}

#[test]
fn containers_grow_and_the_note_names_the_line_that_asked() {
    for (body, read, wanted, name) in [
        (
            "chat_row.photo: 72;",
            (|s: &Shape| s.chat_row_height) as fn(&Shape) -> f32,
            72.,
            "chat_row.height",
        ),
        (
            "archive_row.photo: 70;",
            |s| s.chat_row_height,
            70.,
            "chat_row.height",
        ),
        (
            "chat_row.text.line_height: 32;",
            |s| s.chat_row_height,
            66.,
            "chat_row.height",
        ),
        (
            "topic_row.photo: 72;",
            |s| s.topic_row_height,
            72.,
            "topic_row.height",
        ),
        (
            "pinned_bar.stripe: 60;",
            |s| s.pinned_bar_height,
            61.,
            "pinned_bar.height",
        ),
        (
            "pinned_bar.text.line_height: 30;",
            |s| s.pinned_bar_height,
            61.,
            "pinned_bar.height",
        ),
        (
            "title_bar.height: 24;",
            |s| s.title_bar_height,
            32.,
            "title_bar.height",
        ),
    ] {
        assert_eq!(read(&standard(body)), wanted, "{body}");
        assert!(
            adjusted(body).contains(&(Some(2), name.to_string())),
            "{body}: {:?}",
            notes(body)
        );
    }
    let compact = "controls.size@compact: medium;";
    assert_eq!(lines(compact, Density::Compact).title_bar_height, 32.);
    assert_eq!(adjusted(compact), [(Some(2), "title_bar.height".into())]);
}

#[test]
fn a_row_holds_the_unread_count() {
    let body = "chat_row.height: 32; chat_row.photo: 24; chat_row.text.gap: 0;
        chat_row.text.line_height: 16;";
    // A title of 16 over a count of 20.
    assert_eq!(standard(body).chat_row_height, 36.);
}

#[test]
fn a_third_line_of_text_always_fits() {
    let body = "chat_row.height: 48; chat_row.extra_line: 12; chat_row.text.line_height: 22;";
    let shape = standard(body);
    // Three lines of 22 and two gaps of 2.
    assert_eq!(shape.chat_row_height + shape.chat_row_extra_line, 70.);
}

#[test]
fn the_archive_picture_follows_a_smaller_chat_picture() {
    assert_eq!(standard("chat_row.photo: 30;").archive_row_photo, 30.);
    let both = "chat_row.photo: 30; archive_row.photo: 40;";
    assert_eq!(standard(both).archive_row_photo, 40.);
}

#[test]
fn the_rules_leave_the_built_in_styles_alone() {
    for at in Situation::ALL {
        let mut shape = Shape::built_in(at);
        resolve::settle_silently(&mut shape, None);
        assert_eq!(shape, Shape::built_in(at));
    }
}

/// Every token at an end of its limits, as a file.
fn extreme(least: bool) -> String {
    let mut body = String::new();
    for token in Shape::TOKENS {
        if token.only.is_some() {
            continue;
        }
        if let Some(value) = token.kind.extreme(least) {
            body.push_str(&format!("{}: {};\n", token.name, value.written()));
            body.push_str(&format!("{}@compact: {};\n", token.name, value.written()));
        }
    }
    body
}

/// Title bar, header, pinned bar and message field leave room for a few
/// messages in the smallest window (380 x 480) at the largest values, so no
/// rule has to take them back.
#[test]
fn the_largest_bars_leave_room_in_the_smallest_window() {
    let shape = standard(&extreme(false));
    let header =
        shape.controls.icon_button().max(2. * 32.) + 2. * shape.header_vertical_padding + 1.;
    let bars = shape.title_bar_height + header + shape.pinned_bar_height + shape.composer_height;
    assert!(480. - bars >= 150., "{bars}");
}

#[test]
fn everything_clickable_is_at_least_24_high_at_the_smallest_values() {
    let shape = standard(&extreme(true));
    for (name, height) in [
        ("chat row", shape.chat_row_height),
        ("topic row", shape.topic_row_height),
        ("search field", shape.search_height),
        ("search result", shape.search_result_photo),
        ("frequent contact", shape.frequent_contact_photo),
        ("button", shape.controls.icon_button()),
        ("message field", shape.composer_height),
        ("channel bar", shape.channel_bar_height),
    ] {
        assert!(height >= 24., "{name}: {height}");
    }
}

// Whole device pixels.

#[test]
fn a_files_lengths_are_whole_device_pixels_and_the_bases_are_not_touched() {
    let loaded = parse("chat_row.height: 62; search.height: 35; sidebar.gap: 0; message.gap: 0.2;");
    let at = Situation::of(Look::Lines, Density::Standard);
    let shape = loaded.style.shape_at_scale(at, 1.25);
    let device = |length: f32| length * 1.25;
    // 77.5 and 43.75 device pixels; GPUI takes a half down, and so does this.
    assert_eq!(device(shape.chat_row_height), 77.);
    assert_eq!(device(shape.search_height), 44.);
    assert_eq!(shape.sidebar_gap, 0., "nothing stays nothing");
    assert_eq!(device(shape.message_gap), 1., "something never vanishes");
    // Classic's 34 is 42.5 device pixels and stays so.
    assert_eq!(shape.title_bar_height, 34.);
    // At a whole scale nothing changes but the scale it was made for.
    let whole = loaded.style.shape_at_scale(at, 1.);
    assert_eq!(whole.chat_row_height, 62.);
}

#[test]
fn a_bar_is_exactly_as_high_as_its_file_says() {
    let loaded = parse("composer.height: 46; pinned_bar.height: 49;");
    let at = Situation::of(Look::Lines, Density::Standard);
    let shape = loaded.style.shape_at_scale(at, 1.25);
    let (above, below) = shape.composer_padding();
    // 46 is 57.5, so 57 device pixels around 40 of content.
    assert_eq!((above * 1.25, below * 1.25), (8., 9.));
    let shape = loaded.style.shape_at_scale(at, 1.);
    assert_eq!(shape.composer_padding(), (7., 7.));
    assert_eq!(shape.pinned_bar_padding(), (3., 3.));
}

/// Rows, bars and what is added up from them are whole at every scale, and
/// still hold what is in them.
#[test]
fn what_a_file_changes_adds_up_in_whole_device_pixels() {
    let files = [
        "chat_row.height: 62;",
        "chat_row.photo: 40; chat_row.height: 44;",
        // The rules alone move the row, and only once the photo is rounded up.
        "chat_row.photo: 64;",
        "chat_row.photo: 63.7; chat_row.gap: 9;",
        "chat_row.extra_line: 21;",
        "chat_row.tags: 27;",
        "chat_row.text.gap: 5; chat_row.text.line_height: 21.3;",
        "topic_row.photo: 65; topic_row.height: 33;",
        "title_bar.height: 25; pinned_bar.height: 33;",
        "pinned_bar.text.line_height: 23.4; chat_row.height: 45.1;",
        "chat_row.height: 32; chat_row.photo: 24; chat_row.text.gap: 0; chat_row.text.line_height: 16;",
        "base: floating; chat_row.height: 62; search.height: 35;",
        "base: floating; chat_row.photo: 71.9;",
    ];
    let scales = [0.75, 0.8, 0.85, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2.];
    let rows_of = |shape: &Shape| {
        [(2, false), (3, false), (2, true), (3, true)]
            .map(|(lines, tags)| crate::chatlist_style::chat_row_height_px(tags, lines, shape))
    };
    for file in files {
        let loaded = parse(file);
        for at in Situation::ALL {
            let base = Shape::built_in(at);
            for scale in scales {
                let shape = loaded.style.shape_at_scale(at, scale);
                let whole = |length: f32, what: &str| {
                    let device = length * scale;
                    assert!(
                        (device - device.round()).abs() < 1e-3,
                        "{file} {at:?} at {scale}: {what} is {device}"
                    );
                };
                // Untouched rows stay as they are, whole or not.
                if rows_of(&shape) != rows_of(&base) {
                    for row in rows_of(&shape) {
                        whole(row, "a row");
                    }
                }
                for (what, height, own) in [
                    ("topic row", shape.topic_row_height, base.topic_row_height),
                    ("title bar", shape.title_bar_height, base.title_bar_height),
                    (
                        "pinned bar",
                        shape.pinned_bar_height,
                        base.pinned_bar_height,
                    ),
                ] {
                    if height != own {
                        whole(height, what);
                    }
                }
                // Another pass of the rules finds nothing to raise.
                let mut again = Shape::clone(&shape);
                resolve::settle_silently(&mut again, None);
                assert_eq!(again, *shape, "{file} {at:?} at {scale}");
            }
        }
    }
}

/// Many rows added up stay where the list draws them: it rounds each one.
#[test]
fn a_hundred_rows_do_not_drift() {
    let loaded = parse("chat_row.photo: 40; chat_row.height: 44;");
    let at = Situation::of(Look::Lines, Density::Standard);
    let shape = loaded.style.shape_at_scale(at, 2.);
    // The text needs 44.7, so 90 device pixels hold it.
    assert_eq!(shape.chat_row_height * 2., 90.);
    let drawn = 100. * value::device_pixels(shape.chat_row_height, 2.);
    assert_eq!(100. * shape.chat_row_height * 2., drawn);
}

#[test]
fn only_values_next_to_the_bases_hold_in_a_narrow_floating_window() {
    for (height, narrow) in [(71., 71.), (72., 64.), (73., 73.)] {
        let loaded = parse(&format!("base: floating; chat_row.height: {height};"));
        let at = Situation::of(Look::Lines, Density::Standard);
        assert_eq!(loaded.style.shape(at).chat_row_height, narrow);
    }
}

#[test]
fn a_scale_that_is_no_scale_changes_nothing() {
    let loaded = parse("chat_row.height: 62.4;");
    let at = Situation::of(Look::Lines, Density::Standard);
    for scale in [0., -1., f32::NAN, f32::INFINITY] {
        assert_eq!(
            loaded.style.shape_at_scale(at, scale),
            *loaded.style.shape(at)
        );
    }
}

// Whatever the bytes.

/// A small fixed-seed generator (xorshift), so a failure repeats.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap_or(0)
    }
}

/// Loading never panics, and what is loaded is a usable style.
fn check_usable(bytes: &[u8]) {
    let Ok(loaded) = Style::parse(bytes) else {
        return;
    };
    for at in Situation::ALL {
        for scale in [1., 1.25, 1.5, 3.3] {
            let shape = loaded.style.shape_at_scale(at, scale);
            for token in Shape::TOKENS {
                let value = (token.read)(&shape);
                if let value::Value::Number(number) = value {
                    assert!(number.is_finite() && number >= 0., "{}", token.name);
                }
            }
            assert!(shape.chat_row_height >= shape.chat_row_photo - 0.01);
        }
    }
    let _ = super::notes::listed(&loaded.notes);
}

#[test]
fn random_bytes_never_panic() {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    for _ in 0..2000 {
        let length = dice.roll(200);
        let mut bytes = if dice.roll(2) == 0 {
            HEAD.as_bytes().to_vec()
        } else {
            Vec::new()
        };
        bytes.extend((0..length).map(|_| u8::try_from(dice.roll(256)).unwrap_or(0)));
        check_usable(&bytes);
    }
}

#[test]
fn a_file_cut_off_anywhere_never_panics() {
    let text = Style::built_in(LayoutStyle::Floating).to_file("Cut");
    let bytes = text.as_bytes();
    // Every place in the first part, then every seventh.
    let cuts = (0..600.min(bytes.len())).chain((600..bytes.len()).step_by(7));
    for cut in cuts {
        check_usable(&bytes[..cut]);
    }
}

#[test]
fn a_file_put_together_at_random_never_panics() {
    let names: Vec<&str> = Shape::TOKENS.iter().map(|token| token.name).collect();
    let values = [
        "0", "-5", "62", "99999", "0.0001", "auto", "small", "medium", "\"x\"", "1 2 3 4", "13 18",
        "", "/* */", "nan",
    ];
    let mut dice = Dice(0xD1B5_4A32_D192_ED03);
    for _ in 0..1000 {
        let mut text = String::from(HEAD);
        if dice.roll(2) == 0 {
            text.push_str("base: floating;");
        }
        for _ in 0..dice.roll(40) {
            let name = names[dice.roll(names.len())];
            let case = ["", "@compact", "@", "@@"][dice.roll(4)];
            let value = if dice.roll(2) == 0 {
                values[dice.roll(values.len())]
            } else {
                names[dice.roll(names.len())]
            };
            text.push_str(&format!("{name}{case}: {value};\n"));
        }
        check_usable(text.as_bytes());
    }
}

// The table itself.

#[test]
fn every_token_can_be_trusted() {
    let mut seen = std::collections::HashSet::new();
    for token in Shape::TOKENS {
        for name in std::iter::once(&token.name).chain(token.old_names) {
            assert!(name.contains('.') && name.len() <= 64, "{name}");
            assert!(seen.insert(*name), "{name} is there twice");
        }
        assert!(!token.help.concat().trim().is_empty(), "{}", token.name);
        assert!(!token.since.is_empty());
        for at in Situation::ALL {
            if token.only.is_some_and(|only| only.widest_look() != at.look) {
                continue;
            }
            let value = (token.read)(&Shape::built_in(at));
            assert_eq!(
                token.kind.hold(&value).as_ref(),
                Some(&value),
                "{} is outside its own limits",
                token.name
            );
        }
    }
}

/// The page for people who write styles is made from the table. To renew it:
/// `QUILL_WRITE_STYLE_DOCS=1 cargo test --lib style::file_tests::the_page`.
#[test]
fn the_page_for_authors_is_current() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/style-files.md");
    let page = std::fs::read_to_string(path).expect("docs/style-files.md");
    // A checkout on Windows may have other line ends.
    let page = page.replace("\r\n", "\n");
    let (begin, end) = ("<!-- values begin -->\n", "<!-- values end -->");
    let (before, rest) = page.split_once(begin).expect("the begin mark");
    let (_, after) = rest.split_once(end).expect("the end mark");
    let current = format!("{before}{begin}{}{end}{after}", Style::value_list());
    if std::env::var_os("QUILL_WRITE_STYLE_DOCS").is_some() {
        std::fs::write(path, &current).expect("written");
    } else {
        assert!(page == current, "docs/style-files.md is out of date");
    }
    // Its examples work as printed, on either base.
    let examples: Vec<&str> = page
        .split("```text\n")
        .filter_map(|block| block.split("```").next())
        .filter(|block| block.starts_with("format: 1;"))
        .collect();
    assert_eq!(examples.len(), 8);
    for example in examples {
        for base in [LayoutStyle::Classic, LayoutStyle::Floating] {
            let example = example.replace("base: classic;", &format!("base: {};", base.word()));
            let loaded = Style::parse(example.as_bytes()).expect("the example is used");
            assert_eq!(loaded.notes, [], "{base:?}");
            assert!(loaded.style != *Style::built_in(base));
        }
    }
}

// On disk.

#[test]
fn only_a_plain_file_of_a_fair_size_is_read() {
    let dir = crate::scratch::process_dir("quill-style-read");
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("mine.quill-style");
    assert!(matches!(read(&path), Err(Refused::Gone)));
    assert_eq!(read(&dir), Err(Refused::NotAFile));
    std::fs::write(&path, vec![b' '; FILE_LIMIT + 1]).expect("write");
    assert_eq!(read(&path), Err(Refused::TooLarge));
    std::fs::write(&path, "format: 1; search.height: 30;").expect("write");
    let loaded = load(&path).expect("used");
    assert_eq!(
        loaded.style.at_full_width(Density::Standard).search_height,
        30.
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_name_is_cleaned_and_cut_before_it_is_shown() {
    use super::load::shown_file_name;
    let shown = |name: &str| shown_file_name(&std::path::PathBuf::from(name));
    assert_eq!(shown("/some/where/flat.quill-style"), "flat.quill-style");
    assert_eq!(shown("a\u{202e}elyts\u{2066}\n\u{200b}.txt"), "aelyts.txt");
    let long = shown(&format!("{}.quill-style", "x".repeat(200)));
    assert_eq!(long.chars().count(), 48);
    assert!(long.starts_with("xxx") && long.contains('…'), "{long}");
    assert!(long.ends_with(".quill-style"), "{long}");
    // One that reads from right to left does not turn the sentence around.
    assert_eq!(shown("סגנון"), "\u{2068}סגנון\u{2069}");
}
