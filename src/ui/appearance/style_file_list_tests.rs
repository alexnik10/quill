//! What a style file sets in the chat list, measured in the drawn window:
//! places, sizes, corners and fills, on both bases and in Compact.

use super::tests::{Named, bounds, chat_row, come_back, declared, follow, frames, open_demo};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chat_list_state::SidebarTab;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{Bounds, Entity, Hsla, Pixels, Quad, TestAppContext, VisualTestContext, px};
use quill::density::Density;
use quill::ids::ChatId;
use quill::style::{FieldFill, OpenFill, RowLines};

/// The chat list example of docs/style-files.md, on `base`.
fn example(base: &str) -> String {
    let page = include_str!("../../../docs/style-files.md").replace("\r\n", "\n");
    let example = page
        .split("```text\n")
        .filter_map(|block| block.split("```").next())
        .find(|block| block.contains("chat_row.open.fill"))
        .expect("the page has the example");
    example
        .replace("format: 1;\n", "")
        .replace("base: classic;", &format!("base: {base};"))
}

fn open(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    open_demo(cx, "ready-chat-row-marks", 900.)
}

fn open_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat: i64) {
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(ChatId(chat));
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
}

fn compact(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, density: Density) {
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.density = density);
    });
    frames(vcx);
}

/// The quads drawn exactly over `at`.
fn quads_at(vcx: &mut VisualTestContext, at: Bounds<Pixels>) -> Vec<Quad> {
    vcx.update(|window, _| {
        let at = at.scale(window.scale_factor());
        let near = |a: f32, b: f32| (a - b).abs() <= 1.;
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                near(quad.bounds.origin.x.as_f32(), at.origin.x.as_f32())
                    && near(quad.bounds.origin.y.as_f32(), at.origin.y.as_f32())
                    && near(quad.bounds.size.width.as_f32(), at.size.width.as_f32())
                    && near(quad.bounds.size.height.as_f32(), at.size.height.as_f32())
            })
            .collect()
    })
}

/// The corner and the fill of the quad drawn over `at`, in interface pixels.
fn quad(vcx: &mut VisualTestContext, at: Bounds<Pixels>) -> (f32, Hsla, f32) {
    let scale = vcx.update(|window, _| window.scale_factor());
    let quads = quads_at(vcx, at);
    let quad = quads
        .iter()
        .rfind(|quad| quad.background.as_solid().is_some_and(|fill| fill.a > 0.))
        .expect("a filled quad over the element");
    let corner = quad.corner_radii.top_left.as_f32();
    // The line may be a quad of its own.
    let line = quads
        .iter()
        .filter(|quad| quad.border_color.a > 0.)
        .map(|quad| quad.border_widths.top.as_f32())
        .fold(0., f32::max);
    let fill = quad.background.as_solid().expect("one colour");
    (corner / scale, fill, line / scale)
}

/// The edge of the square drawn in `color` inside `row`.
fn mark(vcx: &mut VisualTestContext, row: Bounds<Pixels>, color: Hsla) -> f32 {
    vcx.update(|window, _| {
        let scale = window.scale_factor();
        let row = row.scale(scale);
        let quads = window.painted_quads();
        let quad = quads
            .iter()
            .find(|quad| {
                quad.background.as_solid() == Some(color) && row.contains(&quad.bounds.center())
            })
            .expect("the mark is drawn");
        quad.bounds.size.height.as_f32() / scale
    })
}

fn close(a: Pixels, b: f32) {
    assert!((f32::from(a) - b).abs() <= 0.51, "{a:?} is not {b}");
}

#[gpui_kit::test]
fn the_example_file_is_drawn_on_both_bases(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-list-example");
    let file = Named::new("list-example");
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    open_chat(&app, vcx, 21);
    for base in ["classic", "floating"] {
        file.write(&example(base));
        follow(&app, vcx, &file);
        let row = bounds(vcx, chat_row(21));
        assert_eq!(row.size.height, px(62.), "{base}");
        assert_eq!(declared(&app, vcx), 62.);
        // From edge to edge of the list, square, in the solid accent.
        let list = app.read_with(vcx, |app, _| app.chat_list.scroll.bounds());
        assert_eq!((row.left(), row.right()), (list.left(), list.right()));
        let (corner, fill, _) = quad(vcx, row);
        assert_eq!(corner, 0.);
        assert_eq!(fill.a, 1., "{base}");
        // Each line at its place, in both kinds of row.
        for chat in [21, 22, 29] {
            let row = bounds(vcx, chat_row(chat));
            let name = bounds(vcx, ("row-name", chat as u64));
            let preview = bounds(vcx, ("row-preview", chat as u64));
            // The boxes are the height of a line at 13: 21.
            close(name.center().y - row.top(), 10. + 10.5);
            close(preview.center().y - row.top(), 34. + 10.5);
            let time = bounds(vcx, ("row-time", chat as u64));
            close(time.center().y - row.top(), 10. + 10.5);
            assert!(time.right() <= row.right() - px(10.));
        }
        let row = bounds(vcx, chat_row(22));
        let name = bounds(vcx, ("row-name", 22_u64));
        assert!(name.left() >= row.left() + px(10. + 46. + 12.));
        // Counter 19 high, the marks in their sizes.
        let pill = bounds(vcx, ("unread-pill", 22_u64));
        assert_eq!(pill.size.height, px(19.));
        assert_eq!(bounds(vcx, "row-mention").size.height, px(18.));
        let green = vcx.update(|_, cx| cx.theme().success);
        assert_eq!(mark(vcx, row, green), 16.);
        let row = bounds(vcx, chat_row(21));
        assert_eq!(mark(vcx, row, green), 10.);
        // The search field: round, filled, no line.
        let field = bounds(vcx, "sidebar-search-field");
        assert_eq!(field.size.height, px(35.));
        let (corner, fill, line) = quad(vcx, field);
        assert!(corner >= 17.5, "{corner}");
        assert!(fill.a > 0. && fill.a < 0.2);
        assert_eq!(line, 0.);
    }
}

