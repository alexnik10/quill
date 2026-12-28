//! What a press, a menu and a movement do with a style file, on the tests' own
//! clock: a ripple is where the press is, inside its part, and over when it is
//! over; the settings that turn motion off win.

use super::tests::{Named, bounds, chat_row, follow, open};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::appearance_power::interface_font;
use crate::ui::menu_states::ChatMenuState;
use crate::ui::motion::{MENU_ENTER_DURATION, short};
use crate::ui::pressable::PressableDiv;
use crate::ui::surface_reveal::enable_test_motion;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, Pixels, Point, Render, StatefulInteractiveElement, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px, size,
};
use quill::ids::ChatId;
use quill::power_saving::{Flag, with_flag};
use std::time::Duration;

const BASES: [&str; 2] = ["classic", "floating"];
const RIPPLE: &str = "press.effect: ripple;";

fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
}

/// Time passes, and the window draws what it asked for.
fn pass(vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    asked(vcx);
    draw(vcx);
}

/// The frames asked for since the last one, delivered.
fn asked(vcx: &mut VisualTestContext) -> usize {
    vcx.update(|window, cx| window.simulate_next_frame(cx))
}

/// Everything has come to rest.
fn rest(vcx: &mut VisualTestContext) {
    pass(vcx, 3000);
    asked(vcx);
    draw(vcx);
}

/// The circles around `at`, and what each is cut to. One circle can be in the
/// scene in several pieces.
fn waves(vcx: &mut VisualTestContext, at: Point<Pixels>) -> Vec<(Pixels, Bounds<Pixels>)> {
    let mut pieces: Vec<(Pixels, Bounds<Pixels>)> = vcx.update(|window, _| {
        let scale = window.scale_factor();
        let near = |a: f32, b: Pixels| (a / scale - f32::from(b)).abs() < 1.;
        window
            .painted_quads()
            .iter()
            .filter(|quad| {
                let (center, size) = (quad.bounds.center(), quad.bounds.size);
                near(center.x.as_f32(), at.x)
                    && near(center.y.as_f32(), at.y)
                    && (size.width - size.height).as_f32().abs() < 1.
                    && (quad.corner_radii.top_left.as_f32() * 2. - size.width.as_f32()).abs() < 1.
                    && !quad.background.is_transparent()
            })
            .map(|quad| {
                let mask = quad.content_mask.bounds;
                let cut = Bounds::new(
                    point(
                        px(mask.origin.x.as_f32() / scale),
                        px(mask.origin.y.as_f32() / scale),
                    ),
                    size(
                        px(mask.size.width.as_f32() / scale),
                        px(mask.size.height.as_f32() / scale),
                    ),
                );
                (px(quad.bounds.size.width.as_f32() / scale / 2.), cut)
            })
            .collect()
    });
    pieces.dedup_by(|next, kept| {
        let same = next.0 == kept.0;
        if same {
            kept.1 = kept.1.union(&next.1);
        }
        same
    });
    pieces
}

fn down(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    draw(vcx);
}

fn up(vcx: &mut VisualTestContext, at: Point<Pixels>) {
    vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    draw(vcx);
}

/// A chat's row under its right half, where no picture is.
fn spot(vcx: &mut VisualTestContext) -> (Bounds<Pixels>, Point<Pixels>) {
    let row = bounds(vcx, chat_row(12));
    let at = point(row.right() - px(30.), row.top() + px(9.));
    (row, at)
}

#[gpui_kit::test]
fn a_ripple_grows_where_the_press_is_and_is_over(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-ripple");
    let file = Named::new("ripple");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        let (_, at) = spot(vcx);
        down(vcx, at);
        pass(vcx, 100);
        assert_eq!(waves(vcx, at), [], "a fill, {base}");
        // Off the row, so that no chat opens.
        up(vcx, point(px(700.), px(300.)));

        file.write(&format!("base: {base}; {RIPPLE}"));
        follow(&app, vcx, &file);
        rest(vcx);
        let (row, at) = spot(vcx);
        down(vcx, at);
        pass(vcx, 60);
        let small = waves(vcx, at);
        assert_eq!(small.len(), 1, "one wave, {base}");
        let (radius, cut) = small[0];
        assert!(radius > px(1.) && radius < row.size.width, "{base}");
        assert!(
            cut.left() >= row.left() - px(1.) && cut.right() <= row.right() + px(1.),
            "inside the row, {base}"
        );
        assert!(asked(vcx) > 0, "it moves, {base}");
        pass(vcx, 60);
        assert!(waves(vcx, at)[0].0 > radius, "it grows, {base}");

        // Held down it fills the row and waits, without a frame.
        rest(vcx);
        assert_eq!(waves(vcx, at).len(), 1, "still there, {base}");
        assert_eq!(asked(vcx), 0, "nothing moves under a held button, {base}");

        up(vcx, point(px(700.), px(300.)));
        assert!(asked(vcx) > 0, "it fades, {base}");
        rest(vcx);
        assert_eq!(waves(vcx, at), [], "it is over, {base}");
        assert_eq!(asked(vcx), 0, "and asks for nothing, {base}");
    }
}

