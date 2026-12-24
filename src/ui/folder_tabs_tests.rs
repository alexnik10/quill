//! The folder tabs' sliding indicator: it springs when the selection moves
//! and jumps when only the selected tab's width changes (a badge appearing),
//! which is what tdesktop does (`DiscreteSlider::setSelectedSection` animates,
//! `ChatsFiltersTabs::setUnreadCount` does not).

use gpui_kit::IntoElement;
use gpui_kit::component::Root;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Context, Entity, ParentElement, Render, Styled, TestAppContext, VisualTestContext,
    Window, div, px, size,
};
use std::time::Duration;

struct Strip {
    selected: usize,
    badge: bool,
    jitter: f32,
}

impl Render for Strip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let badge_width = (if self.badge { 40. } else { 4. }) + self.jitter;
        div().w(px(500.)).child(
            TabBar::new("test-folder-tabs")
                .underline()
                .selected_index(self.selected)
                .child(
                    Tab::new()
                        .label("All")
                        .suffix(div().w(px(badge_width)).h(px(10.))),
                )
                .child(Tab::new().label("Work"))
                .child(Tab::new().label("News")),
        )
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
}

fn open(cx: &mut TestAppContext) -> Option<(VisualTestContext, Entity<Strip>)> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(false);
    });
    let mut view = None;
    let handle = cx.open_window(size(px(600.), px(200.)), |window, cx| {
        let strip = cx.new(|_| Strip {
            selected: 0,
            badge: false,
            jitter: 0.,
        });
        view = Some(strip.clone());
        Root::new(strip, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    for _ in 0..4 {
        frame(&mut vcx);
    }
    view.map(|strip| (vcx, strip))
}

#[gpui_kit::test]
fn indicator_jumps_when_a_badge_resizes_the_selected_tab(cx: &mut TestAppContext) {
    let Some((mut vcx, strip)) = open(cx) else {
        panic!("window did not open");
    };
    let before = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    strip.update(&mut vcx, |s, cx| {
        s.badge = true;
        cx.notify();
    });
    // Only a few 16 ms frames pass: a 280 ms spring would still be near the
    // old width.
    for _ in 0..4 {
        frame(&mut vcx);
    }
    let after = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    assert!(
        (after.size.width - (before.size.width + px(36.))).abs() < px(1.),
        "indicator width {:?} should match the resized tab (was {:?})",
        after.size.width,
        before.size.width
    );
}

#[gpui_kit::test]
fn indicator_still_springs_when_the_selection_moves(cx: &mut TestAppContext) {
    let Some((mut vcx, strip)) = open(cx) else {
        panic!("window did not open");
    };
    let start = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    strip.update(&mut vcx, |s, cx| {
        s.selected = 2;
        cx.notify();
    });
    for _ in 0..3 {
        frame(&mut vcx);
    }
    let mid = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    assert!(mid.origin.x > start.origin.x, "indicator moves");
    for _ in 0..60 {
        frame(&mut vcx);
    }
    let end = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    assert!(
        end.origin.x > mid.origin.x,
        "still travelling after 3 frames"
    );
}

#[gpui_kit::test]
fn indicator_ignores_subpixel_bounds_jitter_mid_spring(cx: &mut TestAppContext) {
    let Some((mut vcx, strip)) = open(cx) else {
        panic!("window did not open");
    };
    strip.update(&mut vcx, |s, cx| {
        s.selected = 2;
        cx.notify();
    });
    for _ in 0..2 {
        frame(&mut vcx);
    }
    let before_jitter = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    // Subpixel width change (<= 0.5 px) while a selection spring is running
    // must not bump the jump counter and snap the indicator to the target.
    strip.update(&mut vcx, |s, cx| {
        s.jitter = 0.25;
        cx.notify();
    });
    frame(&mut vcx);
    let after_jitter = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    for _ in 0..60 {
        frame(&mut vcx);
    }
    let settled = vcx.debug_bounds("tab-indicator").expect("indicator drawn");
    assert!(
        after_jitter.origin.x >= before_jitter.origin.x,
        "indicator should not rewind on subpixel jitter"
    );
    assert!(
        settled.origin.x - after_jitter.origin.x > px(5.),
        "subpixel jitter should keep the spring running instead of snapping ({after_jitter:?} vs {settled:?})"
    );
}

#[gpui_kit::test]
fn classic_folder_switch_springs_underline_on_animation_layer(cx: &mut TestAppContext) {
    use super::FolderSlotKind;
    use crate::ui::app::QuillApp;
    use crate::ui::appearance::own_appearance_prefs;
    use crate::ui::keybindings::bind_keys;
    use crate::ui::screenshot_demo::ScreenshotDemo;
    use crate::ui::shell::QuillShell;
    use gpui_kit::Focusable;
    use quill::layout_style::LayoutStyle;

    let _prefs = own_appearance_prefs("quill-classic-folder-switch");
    quill::settings::use_isolated_app_root(quill::scratch::process_dir(
        "quill-classic-folder-switch",
    ));
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(false));
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1200.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.layout = LayoutStyle::Classic);
    });
    vcx.run_until_parked();
    for _ in 0..4 {
        vcx.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
        });
        vcx.run_until_parked();
    }
    let _ = crate::ui::frame_clock::frames_over(&mut vcx, 1);

    let start = app
        .read_with(&vcx, |app, _| app.folders.tabs_underline.drawn_bounds())
        .expect("underline drawn");

    // Switch to the Unread folder slot via the folder-tab action path.
    app.update(&mut vcx, |app, cx| {
        app.select_folder_slot(FolderSlotKind::Unread, cx);
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
    // The tab list moves its Tab stop to the new folder and draws its view
    // once more on the next frame (gpui-base `tabs.rs`); that frame belongs
    // to the switch, not to the spring.
    vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    let _ = crate::ui::frame_clock::take_slice_renders();

    // Advance a few 16ms frames: the underline should spring toward Unread
    // solely on Sidebar's live AnimationLayer without re-rendering Sidebar.
    for _ in 0..3 {
        vcx.executor().advance_clock(Duration::from_millis(16));
        vcx.run_until_parked();
    }
    let mid = app
        .read_with(&vcx, |app, _| app.folders.tabs_underline.drawn_bounds())
        .expect("underline drawn mid-spring");
    assert!(
        mid.origin.x > start.origin.x,
        "underline indicator should spring toward Unread ({start:?} -> {mid:?})"
    );

    let drawn = crate::ui::frame_clock::frames_over(&mut vcx, 1);
    let end = app
        .read_with(&vcx, |app, _| app.folders.tabs_underline.drawn_bounds())
        .expect("underline drawn settled");
    assert!(
        end.origin.x > mid.origin.x,
        "underline indicator should continue settling smoothly ({mid:?} -> {end:?})"
    );
    assert!(
        drawn.get("animation layer").copied().unwrap_or(0) > 5,
        "underline spring should tick on animation layer: {drawn:?}"
    );
    assert_eq!(
        drawn.get("sidebar"),
        None,
        "underline spring frames must leave cached Sidebar untouched: {drawn:?}"
    );
    assert_eq!(
        drawn.get("app"),
        None,
        "underline spring frames must not re-render QuillApp: {drawn:?}"
    );

    // Once settled, no idle animation layer ticks continue.
    let idle = crate::ui::frame_clock::frames_over(&mut vcx, 1);
    assert_eq!(
        idle.get("animation layer"),
        None,
        "settled underline must stop ticking: {idle:?}"
    );
}

struct OverflowA11yTabBarHarness {
    before: gpui_kit::FocusHandle,
    scroll_handle: gpui_kit::ScrollHandle,
    selected_index: usize,
    menu_actions: Option<std::rc::Rc<std::cell::RefCell<Vec<usize>>>>,
}

impl Render for OverflowA11yTabBarHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::component::menu::PopupMenuItem;

        let tabs = (0..5).map(|ix| {
            Tab::new()
                .debug_selector(move || format!("overflow-a11y-tab-{ix}"))
                .label(format!("Tab {ix}"))
                .w(px(60.))
        });
        let mut bar = TabBar::new("overflow-a11y-tabs")
            .aria_label("Chat Folders")
            .track_scroll(&self.scroll_handle)
            .selected_index(self.selected_index)
            .suffix(div().w(px(20.)).h(px(20.)))
            .children(tabs);
        if let Some(actions) = self.menu_actions.clone() {
            bar = bar.context_menu(move |ix, menu, _, _| {
                let actions = actions.clone();
                menu.item(
                    PopupMenuItem::new("Close")
                        .on_click(move |_, _, _| actions.borrow_mut().push(ix)),
                )
            });
        }
        div()
            .size_full()
            .child(
                div()
                    .id("tb-before")
                    .size(px(10.))
                    .track_focus(&self.before),
            )
            .child(div().w(px(150.)).child(bar))
    }
}

