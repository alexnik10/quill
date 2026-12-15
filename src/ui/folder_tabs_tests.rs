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
