//! A long time line keeps clear of the text and of a small picture's edge, and
//! a theme's gradient has the corners of the bubble it lies on: measured in
//! the drawn window on both bases, without values of a file.

use super::message_tests::{open, part, send, set};
use super::tests::{Named, bounds, follow, frames};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Background, Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use quill::clock_style::ClockStyle;
use quill::density::Density;
use quill::lang::prefs::{LanguageChoice, build_snapshot};
use quill::telegram::envelope::BackgroundFill;

const BASES: [&str; 2] = ["classic", "floating"];
const ID: u64 = 1200;

/// This thread's texts in the language of `code`.
pub(super) fn speak(code: &str) {
    quill::lang::isolate_thread();
    let choice = LanguageChoice {
        pack_id: code.into(),
        plural_code: code.into(),
        ..Default::default()
    };
    quill::lang::install(Some(build_snapshot(&choice, &[], &[])));
}

fn text(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: u64, ours: bool, more: &str) {
    let content = format!(
        r#"{{"@type":"messageText","text":{{"@type":"formattedText","text":"{WORDS}","entities":[]}}}}{more}"#
    );
    send(app, vcx, id, ours, &content);
}

const WORDS: &str = "See you there";
const EDITED: &str = r#","edit_date":1790700100"#;

pub(super) fn to_the_end(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    frames(vcx);
    app.update(vcx, |app, cx| {
        app.history
            .scroller
            .update(cx, |state, cx| state.scroll_to_end(cx));
    });
    frames(vcx);
}

/// The room a one-line message's text leaves for its time, less the time.
fn beside_time(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: u64) -> f32 {
    let time = part(vcx, id, "time-place");
    let bubble = shape(vcx, id);
    let font = app.update(vcx, |app, cx| app.bubble_look(cx).font);
    // The tests' text system draws each letter 0.6 of the text's size wide.
    // So it does the wide spaces that keep the room, one size each in a font.
    let words = f32::from(font) * 0.6 * WORDS.len() as f32;
    let room = (f32::from(bubble.size.width) - 2. * 13. - words) / 0.6;
    room - f32::from(time.size.width)
}

#[gpui_kit::test]
fn a_long_edited_mark_keeps_clear_of_the_text(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-long-edited");
    let _clock = ClockStyle::Hour24.pin();
    let file = Named::new("long-edited");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    for (nth, ours) in [false, true].into_iter().enumerate() {
        text(&app, vcx, ID + nth as u64, ours, EDITED);
        text(&app, vcx, ID + 10 + nth as u64, ours, "");
    }
    to_the_end(&app, vcx);
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        for density in [Density::Standard, Density::Compact] {
            for font in [12, 14, 17, 20] {
                set(&app, vcx, density, font);
                speak("en");
                vcx.update(|window, _| window.refresh());
                frames(vcx);
                let short: Vec<_> = (0..2).map(|n| bounds(vcx, ("row", ID + n)).size).collect();
                let plain = beside_time(&app, vcx, ID + 11);
                assert!(plain > 0.);
                for code in ["ru", "it"] {
                    speak(code);
                    vcx.update(|window, _| window.refresh());
                    frames(vcx);
                    for n in 0..2 {
                        let gap = beside_time(&app, vcx, ID + n);
                        assert!(gap >= 4., "{base} {density:?} {font} {code} {n}: {gap}");
                        // Nothing else moves: the row is as high.
                        let row = bounds(vcx, ("row", ID + n)).size;
                        assert_eq!(Some(&row), short.get(n as usize));
                    }
                    assert_eq!(beside_time(&app, vcx, ID + 11), plain, "without the mark");
                }
            }
        }
    }
}