fn settle_a11y_frames(vcx: &mut VisualTestContext) {
    for _ in 0..4 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
    }
}

fn open_tab_bar(
    cx: &mut TestAppContext,
    direction: gpui_base::LayoutDirection,
    selected_index: usize,
    menu_actions: Option<std::rc::Rc<std::cell::RefCell<Vec<usize>>>>,
) -> (
    gpui_kit::ScrollHandle,
    gpui_kit::FocusHandle,
    &mut VisualTestContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        direction.set_global(cx);
    });
    let sh = gpui_kit::ScrollHandle::new();
    let (view, vcx) = cx.add_window_view({
        let sh = sh.clone();
        move |window, cx| {
            let before = cx.focus_handle().tab_stop(true);
            before.focus(window, cx);
            OverflowA11yTabBarHarness {
                before,
                scroll_handle: sh,
                selected_index,
                menu_actions,
            }
        }
    });
    let before = view.read_with(vcx, |this, _| this.before.clone());
    settle_a11y_frames(vcx);
    (sh, before, vcx)
}

fn assert_tab_horizontally_visible(
    scroll_handle: &gpui_kit::ScrollHandle,
    child_ix: usize,
    context: &str,
) {
    let viewport = scroll_handle.bounds();
    let item = scroll_handle
        .bounds_for_item(child_ix)
        .unwrap_or_else(|| panic!("missing scroll item {child_ix} ({context})"));
    let offset_x = scroll_handle.offset().x;
    let on_screen_left = item.left() + offset_x;
    let on_screen_right = item.right() + offset_x;
    let eps = px(1.);
    assert!(
        on_screen_left >= viewport.left() - eps && on_screen_right <= viewport.right() + eps,
        "{context}: item {child_ix} on-screen [{:?}, {:?}] (content {:?}, offset {:?}) must be inside viewport [{:?}, {:?}]",
        on_screen_left,
        on_screen_right,
        item,
        scroll_handle.offset(),
        viewport.left(),
        viewport.right(),
    );
}

