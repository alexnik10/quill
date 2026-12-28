//! The values of a message and of a menu: what the rules do when they ask
//! for more room than there is, and how the user's text size counts.

use super::*;

const BASES: [&str; 2] = ["classic", "floating"];

fn shape(body: &str, density: Density) -> Arc<Shape> {
    let loaded = Style::parse(format!("format: 1;\n{body}").as_bytes()).expect("used");
    loaded.style.at_full_width(density).clone()
}

fn standard(body: &str) -> Arc<Shape> {
    shape(body, Density::Standard)
}

#[test]
fn a_line_holds_its_text_and_the_time_at_every_size() {
    for base in BASES {
        for text in [12., 14., 20.] {
            for time in [10., 12., 16.] {
                for line in ["auto", "14", "18", "40"] {
                    let shape = standard(&format!(
                        "base: {base}; message.text.size: {text}; message.time.text.size: {time};
                        message.text.line_height: {line};"
                    ));
                    for setting in [12., 14., 20.] {
                        let sizes = shape.bubble_sizes(setting);
                        let drawn = sizes.font * sizes.line;
                        assert!(sizes.font >= 12.);
                        assert!(drawn >= sizes.font * 1.19, "{base} {text} {line}: {drawn}");
                        // The time does not grow with the setting.
                        assert_eq!(sizes.time, time);
                        if setting >= 14. {
                            assert!(drawn >= time * 1.19, "{base} {text} {time} {line}");
                        }
                    }
                }
            }
        }
    }
}

/// 13 with lines of 18 at the setting's 14; the setting scales both.
#[test]
fn the_text_size_setting_scales_the_file_s_text() {
    let shape = standard("message.text.size: 13; message.text.line_height: 18;");
    for (setting, font, line) in [(14., 13., 18.), (20., 18.57, 25.7), (12., 12., 16.6)] {
        let sizes = shape.bubble_sizes(setting);
        assert!(
            (sizes.font - font).abs() < 0.01,
            "{setting}: {}",
            sizes.font
        );
        let drawn = sizes.font * sizes.line;
        assert!((drawn - line).abs() < 0.1, "{setting}: {drawn}");
    }
    // The name goes with it, the time and a reply's text do not.
    let (small, large) = (shape.bubble_sizes(14.), shape.bubble_sizes(20.));
    assert!(large.name.size > small.name.size);
    assert_eq!(
        (large.time, large.reply.text),
        (small.time, small.reply.text)
    );
}

#[test]
fn text_stays_clear_of_round_corners_and_tails_of_the_edge() {
    for base in BASES {
        for density in [Density::Standard, Density::Compact] {
            for corner in [0., 16., 30.] {
                for (tail, which) in [(2., "bubble.corner"), (16., "bubble.small_corner")] {
                    let shape = shape(
                        &format!(
                            "base: {base}; {which}: {corner}; bubble.side_padding: 4;
                            bubble.vertical_padding: 3; bubble.tail: last_in_run;
                            bubble.tail.width: {tail}; message.side_margin: 4;"
                        ),
                        density,
                    );
                    let sizes = shape.bubble_sizes(14.);
                    // Where a round corner crosses its own diagonal.
                    let inside = corner * (1. - std::f32::consts::FRAC_1_SQRT_2);
                    assert!(sizes.side >= inside - 0.05 && sizes.vertical >= inside - 0.05);
                    // Compact's tail is the smaller of the file's and the base's.
                    let tail = sizes.tail.expect("a tail").width;
                    assert!(sizes.margin >= tail + 2.);
                    assert!(8. + sizes.beyond_photo_gap() >= tail + 2.);
                }
            }
        }
    }
    // Without a tail the margin is the file's.
    let plain = standard("bubble.tail.width: 16; message.side_margin: 4;").bubble_sizes(14.);
    assert_eq!((plain.margin, plain.tail), (4., None));
}

#[test]
fn a_menu_row_holds_its_icon_and_its_text() {
    for base in BASES {
        for text in ["10", "14", "20"] {
            for (icon, left) in [("4", "24"), ("40", "24"), ("15", "54")] {
                let Ok(loaded) = Style::parse(
                    format!(
                        "format: 1; base: {base}; menu.row.height: 24; menu.row.text.size: {text};
                        menu.row.icon.left: {icon}; menu.row.text.left: {left};
                        menu.side_padding: 10;"
                    )
                    .as_bytes(),
                ) else {
                    panic!("used");
                };
                let menu = loaded.style.at_full_width(Density::Standard).menu_sizes();
                let height = menu.row_height.expect("given");
                assert!(height >= menu.text * 1.6 + 2. * menu.row_vertical() - 0.1);
                assert!(menu.row_gap() >= 4.);
            }
        }
    }
    // As asked where there is room.
    let menu = standard(
        "menu.side_padding: 0; menu.row.height: 33; menu.row.text.size: 13;
        menu.row.icon.left: 15; menu.row.text.left: 54;",
    )
    .menu_sizes();
    assert_eq!((menu.row_height, menu.row_side()), (Some(33.), 15.));
    assert_eq!(menu.row_side() + 16. + menu.row_gap(), 54.);
}