#[gpui_kit::test]
fn without_motion_there_is_no_ripple(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-ripple-off");
    let file = Named::new("ripple-off");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    file.write(&format!("base: classic; {RIPPLE} motion.length: 2;"));
    follow(&app, vcx, &file);
    let quads = |vcx: &mut VisualTestContext, row: Bounds<Pixels>| {
        vcx.update(|window, _| {
            let scale = window.scale_factor();
            let same = |quad: &gpui_kit::Quad| {
                (quad.bounds.origin.y.as_f32() / scale - f32::from(row.top())).abs() < 1.
                    && (quad.bounds.size.width.as_f32() / scale - f32::from(row.size.width)).abs()
                        < 1.
            };
            let quads = window.painted_quads();
            quads
                .iter()
                .rfind(|quad| same(quad))
                .map(|quad| quad.background)
        })
    };
    for battery in [false, true] {
        match battery {
            false => vcx.update(|_, cx| cx.set_reduce_motion(true)),
            true => {
                vcx.update(|_, cx| cx.set_reduce_motion(false));
                app.update(vcx, |app, cx| {
                    app.set_appearance(cx, |prefs| {
                        prefs.power_saving = with_flag(prefs.power_saving, Flag::Animations, true);
                    });
                });
                vcx.run_until_parked();
            }
        }
        rest(vcx);
        let (row, at) = spot(vcx);
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        draw(vcx);
        let hovered = quads(vcx, row);
        down(vcx, at);
        pass(vcx, 60);
        assert_eq!(waves(vcx, at), [], "battery {battery}");
        assert_ne!(quads(vcx, row), hovered, "the fill, battery {battery}");
        assert_eq!(asked(vcx), 0, "battery {battery}");
        up(vcx, point(px(700.), px(300.)));
        let _ = app.read_with(vcx, |app, _| app.appearance.power_saving);
    }
}

/// A part of Quill's own and a button of the kit, and how often each was
/// clicked.
struct Clicked {
    own: usize,
    button: usize,
    focus: FocusHandle,
}

impl Render for Clicked {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap_4()
            .p_4()
            .child(
                div()
                    .id("own")
                    .debug_selector(|| "own".into())
                    .track_focus(&self.focus)
                    .w(px(120.))
                    .h(px(40.))
                    .rounded(px(12.))
                    .pressable(cx.theme())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.own += 1;
                        cx.notify();
                    })),
            )
            .child(
                div().debug_selector(|| "button".into()).child(
                    Button::new("kit")
                        .label("A button")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.button += 1;
                            cx.notify();
                        })),
                ),
            )
    }
}

#[gpui_kit::test]
fn a_click_during_a_ripple_counts_once(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-ripple-clicks");
    let file = Named::new("ripple-clicks");
    let (app, mut main) = open(cx, 700.);
    file.write(&format!("base: classic; {RIPPLE}"));
    follow(&app, &mut main, &file);
    let handle = main.open_window(size(px(300.), px(200.)), |_, cx| Clicked {
        own: 0,
        button: 0,
        focus: cx.focus_handle(),
    });
    let view: Entity<Clicked> = handle.root(&mut main).expect("the view");
    let mut vcx = VisualTestContext::from_window(handle.into(), &main);
    let vcx = &mut vcx;
    draw(vcx);
    for name in ["own", "button"] {
        let part = vcx.debug_bounds(name).expect(name);
        let at = part.origin + point(px(20.), px(12.));
        for times in 1..=3 {
            // Each while the one before still moves.
            down(vcx, at);
            up(vcx, at);
            pass(vcx, 20);
            assert_eq!(waves(vcx, at).len(), 1, "{name}");
            let counted = view.read_with(vcx, |view, _| (view.own, view.button));
            let expected = if name == "own" {
                (times, 0)
            } else {
                (3, times)
            };
            assert_eq!(counted, expected, "{name}");
        }
        rest(vcx);
        assert_eq!((waves(vcx, at).len(), asked(vcx)), (0, 0), "{name}");
    }

    // From the keyboard it starts in the middle, and the click is at once.
    vcx.update(|window, cx| {
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw(vcx);
    vcx.simulate_keystrokes("enter");
    vcx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").expect("a key"),
    });
    assert_eq!(view.read_with(vcx, |view, _| view.own), 4);
    pass(vcx, 40);
    let middle = vcx.debug_bounds("own").expect("own").center();
    assert_eq!(waves(vcx, middle).len(), 1, "from the middle");
    rest(vcx);
    assert_eq!((waves(vcx, middle).len(), asked(vcx)), (0, 0));
}