#[gpui_kit::test]
fn tab_bar_aria_label_and_keyboard_focus_reveal_in_ltr_and_rtl(cx: &mut TestAppContext) {
    use gpui_base::LayoutDirection;
    use gpui_kit::Role;

    // --- LTR ---
    let (sh, _, vcx) = open_tab_bar(cx, LayoutDirection::Ltr, 0, None);

    let tree = vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window
            .a11y_tree_snapshot()
            .expect("a11y tree snapshot after forced draw")
    });
    let tab_list = tree
        .nodes
        .iter()
        .find(|node| node.role == Role::TabList)
        .expect("Role::TabList node");
    assert_eq!(tab_list.label.as_deref(), Some("Chat Folders"));
    assert_eq!(tab_list.size_of_set, Some(5));
    assert!(
        sh.max_offset().x > px(0.),
        "LTR tab bar must overflow for reveal test"
    );

    // Enter tab list on logical tab 0, move Right -> 1 -> Right -> 2.
    vcx.update(|window, cx| window.focus_next(cx));
    vcx.simulate_keystrokes("right");
    vcx.simulate_keystrokes("right");
    settle_a11y_frames(vcx);
    assert_tab_horizontally_visible(&sh, 2, "LTR after Right to tab 2");

    // End reveals last tab (4).
    vcx.simulate_keystrokes("end");
    settle_a11y_frames(vcx);
    assert_tab_horizontally_visible(&sh, 4, "LTR after End");
    assert!(sh.offset().x < px(0.));

    // Home returns to first tab (0).
    vcx.simulate_keystrokes("home");
    settle_a11y_frames(vcx);
    assert_tab_horizontally_visible(&sh, 0, "LTR after Home");
    assert_eq!(sh.offset().x, px(0.));

    // --- RTL ---
    let (rtl_sh, _, rtl_vcx) = open_tab_bar(cx, LayoutDirection::Rtl, 0, None);
    assert!(
        rtl_sh.max_offset().x > px(0.),
        "RTL tab bar must overflow for reveal test"
    );
    // In RTL with a suffix, child 0 is `last_empty_space` (`leading == 1`), so
    // logical tab `ix` sits at `#tabs-inner` child index `1 + (5 - 1 - ix) = 5 - ix`.
    let rtl_child_ix = |logical_ix: usize| 5 - logical_ix;
    assert_tab_horizontally_visible(&rtl_sh, rtl_child_ix(0), "RTL initial tab 0");

    // Enter tab list on logical tab 0, move Left -> 1 -> Left -> 2.
    rtl_vcx.update(|window, cx| window.focus_next(cx));
    rtl_vcx.simulate_keystrokes("left");
    rtl_vcx.simulate_keystrokes("left");
    settle_a11y_frames(rtl_vcx);
    assert_tab_horizontally_visible(&rtl_sh, rtl_child_ix(2), "RTL after Left to tab 2");

    // End reveals last logical tab (4, physically leftmost).
    rtl_vcx.simulate_keystrokes("end");
    settle_a11y_frames(rtl_vcx);
    assert_tab_horizontally_visible(&rtl_sh, rtl_child_ix(4), "RTL after End");

    // Home returns to first logical tab (0, physically rightmost).
    rtl_vcx.simulate_keystrokes("home");
    settle_a11y_frames(rtl_vcx);
    assert_tab_horizontally_visible(&rtl_sh, rtl_child_ix(0), "RTL after Home");
    assert_eq!(rtl_sh.offset().x, -rtl_sh.max_offset().x);
}