#[gpui_kit::test]
fn every_choice_goes_both_ways_on_both_bases(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-list-choices");
    let file = Named::new("list-choices");
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    open_chat(&app, vcx, 21);
    for base in ["classic", "floating"] {
        for (fill, lines, field) in [
            ("tint", "fixed", "filled"),
            ("solid", "centred", "outlined"),
            ("tint", "centred", "filled"),
            ("solid", "fixed", "outlined"),
        ] {
            file.write(&format!(
                "base: {base}; chat_row.open.fill: {fill}; chat_row.lines: {lines};
                chat_row.name.top: 3; chat_row.preview.top: 40; chat_row.height: 80;
                search.fill: {field}; search.corner: 5; chat_row.corner: 7;"
            ));
            follow(&app, vcx, &file);
            let row = bounds(vcx, chat_row(21));
            let (corner, drawn, _) = quad(vcx, row);
            assert_eq!(corner, 7.);
            assert_eq!(drawn.a == 1., fill == "solid", "{base} {fill}");
            let name = bounds(vcx, ("row-name", 21_u64)).center().y - row.top();
            match lines {
                "fixed" => close(name, 3. + 11.3),
                _ => assert!(name > px(24.) && name < px(35.), "{name:?}"),
            }
            let search = bounds(vcx, "sidebar-search-field");
            let (corner, _, line) = quad(vcx, search);
            assert_eq!(corner, 5.);
            assert_eq!(line > 0., field == "outlined");
        }
        // Back to the base's own.
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        app.read_with(vcx, |app, _| {
            let shape = app.shape();
            assert_eq!(shape.chat_row_lines, RowLines::Centred);
            assert_eq!(shape.search_fill, FieldFill::Outlined);
            assert_eq!(
                shape.chat_row_open_fill == OpenFill::Solid,
                base == "floating"
            );
        });
    }
}

#[gpui_kit::test]
fn sizes_corners_and_compact_follow_the_file(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-list-sizes");
    let file = Named::new("list-sizes");
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    let name = |vcx: &mut VisualTestContext| bounds(vcx, ("row-name", 24_u64)).size;
    let time = |vcx: &mut VisualTestContext| bounds(vcx, ("row-time", 24_u64)).size;
    let preview = |vcx: &mut VisualTestContext| bounds(vcx, ("row-preview", 24_u64)).size;
    let pill = |vcx: &mut VisualTestContext| bounds(vcx, ("unread-pill", 27_u64)).size;
    let was = (name(vcx), time(vcx), preview(vcx), pill(vcx));
    file.write(
        "chat_row.name.text.size: 18; chat_row.time.text.size: 16; chat_row.preview.text.size: 17;
        chat_row.counter.height: 26; chat_row.counter.side_padding: 11;
        chat_row.counter.text.size: 16; chat_row.corner: round;",
    );
    follow(&app, vcx, &file);
    assert!(name(vcx).height > was.0.height && name(vcx).width > was.0.width);
    assert!(time(vcx).height > was.1.height && time(vcx).width > was.1.width);
    assert!(preview(vcx).height > was.2.height);
    assert_eq!(pill(vcx).height, px(26.));
    assert!(pill(vcx).width > was.3.width + px(9.));
    let row = bounds(vcx, chat_row(11));
    assert!(quad(vcx, row).0 * 2. >= f32::from(row.size.height));
    // The dot of a chat marked as unread goes with the counter.
    assert_eq!(bounds(vcx, ("unread-pill", 25_u64)).size.height, px(16.));

    // Heavier text is wider.
    let regular = name(vcx).width;
    file.write("chat_row.name.text.size: 18; chat_row.name.text.weight: 400;");
    come_back(vcx);
    let light = name(vcx).width;
    file.write("chat_row.name.text.size: 18; chat_row.name.text.weight: 900;");
    come_back(vcx);
    assert!(light <= regular && regular <= name(vcx).width);

    // Compact: the smaller sizes, the same corner and fill.
    file.write(&example("classic"));
    come_back(vcx);
    compact(&app, vcx, Density::Compact);
    assert_eq!(declared(&app, vcx), 40.);
    let row = bounds(vcx, chat_row(24));
    assert_eq!(row.size.height, px(40.));
    let first = bounds(vcx, ("row-name", 24_u64));
    let second = bounds(vcx, ("row-preview", 24_u64));
    assert!(first.top() >= row.top() && second.bottom() <= row.bottom());
    assert!(first.bottom() <= second.top() + px(0.5));
}