/// A picture 40 wide of a message with these fields.
fn picture(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: u64, more: &str) {
    let content = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"m","photo":{{"@type":"file","id":{id},"size":10,"expected_size":10,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":10}}}},"width":40,"height":40,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}{more}"#
    );
    send(app, vcx, id, false, &content);
}

#[gpui_kit::test]
fn a_small_picture_holds_its_whole_time(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-small-picture");
    let _clock = ClockStyle::Hour12.pin();
    speak("ru");
    let file = Named::new("small-picture");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let time = |vcx: &mut VisualTestContext| vcx.debug_bounds("media-time").expect("a time");
    for (nth, more) in [
        r#","edit_date":1790700100,"is_pinned":true,"interaction_info":{"@type":"messageInteractionInfo","view_count":123456,"forward_count":0}"#,
        r#","author_signature":"An author with a long name","interaction_info":{"@type":"messageInteractionInfo","view_count":1234,"forward_count":0}"#,
    ]
    .into_iter()
    .enumerate()
    {
        let id = ID + nth as u64;
        picture(&app, vcx, id, more);
        to_the_end(&app, vcx);
        for base in BASES {
            file.write(&format!("base: {base};"));
            follow(&app, vcx, &file);
            for density in [Density::Standard, Density::Compact] {
                set(&app, vcx, density, 14);
                let (media, pill) = (shape(vcx, id), time(vcx));
                assert_eq!(media.size.width, part_of_bubble(vcx, id).size.width);
                assert!(
                    pill.left() >= media.left() + px(5.) && pill.right() <= media.right(),
                    "{base} {density:?} {nth}: {pill:?} in {media:?}"
                );
            }
        }
    }
    // One whose time fits stays as narrow as it was.
    picture(&app, vcx, ID + 5, "");
    to_the_end(&app, vcx);
    assert_eq!(part_of_bubble(vcx, ID + 5).size.width, px(200.));
}

/// What a message's bubble has around its picture and the time on it.
pub(super) fn part_of_bubble(vcx: &mut VisualTestContext, id: u64) -> Bounds<Pixels> {
    vcx.update(|window, _| {
        window
            .within(("row", id))
            .find(("bubble-extra", id))
            .bounds()
    })
}

#[gpui_kit::test]
fn the_gradient_has_the_bubble_s_corners_on_either_side(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-gradient");
    let file = Named::new("gradient");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.theme = quill::settings::ThemeChoice::Light;
            appearance.day_theme =
                quill::app_theme::ThemeId::Builtin(quill::app_theme::BuiltinTheme::Classic);
        });
        let defaults = app.preferences.app_theme.chat_defaults.as_mut();
        defaults.expect("a painted theme").settings.outgoing_fill =
            Some(BackgroundFill::Freeform(vec![0x204080, 0x8040a0]));
        cx.notify();
    });
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        for wide in [false, true] {
            vcx.simulate_resize(size(px(if wide { 2000. } else { 1100. }), px(900.)));
            app.update(vcx, |app, cx| {
                app.appearance.adaptive_for_wide = wide;
                cx.notify();
            });
            to_the_end(&app, vcx);
            // Floating's column of messages is never wide enough for it.
            let left = wide && base == "classic";
            assert_eq!(app.read_with(vcx, |app, _| app.chat_wide()), left);
            let corners: Vec<_> = shapes(vcx, super::message_tests::OURS[1])
                .iter()
                .map(|quad| {
                    let radii = quad.corner_radii;
                    [
                        radii.top_left,
                        radii.top_right,
                        radii.bottom_right,
                        radii.bottom_left,
                    ]
                    .map(|corner| corner.as_f32())
                })
                .collect();
            assert_eq!(corners.len(), 2, "the bubble and its gradient");
            assert_eq!(corners.first(), corners.last(), "{base} {wide}");
            let [top_left, top_right, ..] = corners.last().copied().expect("drawn");
            assert_eq!(top_left < top_right, left, "{base} {wide}");
        }
    }
}

/// The bubble or the picture of a message, as it is painted.
fn shape(vcx: &mut VisualTestContext, id: u64) -> Bounds<Pixels> {
    let scale = vcx.update(|window, _| window.scale_factor());
    let quads = shapes(vcx, id);
    let quad = quads.first().expect("drawn");
    quad.bounds.map(|side| px(side.as_f32() / scale))
}

/// The largest shapes with round corners in a message's row: one of a plain
/// color, and the gradient on it.
fn shapes(vcx: &mut VisualTestContext, id: u64) -> Vec<gpui_kit::Quad> {
    let row = bounds(vcx, ("row", id));
    vcx.update(|window, _| {
        let row = row.scale(window.scale_factor());
        let widest = |gradient: bool| {
            let mut quads: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    let fill: &Background = &quad.background;
                    let solid = fill.as_solid();
                    row.contains(&quad.bounds.center())
                        && quad.corner_radii.top_left.as_f32() > 0.
                        && match gradient {
                            true => solid.is_none(),
                            false => solid.is_some_and(|fill| fill.a == 1.),
                        }
                })
                .collect();
            quads.sort_by(|a, b| {
                let width = |quad: &gpui_kit::Quad| quad.bounds.size.width.as_f32();
                width(b).total_cmp(&width(a))
            });
            quads.into_iter().next()
        };
        [false, true].into_iter().filter_map(widest).collect()
    })
}
