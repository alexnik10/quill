//! The values of the bars and the folders: what grows to hold what, and what
//! Compact makes of them.

use super::*;

const BASES: [&str; 2] = ["classic", "floating"];

fn shape(body: &str, density: Density) -> Arc<Shape> {
    let loaded = Style::parse(format!("format: 1;\n{body}").as_bytes()).expect("used");
    loaded.style.at_full_width(density).clone()
}

fn standard(body: &str) -> Arc<Shape> {
    shape(body, Density::Standard)
}

/// A line of text at the font's own height, as it is laid out.
fn line(size: f32) -> f32 {
    (size * 1.618).round()
}

#[test]
fn a_bar_grows_to_hold_its_text_and_buttons() {
    for base in BASES {
        for text in [10., 14., 18.] {
            for press in [24., 32., 56.] {
                let shape = standard(&format!(
                    "base: {base}; header.height: 36; header.name.text.size: {text};
                    header.status.text.size: {text}; header.button.press_area: {press};
                    header.button.width: 24; pinned_bar.height: 33; pinned_bar.stripe: 16;
                    pinned_bar.label.text.size: {text}; pinned_bar.preview.text.size: {text};
                    pinned_bar.button.press_area: {press}; composer.height: 32;
                    composer.button.press_area: {press}; composer.button.width: 24;"
                ));
                let header = shape.header_sizes();
                let height = header.height.expect("given");
                assert!(height > 2. * line(text) && height > press, "{base} {text}");
                assert!(header.button.width >= press && header.button.beside() >= 0.);
                assert!(shape.pinned_bar_height > 2. * line(text));
                assert!(shape.pinned_bar_height > press);
                assert!(shape.composer_height >= press.max(32.));
                assert!(shape.composer_button().width >= press);
                let (above, below) = shape.composer_padding();
                assert!(above >= 0. && below >= 0.);
            }
        }
    }
}

#[test]
fn a_folder_holds_its_name_and_counter() {
    for base in BASES {
        for text in [10., 18.] {
            for counter in [8., 16.] {
                let shape = standard(&format!(
                    "base: {base}; folder_tabs.height: 24; folder_tabs.text.size: {text};
                    folder_counter.height: 12; folder_counter.text.size: {counter};
                    folder_tabs.mark.height: 6; folder_tabs.mark.corner: round;"
                ));
                let tabs = shape.tab_sizes();
                let height = tabs.height.expect("given");
                let count = shape.folder_counter();
                assert!(count.height >= counter * 1.2 - 0.01);
                assert!(height >= text * 1.25 + 6. && height >= count.height + 6.);
                assert_eq!(tabs.mark_radius(), 3.);
            }
        }
    }
}

#[test]
fn the_example_s_numbers_are_taken_as_they_are() {
    let shape = standard(
        "header.height: 54; header.name.text.size: 13; header.status.text.size: 13;
        header.button.width: 40; header.button.press_area: 40; pinned_bar.height: 49;
        pinned_bar.label.text.size: 13; pinned_bar.preview.text.size: 13;
        pinned_bar.button.press_area: 40; composer.height: 46;
        composer.button.press_area: 40; composer.button.width: 44; folder_tabs.height: 33;
        folder_tabs.text.size: 13; folder_counter.height: 17; folder_counter.text.size: 12;
        folder_tabs.mark.height: 3; channel_bar.height: 46;",
    );
    assert_eq!(shape.header_height, Some(54.));
    assert_eq!((shape.pinned_bar_height, shape.composer_height), (49., 46.));
    assert_eq!(shape.folder_tabs_height, Some(33.));
    assert_eq!(shape.composer_button().beside(), 2.);
    assert_eq!(shape.composer_padding(), (3., 3.));
    assert_eq!(
        (shape.folder_counter().height, shape.channel_bar_height),
        (17., 46.)
    );
}

/// `auto` is the lower one in Compact, so a number without a value for
/// Compact does not count there.
#[test]
fn a_height_counts_in_compact_only_when_it_is_named_there() {
    let names = [
        "header.height",
        "composer_bar.height",
        "bottom_bar.height",
        "folder_tabs.height",
        "folder_rail.item.height",
    ];
    let read = |shape: &Shape| {
        [
            shape.header_height,
            shape.composer_bar_height,
            shape.bottom_bar_height,
            shape.folder_tabs_height,
            shape.folder_rail_item_height,
        ]
    };
    for base in BASES {
        let plain: String = names.map(|name| format!("{name}: 64;")).concat();
        let named: String = names.map(|name| format!("{name}@compact: 60;")).concat();
        let plain = format!("base: {base}; {plain}");
        let named = format!("{plain} {named}");
        // Limits hold: a folder in the strip is at most 56 high.
        assert!(
            read(&standard(&plain))
                .iter()
                .all(|h| h.is_some_and(|h| h >= 56.))
        );
        assert_eq!(read(&shape(&plain, Density::Compact)), [None; 5]);
        let compact = read(&shape(&named, Density::Compact));
        assert!(
            compact.iter().all(|h| h.is_some_and(|h| h >= 56.)),
            "{compact:?}"
        );
    }
}