/// Folder tags stand under the text and never move it.
#[gpui_kit::test]
fn a_taller_tag_strip_leaves_fixed_lines_where_they_are(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-list-tags");
    let file = Named::new("list-tags");
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    for base in ["classic", "floating"] {
        for tags in [24., 48.] {
            file.write(&format!("{}\nchat_row.tags: {tags};", example(base)));
            follow(&app, vcx, &file);
            // The chat in a folder.
            let row = bounds(vcx, chat_row(23));
            assert_eq!(row.size.height, px(62. + tags));
            let name = bounds(vcx, ("row-name", 23_u64));
            let preview = bounds(vcx, ("row-preview", 23_u64));
            close(name.center().y - row.top(), 10. + 10.5);
            close(preview.center().y - row.top(), 34. + 10.5);
        }
    }
}

/// On the solid row the selection circle takes the row's text colour, and
/// its tick the row's fill.
#[gpui_kit::test]
fn the_selection_circle_shows_on_a_solid_row(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-list-select");
    let file = Named::new("list-select");
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    open_chat(&app, vcx, 24);
    app.update(vcx, |app, cx| {
        app.chat_list.selected.extend([22, 24]);
        app.notify_sidebar(cx);
    });
    let accent = Hsla::from(crate::ui::chat_theme::accent_strong());
    for base in ["classic", "floating"] {
        for fill in ["solid", "tint"] {
            file.write(&format!("base: {base}; chat_row.open.fill: {fill};"));
            follow(&app, vcx, &file);
            let text = vcx.update(|_, cx| cx.theme().primary_foreground);
            let circle = |vcx: &mut VisualTestContext, chat: u64| {
                let at = bounds(vcx, ("select-check", chat));
                quad(vcx, at).1
            };
            let wanted = if fill == "solid" { text } else { accent };
            assert_eq!(circle(vcx, 24), wanted, "{base} {fill}");
            assert_eq!(circle(vcx, 22), accent);
        }
    }
}

/// Contacts have a renderer and sizes of their own, and follow the file.
#[gpui_kit::test]
fn contacts_follow_what_a_file_changes(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-list-contacts");
    let file = Named::new("list-contacts");
    let (app, mut vcx) = open(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.users_state.contacts = quill::state::fetch::Fetch::Ready(vec![21, 24, 29]);
        }
        app.chat_list.tab = SidebarTab::Contacts;
        cx.notify();
    });
    frames(vcx);
    let row = ("contact-row", 21_u64);
    assert_eq!(bounds(vcx, row).size.height, px(56.));
    file.write(&example("floating"));
    follow(&app, vcx, &file);
    let at = bounds(vcx, row);
    assert_eq!(at.size.height, px(62.));
    assert_eq!(quad(vcx, at).0, 0.);
}

/// The place in the list stays when a file with fixed lines comes in.
#[gpui_kit::test]
fn a_reload_keeps_the_place_in_the_list(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-list-place");
    let file = Named::new("list-place");
    file.write("");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 420.);
    let vcx = &mut vcx;
    follow(&app, vcx, &file);
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            crate::ui::demo::add_stress_chats(session, 60);
        }
        app.notify_sidebar(cx);
    });
    frames(vcx);
    let above = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            let items = app.chat_list.items.iter().take(19);
            items.map(|item| f32::from(item.height())).sum::<f32>()
        })
    };
    let top = above(&app, vcx) + 16.;
    app.update(vcx, |app, _| {
        app.chat_list
            .scroll
            .set_offset(gpui_kit::point(px(0.), px(-top)));
    });
    frames(vcx);
    file.write(&example("classic"));
    come_back(vcx);
    let offset = app.read_with(vcx, |app, _| -f32::from(app.chat_list.scroll.offset().y));
    // A quarter into the same row, which is now 62 high.
    assert!((offset - above(&app, vcx) - 15.5).abs() < 1., "{offset}");
}
