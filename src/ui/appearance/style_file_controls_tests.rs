//! What a style file sets in the kit's own parts and in the chat list's
//! marks, measured in drawn windows on both bases: at the values Quill
//! always had, at the least and at the largest, 1100 and 380 wide.

use super::message_tests::{open, set};
use super::tests::{Named, bounds, chat_row, follow, frames};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Theme, WindowExt};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px, size,
};
use quill::density::Density;

const BASES: [&str; 2] = ["classic", "floating"];

/// One of each part, each in a box that has nothing else.
struct Parts {
    field: Entity<InputState>,
    slider: Entity<SliderState>,
}

impl Render for Parts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = |name: &'static str, element: AnyElement| {
            div()
                .flex()
                .child(div().debug_selector(move || name.into()).child(element))
        };
        let tooltip = Tooltip::new("A note").build(window, cx);
        div()
            .w(px(300.))
            .flex()
            .flex_col()
            .gap_4()
            .child(part(
                "button",
                Button::new("b").label("Save").into_any_element(),
            ))
            .child(part(
                "field",
                div()
                    .w(px(200.))
                    .child(Input::new(&self.field))
                    .into_any_element(),
            ))
            .child(part("switch", Switch::new("s").into_any_element()))
            .child(part("check", Checkbox::new("c").into_any_element()))
            .child(part("radio", Radio::new("r").into_any_element()))
            .child(part(
                "slider",
                div()
                    .w(px(200.))
                    .child(Slider::new(&self.slider))
                    .into_any_element(),
            ))
            .child(part("tooltip", tooltip.into_any_element()))
    }
}