#[gpui_kit::test]
fn tab_bar_tab_entry_reveals_offscreen_selected_tab_and_does_not_snap_back(
    cx: &mut TestAppContext,
) {
    use gpui_base::LayoutDirection;
    use gpui_kit::Keystroke;

    // 1. Entering an overflowing bar whose selected tab (4) is off-screen
    //    via `Tab` reveals tab 4 automatically.
    let (sh, _, vcx) = open_tab_bar(cx, LayoutDirection::Ltr, 4, None);
    assert_eq!(sh.offset().x, px(0.));

    vcx.update(|window, cx| window.focus_next(cx));
    settle_a11y_frames(vcx);
    assert!(sh.offset().x < px(0.));
    assert_tab_horizontally_visible(&sh, 4, "Tab entry onto off-screen selected tab 4");

    // 2. Entering tab 0 via `Tab` and immediately moving with `Right` before
    //    the deferred prepaint callback flushes must reveal tab 1 (and its
    //    right neighbour peek) and never snap back to tab 0 (`0.`).
    let (sh2, _, vcx2) = open_tab_bar(cx, LayoutDirection::Ltr, 0, None);
    vcx2.update(|window, cx| {
        window.focus_next(cx);
        window.draw(cx).clear(cx);
        window.dispatch_keystroke(Keystroke::parse("right").expect("right key"), cx);
    });
    settle_a11y_frames(vcx2);
    assert!(
        sh2.offset().x < px(0.),
        "Tab -> Right must keep tab 1 revealed without snapping back to tab 0 (offset={:?})",
        sh2.offset().x
    );
    assert_tab_horizontally_visible(&sh2, 1, "Tab -> Right must stay revealed on tab 1");
}

#[gpui_kit::test]
fn tab_bar_right_clicking_clipped_unfocused_tab_opens_menu_without_scrolling(
    cx: &mut TestAppContext,
) {
    use gpui_base::LayoutDirection;
    use gpui_kit::{Modifiers, MouseButton, point};
    use std::cell::RefCell;
    use std::rc::Rc;

    let actions = Rc::new(RefCell::new(Vec::new()));
    let (sh, before, vcx) = open_tab_bar(cx, LayoutDirection::Ltr, 0, Some(actions.clone()));

    let viewport = sh.bounds();
    const TAB_SELECTORS: [&str; 5] = [
        "overflow-a11y-tab-0",
        "overflow-a11y-tab-1",
        "overflow-a11y-tab-2",
        "overflow-a11y-tab-3",
        "overflow-a11y-tab-4",
    ];
    let (clipped_ix, click_pos) = (1..5)
        .find_map(|ix| {
            let selector = TAB_SELECTORS.get(ix).copied()?;
            let bounds = vcx.debug_bounds(selector)?;
            (bounds.left() < viewport.right() - px(2.) && bounds.right() > viewport.right())
                .then(|| (ix, point(bounds.left() + px(4.), bounds.center().y)))
        })
        .expect("clipped unfocused tab at right edge of viewport");

    assert_eq!(sh.offset().x, px(0.));
    vcx.simulate_mouse_down(click_pos, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(click_pos, MouseButton::Right, Modifiers::default());
    settle_a11y_frames(vcx);

    // Right-clicking opens the menu without scrolling the bar.
    assert_eq!(
        sh.offset().x,
        px(0.),
        "right-clicking clipped unfocused tab must not scroll the tab bar"
    );

    // Context menu opened for the clipped tab: clicking its item reports
    // `clipped_ix`, restores focus to `before` (proving the right-click never
    // moved focus onto the tab), and keeps scroll at `0`.
    let menu_tree = vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window
            .a11y_tree_snapshot()
            .expect("a11y tree snapshot with open tab context menu")
    });
    let item = menu_tree
        .nodes
        .iter()
        .find(|node| {
            node.role == gpui_kit::Role::MenuItem && node.label.as_deref() == Some("Close")
        })
        .and_then(|node| node.bounds)
        .expect("Close MenuItem bounds")
        .center();
    vcx.simulate_mouse_move(item, None, Modifiers::default());
    vcx.simulate_click(item, Modifiers::default());
    settle_a11y_frames(vcx);
    assert_eq!(*actions.borrow(), vec![clipped_ix]);
    assert_eq!(
        sh.offset().x,
        px(0.),
        "closing right-click menu on clipped tab must not scroll the tab bar"
    );
    vcx.update(|window, _| {
        assert!(
            before.is_focused(window),
            "right-clicking unfocused tab must not steal focus onto the tab"
        );
    });
}