/// Opens the menu of a chat, or closes it.
fn chat_menu(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, open: bool) {
    app.update(vcx, |app, cx| {
        let at = point(px(150.), px(200.));
        match open {
            true => app
                .message_ui
                .menu
                .open_row(ChatMenuState::at(ChatId(12), at)),
            false => app.message_ui.menu.close_menu(),
        }
        cx.notify();
    });
    draw(vcx);
}

/// Whether an opening menu asks for another frame.
fn menu_moves(vcx: &mut VisualTestContext) -> bool {
    asked(vcx) > 0
}

#[gpui_kit::test]
fn a_menu_opens_as_the_style_says_and_leaves_nothing(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-menu-opening");
    let _motion = enable_test_motion();
    let file = Named::new("menu-opening");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    vcx.update(|window, _| window.set_test_snapshots_supported(true));
    let pictures =
        |vcx: &mut VisualTestContext| vcx.update(|window, _| window.live_snapshot_count());
    for base in BASES {
        for (opening, moves, picture) in
            [("rise", true, 0), ("pop", true, 1), ("at_once", false, 0)]
        {
            for length in [0.5, 2.] {
                file.write(&format!(
                    "base: {base}; menu.opening: {opening}; motion.length: {length};"
                ));
                follow(&app, vcx, &file);
                rest(vcx);
                let before = pictures(vcx);
                let what = format!("{base} {opening} {length}");
                chat_menu(&app, vcx, true);
                assert_eq!(pictures(vcx) - before, picture, "{what}");
                assert_eq!(menu_moves(vcx), moves, "{what}");
                // Half as long and twice as long as the usual way.
                pass(vcx, 150);
                assert_eq!(menu_moves(vcx), moves && length > 1., "{what}");

                // Closed on the way: no picture and no frame stay behind.
                chat_menu(&app, vcx, false);
                asked(vcx);
                draw(vcx);
                assert_eq!((pictures(vcx), asked(vcx)), (before, 0), "{what}");
                assert!(
                    vcx.update(|window, _| window.try_find("chat-menu-panel").is_none()),
                    "{what}"
                );
            }
        }
    }
    file.write("base: floating; menu.opening: pop; motion.length: 2;");
    follow(&app, vcx, &file);
    // Applying a style asks the system again, so after it.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    rest(vcx);
    let before = pictures(vcx);
    chat_menu(&app, vcx, true);
    assert_eq!((pictures(vcx), asked(vcx)), (before, 0), "reduced motion");
}

#[gpui_kit::test]
fn short_movements_take_as_long_as_the_style_says(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-length");
    let file = Named::new("length");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    let usual = vcx.update(|_, cx| cx.theme().motion.duration_normal);
    for (length, times) in [("0.5", 0.5), ("2", 2.), ("1", 1.)] {
        file.write(&format!("base: classic; motion.length: {length};"));
        follow(&app, vcx, &file);
        let kit = vcx.update(|_, cx| cx.theme().motion.duration_normal);
        assert_eq!(kit, usual.mul_f32(times), "the kit's, {length}");
        let ours = vcx.update(|_, _| short(MENU_ENTER_DURATION));
        assert_eq!(ours, MENU_ENTER_DURATION.mul_f32(times), "{length}");
    }
}