fn parts(cx: &mut TestAppContext) -> VisualTestContext {
    let window = cx.open_window(size(px(400.), px(600.)), |window, cx| Parts {
        field: cx.new(|cx| InputState::new(window, cx)),
        slider: cx.new(|_| SliderState::new().min(0.).max(100.).default_value(40.)),
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    frames(&mut vcx);
    vcx
}

/// The sizes of the parts, as (width, height).
fn sizes(vcx: &mut VisualTestContext) -> Vec<(&'static str, f32, f32)> {
    [
        "button", "field", "switch", "check", "radio", "slider", "tooltip",
    ]
    .into_iter()
    .map(|name| {
        let size = vcx.debug_bounds(name).expect(name).size;
        (name, f32::from(size.width), f32::from(size.height))
    })
    .collect()
}

fn height(parts: &[(&'static str, f32, f32)], name: &str) -> f32 {
    parts.iter().find(|part| part.0 == name).expect("a part").2
}

fn width(parts: &[(&'static str, f32, f32)], name: &str) -> f32 {
    parts.iter().find(|part| part.0 == name).expect("a part").1
}

/// The values Quill always had, all of them written.
const USUAL: &str = "button.height: 32; button.side_padding: 10; button.text.size: 14;
    button.text.weight: 400; field.height: 32; field.side_padding: 10; switch.width: 36;
    switch.height: 20; check.size: 16; radio.size: 16; slider.track.height: 6;
    slider.thumb.size: 16; dialog.padding: 16; tooltip.side_padding: 8;
    tooltip.vertical_padding: 2; tooltip.text.size: 14; scrollbar.width: 6; scrollbar.inset: 4;";
const LEAST: &str = "button.height: 24; button.side_padding: 4; button.text.size: 10;
    button.corner: 0; field.height: 24; field.side_padding: 4; field.corner: 0;
    switch.width: 28; switch.height: 16; check.size: 14; radio.size: 14; check.corner: 0;
    slider.track.height: 2; slider.thumb.size: 12; dialog.padding: 8; dialog.corner: 0;
    dialog.title.text.size: 12; tooltip.side_padding: 2; tooltip.vertical_padding: 0;
    tooltip.text.size: 10; tooltip.corner: 0; scrollbar.width: 2; scrollbar.inset: 0;
    dropdown.padding: 0; dropdown.row.height: 24; dropdown.row.text.size: 10;";
const MOST: &str = "button.height: 48; button.side_padding: 20; button.text.size: 16;
    button.corner: round; button.text.weight: 700; field.height: 48; field.side_padding: 24;
    field.corner: round; switch.width: 52; switch.height: 28; check.size: 24; radio.size: 24;
    check.corner: 8; slider.track.height: 12; slider.thumb.size: 28; dialog.padding: 24;
    dialog.corner: 36; dialog.title.text.size: 22; tooltip.side_padding: 20;
    tooltip.vertical_padding: 12; tooltip.text.size: 18; tooltip.corner: 16;
    scrollbar.width: 14; scrollbar.inset: 8; scrollbar.corner: round; dropdown.corner: 24;
    dropdown.padding: 16; dropdown.row.height: 56; dropdown.row.text.size: 18;";

#[gpui_kit::test]
fn the_kit_s_parts_have_the_file_s_sizes(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-parts");
    let file = Named::new("parts");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        let before = sizes(&mut parts(cx));
        file.write(&format!("base: {base}; {USUAL}"));
        follow(&app, vcx, &file);
        assert_eq!(sizes(&mut parts(cx)), before, "{base}: the usual values");

        file.write(&format!("base: {base}; {LEAST}"));
        follow(&app, vcx, &file);
        let least = sizes(&mut parts(cx));
        assert_eq!(height(&least, "button"), 24.);
        assert_eq!(height(&least, "field"), 24.);
        assert_eq!(
            (width(&least, "switch"), height(&least, "switch")),
            (28., 16.)
        );
        assert_eq!((width(&least, "check"), width(&least, "radio")), (14., 14.));
        // A slider is no harder to take hold of.
        assert_eq!(height(&least, "slider"), 24.);

        file.write(&format!("base: {base}; {MOST}"));
        follow(&app, vcx, &file);
        let most = sizes(&mut parts(cx));
        assert_eq!(height(&most, "button"), 48.);
        assert_eq!(height(&most, "field"), 48.);
        assert_eq!(
            (width(&most, "switch"), height(&most, "switch")),
            (52., 28.)
        );
        assert_eq!((height(&most, "check"), height(&most, "radio")), (24., 24.));
        assert_eq!(height(&most, "slider"), 28.);
        assert!(width(&most, "button") > width(&before, "button") + 20.);
        assert!(height(&most, "tooltip") > height(&before, "tooltip") + 18.);

        // Compact has the base's own, none of which is larger.
        set(&app, vcx, Density::Compact, 14);
        let compact = sizes(&mut parts(cx));
        for (part, usual) in compact.iter().zip(&before) {
            if part.0 != "tooltip" && part.0 != "button" {
                assert!(part.2 <= usual.2, "{base}: {part:?} {usual:?}");
            }
        }
        set(&app, vcx, Density::Standard, 14);
    }
    // Without the file the parts are the kit's again.
    vcx.update(|_, cx| assert_ne!(cx.theme().shape, Default::default()));
    app.update(vcx, |app, cx| app.set_appearance(cx, |a| a.style = None));
    vcx.update(|_, cx| assert_eq!(cx.theme().shape, Default::default()));
}

/// Dialogs with a width of their own keep it, and one wider than the window
/// is as wide as the window lets it, at every value.
#[gpui_kit::test]
fn a_dialog_keeps_its_width_and_stays_in_the_window(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-dialogs");
    let file = Named::new("dialogs");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let long = "A sentence without an end that has to break into lines wherever it stands";
    for base in BASES {
        for values in ["", LEAST, MOST] {
            file.write(&format!("base: {base}; {values}"));
            follow(&app, vcx, &file);
            for width in [1100., 380.] {
                vcx.simulate_resize(size(px(width), px(600.)));
                for own in [None, Some(320.), Some(560.)] {
                    vcx.update(|window, cx| {
                        window.open_dialog(cx, move |dialog, _, _| {
                            let dialog = match own {
                                Some(own) => dialog.width(px(own)),
                                None => dialog,
                            };
                            dialog
                                .title(long)
                                .child(
                                    div()
                                        .debug_selector(|| "inside".into())
                                        .w_full()
                                        .child(long),
                                )
                                .footer(div().flex().justify_end().gap_2().children(
                                    ["Cancel", "Save the file"].map(|label| {
                                        div()
                                            .debug_selector(move || label.into())
                                            .child(Button::new(label).label(label))
                                    }),
                                ))
                        });
                    });
                    frames(vcx);
                    let what = format!("{base} {width} {own:?} {values}");
                    let dialog = vcx.debug_bounds("dialog-0").expect("a dialog");
                    let asked = own.unwrap_or(448.);
                    let room = width - 32.;
                    assert_eq!(f32::from(dialog.size.width), asked.min(room), "{what}");
                    assert!(
                        dialog.left() >= px(0.) && dialog.right() <= px(width),
                        "{what}"
                    );
                    for part in ["inside", "Cancel", "Save the file"] {
                        let part = vcx.debug_bounds(part).expect("a part");
                        assert!(part.left() > dialog.left(), "{what}");
                        assert!(part.right() < dialog.right(), "{what}");
                        assert!(part.bottom() < dialog.bottom(), "{what}");
                    }
                    // A button keeps all of its text: 0.6 of its size wide a
                    // letter, bold as well, in a test.
                    let text = if values == MOST { 16. } else { 10. };
                    for label in ["Cancel", "Save the file"] {
                        let button = vcx.debug_bounds(label).expect("a button");
                        let words = label.len() as f32 * 0.6 * text;
                        assert!(f32::from(button.size.width) >= words, "{what} {label}");
                    }
                    vcx.update(|window, cx| window.close_all_dialogs(cx));
                    frames(vcx);
                }
            }
        }
    }
}

/// The list goes down to the edge where the file says so, and only there.
#[gpui_kit::test]
fn the_list_reaches_the_edge_without_moving_its_top(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-bottom");
    let file = Named::new("bottom");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    for base in BASES {
        let mut list = |values: &str| {
            file.write(&format!("base: {base}; {values}"));
            follow(&app, vcx, &file);
            let list = app.read_with(vcx, |app, _| app.chat_list.scroll.bounds());
            (list, bounds(vcx, chat_row(11)))
        };
        let (before, row) = list("");
        let (after, same_row) = list("sidebar.bottom_padding: 0;");
        assert_eq!(row, same_row);
        assert_eq!(after.top(), before.top());
        assert_eq!(after.bottom() - before.bottom(), px(12.));
        let (both, ..) = list("sidebar.vertical_padding: 20;");
        assert_eq!(
            before.bottom() - both.bottom(),
            px(8.),
            "both ends as before"
        );
    }
}

fn mute(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            app.demo_ui.sink.clone();
        let session = app.demo_session.as_mut().expect("a session");
        let json = r#"{"@type":"updateChatNotificationSettings","chat_id":12,"notification_settings":{"@type":"chatNotificationSettings","use_default_mute_for":false,"mute_for":1000000}}"#;
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let update = quill::telegram::client::copy_and_parse(json, &seq, &sink);
        session.apply(update.expect("the update is read"));
        cx.notify();
    });
    frames(vcx);
}

/// Without its bell a chat is still muted for a screen reader.
#[gpui_kit::test]
fn a_hidden_bell_is_still_spoken(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-bell");
    let file = Named::new("bell");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    mute(&app, vcx);
    for base in BASES {
        for shown in [true, false] {
            let word = if shown { "shown" } else { "hidden" };
            file.write(&format!("base: {base}; chat_row.muted.bell: {word};"));
            follow(&app, vcx, &file);
            assert_eq!(vcx.debug_bounds("row-bell-12").is_some(), shown, "{base}");
            let spoken = vcx.update(|window, cx| {
                window.set_a11y_forced(true);
                window.draw(cx).clear(cx);
                let tree = window.a11y_tree_snapshot().expect("a tree");
                format!("{tree:?}")
            });
            let muted = quill::lang::tr(quill::lang::keys::NOTIFICATION_EXCEPTIONS_MUTED);
            assert!(spoken.contains(muted), "{base} {word}");
        }
    }
}

/// The line stands under the entry and changes no other row.
#[gpui_kit::test]
fn a_line_under_open_in_new_window(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-new-window");
    let file = Named::new("new-window");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    for base in BASES {
        let mut rows = |values: &str| {
            file.write(&format!("base: {base}; {values}"));
            follow(&app, vcx, &file);
            app.update(vcx, |app, cx| {
                let at = point(px(100.), px(200.));
                let menu = crate::ui::menu_states::ChatMenuState::at(quill::ids::ChatId(12), at);
                app.message_ui.menu.open_row(menu);
                cx.notify();
            });
            frames(vcx);
            let first = bounds(vcx, "chat-menu-new-window");
            let next = bounds(vcx, "chat-menu-archive");
            let line = vcx.update(|window, _| {
                window
                    .try_find(("menu-divider", 5_u64))
                    .map(|line| line.bounds())
            });
            app.update(vcx, |app, cx| {
                app.message_ui.menu.close_menu();
                cx.notify();
            });
            frames(vcx);
            (first, line, next)
        };
        let (first, line, next) = rows("");
        assert_eq!((line, next.top()), (None, first.bottom()), "{base}");
        let (same, line, next) = rows("menu.new_window.line: shown;");
        let line = line.expect("the line");
        assert_eq!(same, first);
        assert!(first.bottom() < line.top() && line.bottom() < next.top());
    }
}

/// A long text with the kit's scrollbar at its right.
struct Long(ScrollHandle);

impl Render for Long {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size(px(200.))
            .child(
                div()
                    .id("long")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.0)
                    .child(div().h(px(1000.)).w_full()),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(Scrollbar::vertical(&self.0)),
            )
    }
}

/// The whole bar can be taken, also at its far side: the widest one with the
/// largest distance from the edge reaches further than the usual track.
#[gpui_kit::test]
fn a_wide_scrollbar_is_taken_anywhere(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-scrollbar");
    let file = Named::new("scrollbar");
    let (app, mut main) = open(cx, 700.);
    for base in BASES {
        for (width, inset) in [(6., 4.), (14., 8.), (14., 0.), (2., 8.)] {
            file.write(&format!(
                "base: {base}; scrollbar.width: {width}; scrollbar.inset: {inset};"
            ));
            follow(&app, &mut main, &file);
            main.update(|_, cx| Theme::set_scrollbar_mode(ScrollbarMode::Always, cx));
            let handle =
                main.open_window(size(px(200.), px(200.)), |_, _| Long(ScrollHandle::new()));
            let scroll = handle
                .update(&mut main, |view, _, _| view.0.clone())
                .expect("the window");
            let mut vcx = VisualTestContext::from_window(handle.into(), &main);
            let vcx = &mut vcx;
            frames(vcx);
            for from_edge in [inset + 1., inset + width - 1.] {
                scroll.set_offset(point(px(0.), px(0.)));
                frames(vcx);
                let at = point(px(200. - from_edge), px(12.));
                vcx.simulate_mouse_move(at, None, Default::default());
                frames(vcx);
                vcx.simulate_mouse_down(at, MouseButton::Left, Default::default());
                let to = point(at.x, at.y + px(40.));
                vcx.simulate_mouse_move(to, MouseButton::Left, Default::default());
                frames(vcx);
                vcx.simulate_mouse_up(to, MouseButton::Left, Default::default());
                assert!(
                    scroll.offset().y < px(-50.),
                    "{base} {width} {inset}: taken {from_edge} from the edge"
                );
            }
        }
    }
}
