//! The bar above the window content under both frames, and the settings
//! switch that only the platforms with a choice show.

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::window_frame::{
    FrameTitleBar, set_native, supported, titlebar_hidden, use_native, window_decorations,
};
use gpui_kit::WindowDecorations;
use gpui_kit::component::Root;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Context, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext,
    Window, WindowControlArea, div, point, px, size,
};
use quill::settings_catalog::Page;
use std::cell::Cell;
use std::rc::Rc;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

/// A clean Alt press and release, the `<ModifiersChangedEvent>` path
/// `menu_bar_tests::send_alt_tap` drives. It only synthesizes the `"alt"`
/// keystroke while the window is active.
fn send_alt_tap(vcx: &mut VisualTestContext) {
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_modifiers_change(Modifiers::none());
    frames(vcx);
}

struct BarView {
    native: bool,
    menu: bool,
    /// Clicks on the action, a plain clickable element like the update pill.
    clicks: Rc<Cell<usize>>,
}

impl Render for BarView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.clicks.clone();
        div().size_full().child(
            FrameTitleBar::new()
                .system_frame(self.native)
                .caption(
                    div()
                        .id("caption")
                        .debug_selector(|| "caption".into())
                        .child("Quill"),
                )
                .child(
                    div()
                        .id("action")
                        .debug_selector(|| "action".into())
                        .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                        .child("Search"),
                )
                .when(self.menu, |bar| {
                    bar.menu(
                        div()
                            .id("menu")
                            .debug_selector(|| "menu".into())
                            .child("File"),
                    )
                }),
        )
    }
}

fn bar(cx: &mut TestAppContext, native: bool) -> VisualTestContext {
    bar_with(cx, native, false)
}

fn bar_with(cx: &mut TestAppContext, native: bool, menu: bool) -> VisualTestContext {
    clickable_bar(cx, native, menu).0
}