/// The soft line is below the bubble, takes no room, and high contrast has
/// none.
#[gpui_kit::test]
fn a_bubble_has_its_shadow_below(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-shadow");
    let file = Named::new("shadow");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    let shadows = |vcx: &mut VisualTestContext| {
        vcx.update(|window, _| {
            let scene = window.rendered_scene();
            scene
                .shadows
                .iter()
                .filter(|shadow| shadow.inset == false.into())
                .count()
        })
    };
    for base in BASES {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        rest(vcx);
        let (without, row) = (shadows(vcx), bounds(vcx, ("row", 101_u64)));
        for (size, strength) in [(1., 0.05), (6., 0.5)] {
            file.write(&format!(
                "base: {base}; bubble.shadow: soft; bubble.shadow.size: {size};
                bubble.shadow.strength: {strength};"
            ));
            follow(&app, vcx, &file);
            rest(vcx);
            assert!(shadows(vcx) >= without + 3, "one for each message, {base}");
            assert_eq!(bounds(vcx, ("row", 101_u64)), row, "no room, {base}");
        }
        app.update(vcx, |app, cx| {
            app.set_appearance(cx, |prefs| {
                prefs.theme = quill::settings::ThemeChoice::HighContrast
            });
        });
        rest(vcx);
        let contrast = shadows(vcx);
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        rest(vcx);
        assert_eq!(contrast, shadows(vcx), "none in high contrast, {base}");
        app.update(vcx, |app, cx| {
            app.set_appearance(cx, |prefs| {
                prefs.theme = quill::settings::ThemeChoice::Light
            });
        });
    }
}

/// The person's font wins over the style's, and a font that is not there
/// leaves Quill's and says so.
#[gpui_kit::test]
fn a_style_names_the_font_and_a_choice_wins(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-font");
    let file = Named::new("font");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    // What Quill asks for: the tests' text system has no fonts of its own and
    // calls the first one it hears of the system's.
    let font = |vcx: &mut VisualTestContext| {
        app.update(vcx, |app, cx| {
            let own = app.appearance.font_family.clone();
            let style = app.style().font().to_string();
            interface_font(&own, &style, cx)
        })
    };
    let usual = font(vcx);
    assert_ne!(usual, "Open Sans", "the default stays");
    let other = vcx.update(|_, cx| {
        let all = gpui_kit::component::theme::installed_font_names(cx);
        let mut all = all.iter().filter(|name| !name.starts_with('.'));
        all.find(|name| *name != "Open Sans" && **name != usual)
            .cloned()
    });
    for base in BASES {
        file.write(&format!("base: {base}; font.family: \"open sans\";"));
        follow(&app, vcx, &file);
        assert_eq!(font(vcx), "Open Sans", "{base}");
        if let Some(other) = &other {
            app.update(vcx, |app, cx| {
                app.set_appearance(cx, |prefs| prefs.font_family = other.clone());
            });
            assert_eq!(font(vcx), *other, "the person's, {base}");
            app.update(vcx, |app, cx| {
                app.set_appearance(cx, |prefs| prefs.font_family.clear());
            });
        }
        file.write(&format!("base: {base};\nfont.family: \"No Such Letters\";"));
        follow(&app, vcx, &file);
        let drawn = app.read_with(vcx, |app, _| {
            let style = app.appearance.style.as_ref();
            style.map(|style| style.font().to_string())
        });
        assert_eq!(drawn.as_deref(), Some("No Such Letters"), "{base}");
        assert_eq!(font(vcx), usual, "{base}");
        let notes = app.read_with(vcx, |app, _| app.style_notes_for_tests());
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].to_string().contains("No Such Letters"),
            "{notes:?}"
        );
    }
}