/// Every value reaches the sizes the bars are drawn with, on both bases.
#[test]
fn weights_corners_and_gaps_reach_the_bars() {
    for base in BASES {
        let shape = standard(&format!(
            "base: {base};
            header.name.text.weight: 700; header.button.corner: 5; header.gap: 9;
            pinned_bar.label.text.weight: 700; pinned_bar.button.corner: 6;
            folder_rail.icons.width: 60; folder_rail.item.text.size: 12;
            folder_rail.item.text.weight: 700; folder_rail.counter.ring: 3;
            folder_tabs.text.weight: 700; folder_counter.side_padding: 6;
            folder_counter.text.weight: 700; composer.button.corner: 7;
            composer.side_padding: 15; bottom_bar.action: bar;"
        ));
        let bold = 700.;
        let (header, pinned) = (shape.header_sizes(), shape.pinned_sizes());
        assert_eq!((header.name.weight, header.gap), (bold, 9.));
        assert_eq!(header.button.corner, Corner::Pixels(5.));
        assert_eq!(pinned.label.weight, bold);
        assert_eq!(pinned.button.corner, Corner::Pixels(6.));
        let (rail, tabs) = (shape.rail_sizes(), shape.tab_sizes());
        assert_eq!((rail.icons_width, rail.ring), (60., 3.));
        assert_eq!((rail.text.size, rail.text.weight), (12., bold));
        assert_eq!(tabs.text.weight, bold);
        let counter = shape.folder_counter();
        assert_eq!((counter.side, counter.text.weight), (6., bold));
        assert_eq!(shape.composer_button().corner, Corner::Pixels(7.));
        assert_eq!(shape.composer_side_padding, 15.);
        assert_eq!(shape.bottom_bar_action, BottomAction::Bar);
    }
}

/// A given line height holds the larger text of its bar, and the bar both
/// lines; the bases' own stay.
#[test]
fn a_given_line_holds_its_text_and_the_bar_its_lines() {
    let least = |size: f32| size * 8. / 7. - 0.01;
    for base in BASES {
        for density in [Density::Standard, Density::Compact] {
            let at = match density {
                Density::Standard => "",
                Density::Compact => "@compact",
            };
            for given in ["", "16"] {
                let lines = match given {
                    "" => String::new(),
                    line => format!(
                        "header.text.line_height{at}: {line}; pinned_bar.text.line_height{at}: {line};"
                    ),
                };
                for (header, pinned) in [
                    ("header.name.text.size", "pinned_bar.label.text.size"),
                    ("header.status.text.size", "pinned_bar.preview.text.size"),
                ] {
                    let shape = shape(
                        &format!(
                            "base: {base}; {lines} header.height{at}: 36; pinned_bar.height{at}: 33;
                            {header}{at}: 18; {pinned}{at}: 18;"
                        ),
                        density,
                    );
                    let bar = shape.header_sizes();
                    let Some(line) = bar.line_height else {
                        // The font's own, in Standard without a given one.
                        assert_eq!((given, at), ("", ""));
                        continue;
                    };
                    assert!(line >= least(18.), "{base} {at} {header}: {line}");
                    assert!(bar.height.expect("given") >= 2. * line + 1.);
                    let line = shape.pinned_sizes().line_height.expect("given");
                    assert!(line >= least(18.), "{base} {at} {pinned}: {line}");
                    assert!(shape.pinned_bar_height >= 2. * line + 1.);
                }
            }
        }
        let own = shape(&format!("base: {base};"), Density::Compact);
        assert_eq!(own.header_sizes().line_height, Some(18.));
        assert_eq!(own.pinned_sizes().line_height, Some(16.));
    }
}

/// A larger press area leaves the bars in the field's place alone.
#[test]
fn a_bar_in_the_field_s_place_reckons_without_the_field_s_buttons() {
    for base in BASES {
        let plain = standard(&format!("base: {base};"));
        assert_eq!(plain.in_field_place_padding(), plain.composer_padding());
        assert_eq!(plain.in_field_place_height(), None);
        let press = standard(&format!("base: {base}; composer.button.press_area: 40;"));
        assert_eq!(
            press.in_field_place_padding(),
            plain.in_field_place_padding()
        );
        let low = standard(&format!(
            "base: {base}; composer.height: 46; composer.button.press_area: 40;"
        ));
        assert_eq!(low.in_field_place_padding(), (7., 7.));
        assert_eq!(low.in_field_place_height(), Some(46.));
    }
}