/// The bar, its window and the action's click count.
fn clickable_bar(
    cx: &mut TestAppContext,
    native: bool,
    menu: bool,
) -> (VisualTestContext, AnyWindowHandle, Rc<Cell<usize>>) {
    cx.update(gpui_kit::init);
    let clicks = Rc::new(Cell::new(0));
    let view_clicks = clicks.clone();
    let handle = cx.open_window(size(px(600.), px(200.)), move |window, cx| {
        let view = cx.new(|_| BarView {
            native,
            menu,
            clicks: view_clicks,
        });
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    (vcx, handle.into(), clicks)
}

#[gpui_kit::test]
fn own_frame_shows_the_title_and_the_actions(cx: &mut TestAppContext) {
    let mut vcx = bar(cx, false);
    assert!(vcx.debug_bounds("caption").is_some());
    assert!(vcx.debug_bounds("action").is_some());
}

#[gpui_kit::test]
fn system_frame_keeps_only_the_actions_and_no_caption(cx: &mut TestAppContext) {
    let mut vcx = bar(cx, true);
    assert!(
        vcx.debug_bounds("caption").is_none(),
        "the OS shows the title"
    );
    let action = vcx.debug_bounds("action").expect("actions stay");
    // Right-aligned in the slim row.
    assert!(action.origin.x > px(300.));
}

#[gpui_kit::test]
fn own_frame_puts_the_menu_in_the_title_row(cx: &mut TestAppContext) {
    let mut vcx = bar_with(cx, false, true);
    let menu = vcx.debug_bounds("menu").expect("menu in the bar");
    let action = vcx.debug_bounds("action").expect("actions stay");
    assert!(
        vcx.debug_bounds("caption").is_none(),
        "menu replaces caption"
    );
    assert_eq!(menu.center().y, action.center().y, "one row");
    assert!(menu.origin.x < action.origin.x);
}

#[gpui_kit::test]
fn system_frame_puts_the_menu_beside_the_actions(cx: &mut TestAppContext) {
    let mut vcx = bar_with(cx, true, true);
    let menu = vcx.debug_bounds("menu").expect("menu in the row");
    let action = vcx.debug_bounds("action").expect("actions stay");
    assert_eq!(menu.center().y, action.center().y, "one row");
    assert!(menu.origin.x < px(100.));
    assert!(action.origin.x > px(300.));
}

/// The tags an agent's pointer meets at `at` (`redact::point_allowed`).
fn tags_at(vcx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>) -> Vec<String> {
    vcx.simulate_mouse_move(at, None, gpui_kit::Modifiers::none());
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.update(|window, _| {
        window
            .hovered_a11y_tags()
            .into_iter()
            .map(|tag| tag.to_string())
            .collect()
    })
}

#[gpui_kit::test]
fn own_frame_keeps_agents_off_the_bar_but_not_off_its_actions(cx: &mut TestAppContext) {
    use quill::agent::ui_driver::redact::{WINDOW_CHROME, WINDOW_CHROME_CONTENT, on_window_chrome};
    let mut vcx = bar_with(cx, false, true);
    let (Some(action), Some(menu), Some(drag_point)) = (
        vcx.debug_bounds("action"),
        vcx.debug_bounds("menu"),
        // The drag area between the menu and the actions.
        vcx.debug_bounds("action")
            .map(|action| gpui_kit::point(action.origin.x - px(40.), action.center().y)),
    ) else {
        panic!("bar drawn");
    };
    let drag = tags_at(&mut vcx, drag_point);
    assert_eq!(drag, [WINDOW_CHROME], "the drag area");
    assert!(on_window_chrome(&drag));
    let tags = tags_at(&mut vcx, menu.center());
    assert_eq!(tags, [WINDOW_CHROME_CONTENT, WINDOW_CHROME], "menu");
    assert!(!on_window_chrome(&tags), "menu");
    // The actions occlude the bar under them (issue #1601).
    let tags = tags_at(&mut vcx, action.center());
    assert_eq!(tags, [WINDOW_CHROME_CONTENT], "action");
    assert!(!on_window_chrome(&tags), "action");
}

/// Issue #1601: Windows asks which window control the pointer is over
/// (`WM_NCHITTEST`). Over the drag area it is the caption, which the system
/// moves the window from; over an action it must be the client area, or the
/// system's move loop swallows the release and the action never clicks.
/// With and without the in-window menu bar (Linux and Windows) leading the
/// row, as in the report.
#[gpui_kit::test]
fn own_frame_actions_are_client_area_not_caption(cx: &mut TestAppContext) {
    for menu in [false, true] {
        let (mut vcx, window, _) = clickable_bar(cx, false, menu);
        let action = vcx.debug_bounds("action").expect("bar drawn");
        let platform = cx.test_window(window);
        let mut area_at = |at| {
            vcx.simulate_mouse_move(at, None, Modifiers::none());
            platform.hit_test_window_control()
        };
        assert_eq!(
            area_at(point(action.origin.x - px(40.), action.center().y)),
            Some(WindowControlArea::Drag),
            "menu: {menu}"
        );
        assert_eq!(area_at(action.center()), None, "menu: {menu}");
    }
}

/// Issue #1601: a left press on an action that drifts a pixel before the
/// release clicks it. Before, the bar took the drift for a window move (the
/// test platform's `start_window_move` panics).
#[gpui_kit::test]
fn a_press_on_an_action_clicks_it_and_does_not_move_the_window(cx: &mut TestAppContext) {
    let (mut vcx, _, clicks) = clickable_bar(cx, false, false);
    let at = vcx.debug_bounds("action").expect("bar drawn").center();
    let drift = point(at.x + px(2.), at.y);
    vcx.simulate_mouse_move(at, None, Modifiers::none());
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(drift, Some(MouseButton::Left), Modifiers::none());
    vcx.simulate_mouse_up(drift, MouseButton::Left, Modifiers::none());
    assert_eq!(clicks.get(), 1);
}

/// Issue #1601: a right click on an action does not press it, even after a
/// left press whose release never came (Windows' move loop swallowed it).
#[gpui_kit::test]
fn a_right_click_on_an_action_does_not_press_it(cx: &mut TestAppContext) {
    let (mut vcx, _, clicks) = clickable_bar(cx, false, false);
    let at = vcx.debug_bounds("action").expect("bar drawn").center();
    vcx.simulate_mouse_move(at, None, Modifiers::none());
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    assert_eq!(clicks.get(), 0);
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    assert_eq!(clicks.get(), 0);
}

#[gpui_kit::test]
fn the_switch_is_offered_only_where_the_platform_allows_it(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(900.), px(600.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update_in(&mut vcx, |app, _, cx| {
        assert!(app.native_frame_section(false, cx).is_none());
        assert!(app.native_frame_section(true, cx).is_some());
        assert!(app.title_bar_section(false, cx).is_none());
        assert!(app.title_bar_section(true, cx).is_some());
        assert!(app.menu_bar_section(false, cx).is_none());
        assert!(app.menu_bar_section(true, cx).is_some());
    });
}

#[gpui_kit::test]
fn hiding_the_menu_bar_blocks_activation_and_dismisses_an_open_menu(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-show-menu-bar");
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(900.), px(600.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, _, cx| {
        assert!(app.appearance.show_menu_bar);
        assert!(!app.blocks_menu_bar_activation());
        app.set_appearance(cx, |a| a.show_menu_bar = false);
        assert!(app.blocks_menu_bar_activation());
        assert!(!app.menu_bar.read(cx).is_active());
        app.set_appearance(cx, |a| a.show_menu_bar = true);
        assert!(!app.blocks_menu_bar_activation());
    });
}

#[gpui_kit::test]
fn hiding_the_title_bar_removes_the_top_strip_and_blocks_menu_activation(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-show-title-bar");
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(900.), px(600.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));

    assert!(vcx.debug_bounds("title-strip-buttons").is_some());
    let bar_height = vcx.update(|window, _| window.find("title-bar").bounds().size.height);
    let menu_top_shown = vcx.update(|window, _| window.find("main-menu").bounds().top());
    assert!(bar_height > px(0.));
    assert!(menu_top_shown >= bar_height);

    app.update_in(&mut vcx, |app, _, cx| {
        assert!(app.appearance.show_title_bar);
        assert!(!app.blocks_menu_bar_activation());
        app.set_appearance(cx, |a| a.show_title_bar = false);
        // Alt/F10 can still reveal the menu bar while "Show menu bar" is on.
        assert!(!app.blocks_menu_bar_activation());
        assert!(!app.menu_bar.read(cx).is_active());
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));

    if supported() {
        assert!(
            vcx.debug_bounds("title-strip-buttons").is_none(),
            "search button and title strip are gone"
        );
        assert_eq!(
            vcx.update(|window, _| window.find("main-menu").bounds().top()),
            menu_top_shown - bar_height,
            "content shifts up into the reclaimed title bar height"
        );
        // Also holds with the system window frame on: no slim action row either.
        app.update_in(&mut vcx, |app, _, cx| {
            app.set_appearance(cx, |a| a.native_window_frame = true);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
        assert!(vcx.debug_bounds("title-strip-buttons").is_none());
        assert_eq!(
            vcx.update(|window, _| window.find("main-menu").bounds().top()),
            menu_top_shown - bar_height
        );
    } else {
        assert!(vcx.debug_bounds("title-strip-buttons").is_some());
    }

    app.update_in(&mut vcx, |app, _, cx| {
        app.set_appearance(cx, |a| {
            a.native_window_frame = false;
            a.show_title_bar = true;
        });
        assert!(!app.blocks_menu_bar_activation());
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    assert!(vcx.debug_bounds("title-strip-buttons").is_some());
    assert_eq!(
        vcx.update(|window, _| window.find("main-menu").bounds().top()),
        menu_top_shown
    );
}

#[gpui_kit::test]
fn toggling_show_title_bar_in_system_settings_hides_top_bar_and_menu_bar_switch_controls_alt_f10(
    cx: &mut TestAppContext,
) {
    if !supported() {
        return;
    }
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-system-title-bar-switch");
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    cx.update(crate::ui::setup_app_menus);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-settings-system");
    let handle = cx.open_window(size(px(1100.), px(900.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    frames(&mut vcx);

    let settings_top_shown = vcx
        .debug_bounds("settings-window")
        .expect("settings open")
        .top();
    assert!(settings_top_shown > px(0.));

    // Click "Show title bar" off.
    let title_switch = vcx.update(|window, _| window.find("general-show-title-bar").bounds());
    vcx.simulate_click(title_switch.center(), Modifiers::none());
    frames(&mut vcx);

    app.read_with(&vcx, |app, _| {
        assert!(!app.appearance.show_title_bar);
        assert!(app.appearance.show_menu_bar);
    });
    assert!(vcx.debug_bounds("title-strip-buttons").is_none());
    assert_eq!(
        vcx.debug_bounds("settings-window")
            .expect("settings open")
            .top(),
        px(0.),
        "settings window fills the top of the window"
    );

    // With the title bar hidden, "Show menu bar" stays enabled and turns the
    // Alt/F10 temporary strip off.
    let menu_switch = vcx.update(|window, _| window.find("general-show-menu-bar").bounds());
    vcx.simulate_click(menu_switch.center(), Modifiers::none());
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert!(!app.appearance.show_menu_bar);
    });

    // Close Settings: only the switch blocks activation, not a layer over the
    // main window, so neither F10 nor Alt revives the menu bar.
    app.update(&mut vcx, |app, cx| {
        app.close_settings();
        cx.notify();
    });
    frames(&mut vcx);
    assert!(vcx.debug_bounds("settings-window").is_none());
    app.read_with(&vcx, |app, _| {
        assert!(app.blocks_menu_bar_activation());
        assert!(!app.menu_bar_blocking_layer_open());
    });
    vcx.simulate_keystrokes("f10");
    frames(&mut vcx);
    app.read_with(&vcx, |app, cx| {
        assert!(!app.menu_bar.read(cx).is_active(), "F10 stays ignored");
    });
    send_alt_tap(&mut vcx);
    app.read_with(&vcx, |app, cx| {
        assert!(!app.menu_bar.read(cx).is_active(), "Alt stays ignored");
    });

    // Reopen Settings on System and turn "Show menu bar" back on while the
    // title bar stays hidden. Closing Settings leaves nothing blocking the
    // hidden bar, so Alt and F10 reveal it again.
    app.update(&mut vcx, |app, cx| {
        app.open_settings(Some(Page::System), cx);
        cx.notify();
    });
    frames(&mut vcx);
    let menu_switch = vcx.update(|window, _| window.find("general-show-menu-bar").bounds());
    vcx.simulate_click(menu_switch.center(), Modifiers::none());
    frames(&mut vcx);
    app.read_with(&vcx, |app, _| {
        assert!(app.appearance.show_menu_bar);
    });
    app.update(&mut vcx, |app, cx| {
        app.close_settings();
        cx.notify();
    });
    frames(&mut vcx);
    assert!(vcx.debug_bounds("settings-window").is_none());
    app.read_with(&vcx, |app, _| {
        assert!(!app.blocks_menu_bar_activation());
        assert!(!app.menu_bar_blocking_layer_open());
    });

    vcx.simulate_keystrokes("f10");
    frames(&mut vcx);
    app.read_with(&vcx, |app, cx| {
        assert!(
            app.menu_bar.read(cx).is_active(),
            "F10 reveals the hidden menu bar"
        );
    });
    vcx.simulate_keystrokes("f10");
    frames(&mut vcx);
    app.read_with(&vcx, |app, cx| {
        assert!(!app.menu_bar.read(cx).is_active());
    });

    send_alt_tap(&mut vcx);
    app.read_with(&vcx, |app, cx| {
        assert!(
            app.menu_bar.read(cx).is_active(),
            "Alt reveals the hidden menu bar"
        );
    });
    vcx.simulate_keystrokes("escape");
    frames(&mut vcx);
    app.read_with(&vcx, |app, cx| {
        assert!(!app.menu_bar.read(cx).is_active());
    });

    // Reopen Settings on System and click "Show title bar" back on.
    app.update(&mut vcx, |app, cx| {
        app.open_settings(Some(Page::System), cx);
        cx.notify();
    });
    frames(&mut vcx);
    let title_switch = vcx.update(|window, _| window.find("general-show-title-bar").bounds());
    vcx.simulate_click(title_switch.center(), Modifiers::none());
    frames(&mut vcx);

    app.read_with(&vcx, |app, _| {
        assert!(app.appearance.show_title_bar);
        assert!(app.appearance.show_menu_bar);
    });
    assert!(vcx.debug_bounds("title-strip-buttons").is_some());
    assert_eq!(
        vcx.debug_bounds("settings-window")
            .expect("settings open")
            .top(),
        settings_top_shown
    );
}

/// One test: the choice is a process-wide static.
#[test]
fn native_choice_follows_the_saved_value_where_the_platform_allows_it() {
    set_native(false);
    assert!(set_native(true));
    assert!(!set_native(true));
    assert_eq!(use_native(), supported());
    assert_eq!(titlebar_hidden(), !supported());
    assert_eq!(
        window_decorations(),
        cfg!(target_os = "linux").then_some(WindowDecorations::Server)
    );
    assert!(set_native(false));
    assert!(!use_native());
    assert!(titlebar_hidden());
    assert_eq!(
        window_decorations(),
        cfg!(target_os = "linux").then_some(WindowDecorations::Client)
    );
}

#[test]
fn traffic_lights_stay_centred_on_a_shorter_bar() {
    use gpui_kit::component::TITLE_BAR_HEIGHT;
    let default = gpui_kit::point(px(12.), px(17.));
    assert_eq!(super::traffic_lights_at(default, TITLE_BAR_HEIGHT), default);
    assert_eq!(
        super::traffic_lights_at(default, TITLE_BAR_HEIGHT - px(8.)),
        gpui_kit::point(px(12.), px(13.))
    );
}

/// Floating's strip has no lower line under either frame: the line is set
/// first (the kit's bar, the system frame's row) and the strip takes it
/// away; Classic's keeps it.
#[gpui_kit::test]
fn a_bare_strip_takes_the_line_away_and_a_lined_one_keeps_it(_cx: &mut TestAppContext) {
    use crate::ui::chrome::frames::title_strip;
    use gpui_kit::component::TitleBar;
    use quill::layout_style::Look;
    let bottom = |mut this: gpui_kit::Div| this.style().border_widths.bottom;
    let row = || div().border_b_1();
    assert_eq!(bottom(title_strip(row(), Look::Lines)), Some(px(1.).into()));
    assert_eq!(bottom(title_strip(row(), Look::Cards)), Some(px(0.).into()));
    let mut kit = title_strip(TitleBar::new(), Look::Lines);
    assert_eq!(
        kit.style().border_widths.bottom,
        None,
        "the kit's own line stays"
    );
    let mut kit = title_strip(TitleBar::new(), Look::Cards);
    assert_eq!(kit.style().border_widths.bottom, Some(px(0.).into()));
}