/// Under a tail there is only blur, at the largest shadow and at the least.
#[gpui_kit::test]
fn the_shadow_of_a_tail_is_blurred(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-tail-shadow");
    let file = Named::new("tail-shadow");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    // The paths of the frame, and its shadows that are blurred and not.
    let painted = |vcx: &mut VisualTestContext| {
        vcx.update(|window, _| {
            let scene = window.rendered_scene();
            let blurred = scene.shadows.iter().filter(|s| s.blur_radius.as_f32() > 0.);
            let blurred = blurred.count();
            (scene.paths.len(), blurred, scene.shadows.len() - blurred)
        })
    };
    for base in BASES {
        let tails = format!("base: {base}; bubble.tail: last_in_run;");
        file.write(&tails);
        follow(&app, vcx, &file);
        rest(vcx);
        let without = painted(vcx);
        assert!(without.0 > 0, "there are tails, {base}");
        file.write(&format!("base: {base}; bubble.shadow: soft;"));
        follow(&app, vcx, &file);
        rest(vcx);
        let bubbles = painted(vcx).1;
        for (size, strength) in [(1, "0.05"), (6, "0.5")] {
            file.write(&format!(
                "{tails} bubble.shadow: soft; bubble.shadow.size: {size};
                bubble.shadow.strength: {strength};"
            ));
            follow(&app, vcx, &file);
            rest(vcx);
            let with = painted(vcx);
            assert_eq!(with.0, without.0, "no other shape than the tails, {base}");
            assert_eq!(with.2, without.2, "nothing without blur, {base}");
            assert!(with.1 > bubbles, "the tails have a shadow, {base}");
        }
    }
}

/// The pinned message's line cuts no letter of Open Sans, and the bar is as
/// high as it was.
#[gpui_kit::test]
fn a_compact_pinned_line_has_room_for_open_sans(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-pinned-line");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |prefs| prefs.density = quill::density::Density::Compact);
    });
    rest(vcx);
    let line = vcx.debug_bounds("pinned-preview").expect("the pinned bar");
    let needs = 14. * (2189. + 600.) / 2048.;
    assert!(line.size.height >= px(needs), "{line:?}");
    // The room is taken from around the line: the bar is as high as its shape
    // has it, and as `style_file_bar_tests` finds the other bars.
    let bar = bounds(vcx, "pinned-message-bar").size.height;
    let shape = app.read_with(vcx, |app, _| app.shape().pinned_bar_height);
    assert_eq!(bar, px(shape));
    assert_eq!(shape, 37.);
}

/// A style file switches the icons, Quill's and the kit's, as it is applied,
/// and another style switches them back. Until one asks, no icon asks.
#[gpui_kit::test]
fn a_style_switches_the_icons(cx: &mut TestAppContext) {
    use gpui_kit::component::{IconName, IconNamed, resolve_icon_path};
    let _prefs = own_appearance_prefs("quill-style-prefs-icons");
    let file = Named::new("icons");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    let drawn = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            let icons = [IconName::Bell, IconName::Close, IconName::LoaderCircle];
            icons.map(|icon| resolve_icon_path(icon.path(), cx).to_string())
        })
    };
    let usual = [
        "icons/bell.svg",
        "icons/close.svg",
        "icons/loader-circle.svg",
    ];
    let filled = [
        "icons/filled/bell.svg",
        "icons/filled/close.svg",
        "icons/loader-circle.svg",
    ];
    assert_eq!(drawn(vcx), usual, "without a style");
    for base in BASES {
        file.write(&format!("base: {base}; icon.set: filled;"));
        follow(&app, vcx, &file);
        assert_eq!(drawn(vcx), filled, "{base}");
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        assert_eq!(drawn(vcx), usual, "{base}");
    }
}

/// Where a device pixel is a whole one and the shadow is an odd size, the boxes
/// a tail's shadow is made of still meet without covering a row twice.
#[gpui_kit::test]
fn the_boxes_of_a_tail_s_shadow_do_not_overlap(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-tail-boxes");
    let file = Named::new("tail-boxes");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    let window = vcx.update(|window, _| window.window_handle());
    vcx.simulate_window_scale_factor_change(window, 1.);
    for size in [1, 2, 3, 5] {
        file.write(&format!(
            "base: classic; bubble.tail: last_in_run; bubble.shadow: soft;
            bubble.shadow.size: {size};"
        ));
        follow(&app, vcx, &file);
        rest(vcx);
        // A quarter of the tail's 10 high, or a pixel more; bubbles are higher.
        let boxes: Vec<_> = vcx.update(|window, _| {
            assert_eq!(window.scale_factor(), 1.);
            let shadows = window.rendered_scene().shadows.iter();
            let shapes = shadows.map(|shadow| shadow.shape_bounds);
            shapes.filter(|at| at.size.height.as_f32() <= 5.).collect()
        });
        assert!(boxes.len() >= 4, "size {size}: {boxes:?}");
        for (at, one) in boxes.iter().enumerate() {
            for other in boxes.iter().skip(at + 1).filter(|other| *other != one) {
                assert!(!one.intersects(other), "size {size}: {one:?} {other:?}");
            }
        }
    }
}