/// A file that spells out the base's own numbers is the base.
#[test]
fn the_base_s_own_numbers_change_nothing() {
    for base in BASES {
        let own = "message.text.size: 14; message.time.text.size: 12; bubble.side_padding: 13;
            bubble.vertical_padding: 9; bubble.small_corner: 5; bubble.tail: none;
            bubble.small_corner.where: always_below; reply.line.width: 2;
            reply.padding: 4 8 4 10; menu.row.text.size: 14; menu.divider.gap: 4;";
        for density in [Density::Standard, Density::Compact] {
            let written = shape(&format!("base: {base}; {own}"), density);
            let plain = shape(&format!("base: {base};"), density);
            for setting in [12., 14., 17., 20.] {
                assert_eq!(written.bubble_sizes(setting), plain.bubble_sizes(setting));
            }
            assert_eq!(written.menu_sizes(), plain.menu_sizes());
        }
    }
}

/// The bases have the time under an album at the bubble's edge; in a bubble
/// with other corners or paddings it would be in the curve.
#[test]
fn the_time_under_a_picture_keeps_clear_of_a_file_s_corners() {
    let sizes = |body: &str| standard(body).bubble_sizes(14.);
    assert_eq!(sizes("").time_place_under_picture(false), (0., 0.));
    for body in ["bubble.corner: 30;", "bubble.side_padding: 11;"] {
        let sizes = sizes(body);
        assert_eq!(
            sizes.time_place_under_picture(false),
            sizes.time_place(false)
        );
    }
}

/// With its own size of the text or the time a file always has the time as it
/// is drawn, with a space before it; the bases only where it is too long.
#[test]
fn a_file_s_own_time_is_measured() {
    let sizes = |body: &str| standard(body).bubble_sizes(14.);
    for body in ["message.text.size: 13;", "message.time.text.size: 13;"] {
        assert_eq!(sizes(body).time_room(46., 200.), 208., "{body}");
        assert_eq!(sizes(body).time_room(46., 45.), 53., "{body}");
        assert!(sizes(body).time_room(46., 10.) >= 46., "{body}");
        assert_eq!(sizes(body).least_picture_with_time(53., 45., 32.), 85.);
    }
    for body in ["bubble.side_padding: 20;", "bubble.corner: 9;"] {
        assert_eq!(sizes(body).time_room(46., 45.), 46., "{body}");
        assert_eq!(sizes(body).least_picture_with_time(46., 30., 32.), 70.);
    }
}

/// Without a bubble there is no padding for the time to stand in.
#[test]
fn without_a_bubble_the_time_keeps_the_base_s_place() {
    for base in BASES {
        let sizes = standard(&format!(
            "base: {base}; bubble.vertical_padding: 20; bubble.side_padding: 24;"
        ))
        .bubble_sizes(14.);
        assert_eq!(sizes.time_place(false), (23., 18.));
        assert_eq!(sizes.time_place(true), (12., 7.));
        assert_eq!(sizes.time_place_under_picture(true), (0., 0.));
    }
}

/// The layout of pictures counts 22 beside a caption.
#[test]
fn a_caption_s_paddings_are_counted_as_drawn() {
    for side in 4_u8..=24 {
        let sizes = standard(&format!("bubble.side_padding: {side};")).bubble_sizes(14.);
        let counted = 22. + sizes.beyond_caption_chrome() as f32;
        assert!(counted >= 2. * sizes.beside_picture(), "{side}");
    }
}

/// `round` grows with the padding and with the text size setting.
#[test]
fn text_stays_inside_round_corners_at_every_text_size() {
    for base in BASES {
        for which in ["bubble.corner", "bubble.small_corner"] {
            for line in ["18", "40"] {
                let shape = standard(&format!(
                    "base: {base}; {which}: round; bubble.side_padding: 4;
                    bubble.vertical_padding: 3; message.text.line_height: {line};"
                ));
                for setting in [12., 14., 20.] {
                    let sizes = shape.bubble_sizes(setting);
                    let corner = sizes.corner_in(0.).max(sizes.small_corner_in(0.));
                    let inside = corner * (1. - std::f32::consts::FRAC_1_SQRT_2) - 0.1;
                    assert!(sizes.side >= inside && sizes.vertical >= inside, "{line}");
                }
            }
        }
    }
    // Where there is room the file's paddings stay.
    let sizes = standard("bubble.corner: round;").bubble_sizes(14.);
    assert_eq!((sizes.side, sizes.vertical), (13., 9.));
}

/// Compact never takes more room than the file's standard, keeps its
/// choices, and has its own value where the file names one.
#[test]
fn compact_is_no_larger_and_keeps_the_choices() {
    let file = "message.text.size: 18; bubble.vertical_padding: 16; bubble.corner: 20;
        bubble.tail: last_in_run; bubble.small_corner.where: where_joined; menu.row.height: 40;
        bubble.side_padding: 15; bubble.side_padding@compact: 11;";
    for base in BASES {
        let file = format!("base: {base}; {file}");
        let (wide, tight) = (standard(&file), shape(&file, Density::Compact));
        let (wide, tight) = (wide.bubble_sizes(14.), tight.bubble_sizes(14.));
        assert!(tight.font <= wide.font && tight.vertical <= wide.vertical);
        assert_eq!((wide.side, tight.side), (15., 11.));
        assert_eq!(tight.corner, Corner::Pixels(20.));
        assert!(tight.tail.is_some());
        assert_eq!(tight.small_corners, SmallCorners::WhereJoined);
    }
}
