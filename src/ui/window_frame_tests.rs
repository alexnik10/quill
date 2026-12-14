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
    AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size,
};

struct BarView {
    native: bool,
    menu: bool,
}

impl Render for BarView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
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
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(600.), px(200.)), move |window, cx| {
        let view = cx.new(|_| BarView { native, menu });
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
    vcx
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
    for (name, at) in [("action", action.center()), ("menu", menu.center())] {
        let tags = tags_at(&mut vcx, at);
        assert_eq!(tags, [WINDOW_CHROME_CONTENT, WINDOW_CHROME], "{name}");
        assert!(!on_window_chrome(&tags), "{name}");
    }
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
