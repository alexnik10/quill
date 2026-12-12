//! Deterministic tests for `AppMenuBar` keyboard navigation, `Alt`/`F10`
//! activation, `PopupMenu` step-back behavior, mouse/a11y handling, and Quill
//! main-window integration on Windows and Linux.
#![cfg(test)]
#![cfg(feature = "demo-capture")]
#![cfg(not(target_os = "macos"))]

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{Action, HasPopup, NodeId, Role};
use gpui_kit::component::menu::{AppMenuBar, PopupMenu, PopupMenuItem};
use gpui_kit::component::{FocusTrapElement, Root, TitleBar, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyBinding, KeyDownEvent, Keystroke, KeystrokeEvent, Menu, MenuItem, Modifiers,
    MouseButton, ParentElement, PinchEvent, Pixels, Point, Render, ScrollEvent,
    StatefulInteractiveElement, Styled, Subscription, TestAppContext, TouchEvent,
    VisualTestContext, Window, actions, div, point, px, size,
};
use quill::ids::{ChatId, FileId, MessageId};
use quill::telegram::envelope::{MessageContent, PhotoContent, PhotoSizeView};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

actions!(
    menu_bar_tests,
    [
        PrimaryAction,
        LastAction,
        SubmenuLeafAction,
        SecondMenuAction,
        BackgroundQuickLookAction,
        BlockedF10Action,
    ]
);

fn draw_frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..4 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn find_a11y_node(
    vcx: &mut VisualTestContext,
    role: Role,
    label: Option<&str>,
) -> Option<A11yNodeSnapshot> {
    vcx.update(|window, _| {
        let tree = window.a11y_tree_snapshot()?;
        tree.nodes
            .into_iter()
            .find(|node| node.role == role && (label.is_none() || node.label.as_deref() == label))
    })
}

fn find_a11y_nodes(
    vcx: &mut VisualTestContext,
    role: Role,
    label: Option<&str>,
) -> Vec<A11yNodeSnapshot> {
    vcx.update(|window, _| {
        window
            .a11y_tree_snapshot()
            .map(|tree| {
                tree.nodes
                    .into_iter()
                    .filter(|node| {
                        node.role == role && (label.is_none() || node.label.as_deref() == label)
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn a11y_focus(vcx: &mut VisualTestContext) -> Option<NodeId> {
    vcx.update(|window, _| window.a11y_tree_snapshot().and_then(|tree| tree.focus))
}

fn send_alt_tap(vcx: &mut VisualTestContext) {
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(vcx);
}

fn keystroke(spec: &'static str) -> Keystroke {
    Keystroke::parse(spec).unwrap_or_else(|err| panic!("valid keystroke spec {spec}: {err}"))
}

fn send_held_key(vcx: &mut VisualTestContext, spec: &'static str) {
    vcx.simulate_event(KeyDownEvent {
        keystroke: keystroke(spec),
        is_held: true,
        prefer_character_input: false,
    });
    draw_frames(vcx);
}

struct BareRoot {
    focus: FocusHandle,
    observed: Vec<(String, bool, bool)>,
    _sub: Subscription,
}

impl BareRoot {
    fn new(cx: &mut Context<Self>) -> Self {
        let _sub = cx.observe_keystrokes(|this, event: &KeystrokeEvent, window, _| {
            this.observed.push((
                event.keystroke.key.clone(),
                event.is_held,
                window.last_input_was_keyboard(),
            ));
        });
        Self {
            focus: cx.focus_handle(),
            observed: Vec::new(),
            _sub,
        }
    }
}

impl Render for BareRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().track_focus(&self.focus)
    }
}

struct HarnessView {
    menu_bar: Entity<AppMenuBar>,
    editor_focus: FocusHandle,
    secondary_focus: FocusHandle,
    blocked_key_focus: FocusHandle,
    show_bar: bool,
    bar_width: Option<Pixels>,
    title_bar_clicks: Rc<Cell<usize>>,
    trap_focus: Option<FocusHandle>,
    floating_popup: Option<Entity<PopupMenu>>,
    action_log: Vec<&'static str>,
}

impl HarnessView {
    fn new(menu_bar: Entity<AppMenuBar>, cx: &mut Context<Self>) -> Self {
        Self {
            menu_bar,
            editor_focus: cx.focus_handle().tab_stop(true).tab_index(0),
            secondary_focus: cx.focus_handle().tab_stop(true).tab_index(1),
            blocked_key_focus: cx.focus_handle(),
            show_bar: true,
            bar_width: None,
            title_bar_clicks: Rc::new(Cell::new(0)),
            trap_focus: None,
            floating_popup: None,
            action_log: Vec::new(),
        }
    }
}

impl Render for HarnessView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title_bar_clicks = self.title_bar_clicks.clone();

        let title_bar = div()
            .w_full()
            .on_any_mouse_down(move |_, _, _| {
                title_bar_clicks.set(title_bar_clicks.get() + 1);
            })
            .child(TitleBar::new().when(self.show_bar, |bar| {
                let container = match self.bar_width {
                    Some(width) => div().w(width).h_full(),
                    None => div().flex_1().h_full(),
                };
                bar.child(container.child(self.menu_bar.clone()))
            }));

        div()
            .id("harness-root")
            .key_context("HarnessRoot")
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &BackgroundQuickLookAction, _, _| {
                this.action_log.push("quicklook");
            }))
            .child(title_bar)
            .child(
                div()
                    .id("editor")
                    .role(Role::TextInput)
                    .aria_label("Editor")
                    .track_focus(&self.editor_focus)
                    .size(px(120.))
                    .on_action(cx.listener(|this, _: &PrimaryAction, _, _| {
                        this.action_log.push("primary");
                    }))
                    .on_action(cx.listener(|this, _: &LastAction, _, _| {
                        this.action_log.push("last");
                    }))
                    .on_action(cx.listener(|this, _: &SubmenuLeafAction, _, _| {
                        this.action_log.push("submenu_leaf");
                    }))
                    .on_action(cx.listener(|this, _: &SecondMenuAction, _, _| {
                        this.action_log.push("second_menu");
                    })),
            )
            .child(
                div()
                    .id("secondary")
                    .track_focus(&self.secondary_focus)
                    .size(px(80.)),
            )
            .child(
                div()
                    .id("blocked-f10")
                    .key_context("BlockedF10")
                    .track_focus(&self.blocked_key_focus)
                    .size(px(40.))
                    .on_action(|_: &BlockedF10Action, _, _| {}),
            )
            .when_some(self.trap_focus.clone(), |this, trap| {
                this.child(
                    div()
                        .id("focus-trap-host")
                        .focus_trap("test-trap", &trap)
                        .child(div().id("trap-inner").track_focus(&trap)),
                )
            })
            .when_some(self.floating_popup.clone(), |this, popup| this.child(popup))
    }
}

fn default_test_menus() -> Vec<Menu> {
    vec![
        Menu::new("File").items([
            MenuItem::separator(),
            MenuItem::action("Disabled First", PrimaryAction).disabled(true),
            MenuItem::action("Primary", PrimaryAction),
            MenuItem::submenu(Menu::new("More").items([
                MenuItem::action("Sub Leaf", SubmenuLeafAction),
                MenuItem::action("Sub Other", LastAction),
            ])),
            MenuItem::action("Last Item", LastAction),
            MenuItem::action("Disabled Last", LastAction).disabled(true),
            MenuItem::separator(),
        ]),
        Menu::new("Edit").items([MenuItem::action("Second Action", SecondMenuAction)]),
        Menu::new("View").items([MenuItem::action("View Action", LastAction)]),
    ]
}

fn open_harness(
    cx: &mut TestAppContext,
    build_menus: impl Fn() -> Vec<Menu>,
) -> (Entity<HarnessView>, Entity<AppMenuBar>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("space", BackgroundQuickLookAction, Some("HarnessRoot")),
            KeyBinding::new("f10", BlockedF10Action, Some("BlockedF10")),
        ]);
        let owned = build_menus().into_iter().map(Menu::owned).collect();
        cx.set_menus(build_menus());
        gpui_kit::component::GlobalState::global_mut(cx).set_app_menus(owned);
    });

    let view_slot = Rc::new(OnceCell::new());
    let bar_slot = Rc::new(OnceCell::new());
    let view_slot_in = view_slot.clone();
    let bar_slot_in = bar_slot.clone();

    let handle = cx.open_window(size(px(900.), px(600.)), move |window, cx| {
        let menu_bar = AppMenuBar::new(cx);
        let view = cx.new(|cx| HarnessView::new(menu_bar.clone(), cx));
        let editor_focus = view.read(cx).editor_focus.clone();
        editor_focus.focus(window, cx);
        let _ = view_slot_in.set(view.clone());
        let _ = bar_slot_in.set(menu_bar);
        Root::new(view, window, cx)
    });

    let view = view_slot.get().expect("harness view initialized").clone();
    let menu_bar = bar_slot.get().expect("menu bar initialized").clone();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    draw_frames(&mut vcx);
    (view, menu_bar, vcx)
}

fn open_quill_demo(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    cx.update(crate::ui::setup_app_menus);
    let slot = Rc::new(OnceCell::new());
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(760.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let _ = slot_in.set(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.get().expect("demo app initialized").clone();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    draw_frames(&mut vcx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    draw_frames(&mut vcx);
    (app, vcx)
}

fn popup_item_center(vcx: &mut VisualTestContext, label: &str) -> Point<Pixels> {
    let mut matches = find_a11y_nodes(vcx, Role::MenuItem, Some(label));
    let node = matches
        .pop()
        .unwrap_or_else(|| panic!("popup item {label:?} should exist"));
    node.bounds
        .unwrap_or_else(|| panic!("popup item {label:?} should have bounds"))
        .center()
}

fn popup_item_selected(vcx: &mut VisualTestContext, label: &str) -> bool {
    find_a11y_node(vcx, Role::MenuItem, Some(label)).is_some_and(|node| node.selected == Some(true))
}

fn menu_bar_expanded_label(vcx: &mut VisualTestContext, label: &str) -> Option<bool> {
    find_a11y_node(vcx, Role::MenuItem, Some(label))?;
    Some(find_a11y_node(vcx, Role::Menu, Some(label)).is_some())
}

#[gpui_kit::test]
fn alt_tap_and_interruption_rules_in_gpui(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let root_slot = Rc::new(OnceCell::new());
    let root_slot_in = root_slot.clone();
    let handle = cx.open_window(size(px(640.), px(480.)), move |window, cx| {
        let view = cx.new(BareRoot::new);
        let focus = view.read(cx).focus.clone();
        focus.focus(window, cx);
        let _ = root_slot_in.set(view.clone());
        Root::new(view, window, cx)
    });
    let root = root_slot.get().expect("bare root initialized").clone();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    draw_frames(&mut vcx);

    // Put the window into Mouse modality first, then verify a clean Alt tap
    // synthesizes `"alt"` with `is_held == false` and switches modality to Keyboard.
    vcx.simulate_click(point(px(20.), px(20.)), Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!vcx.update(|window, _| window.last_input_was_keyboard()));

    send_alt_tap(&mut vcx);
    let observed = root.read_with(&vcx, |root, _| root.observed.clone());
    assert_eq!(observed.last(), Some(&("alt".to_string(), false, true)));

    // KeyDown while Alt is held interrupts standalone Alt synthesis.
    root.update(&mut vcx, |root, _| root.observed.clear());
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_keystrokes("alt-f");
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(
        !root.read_with(&vcx, |root, _| root
            .observed
            .iter()
            .any(|(k, _, _)| k == "alt")),
        "Alt+Key must not synthesize standalone alt"
    );

    // Pointer click, scroll, pinch, and touch while Alt is held all interrupt synthesis.
    root.update(&mut vcx, |root, _| root.observed.clear());
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_mouse_down(point(px(15.), px(15.)), MouseButton::Left, Modifiers::alt());
    vcx.simulate_mouse_up(point(px(15.), px(15.)), MouseButton::Left, Modifiers::alt());
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(root.read_with(&vcx, |root, _| root.observed.is_empty()));

    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_event(ScrollEvent {
        modifiers: Modifiers::alt(),
        ..Default::default()
    });
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(root.read_with(&vcx, |root, _| root.observed.is_empty()));

    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_event(PinchEvent {
        modifiers: Modifiers::alt(),
        ..Default::default()
    });
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(root.read_with(&vcx, |root, _| root.observed.is_empty()));

    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_event(TouchEvent::default());
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(root.read_with(&vcx, |root, _| root.observed.is_empty()));

    // Additional modifier (Alt -> Alt+Shift -> none) must not synthesize Alt or Shift.
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_modifiers_change(Modifiers::alt() | Modifiers::shift());
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(root.read_with(&vcx, |root, _| root.observed.is_empty()));

    // Passive MouseMove between Alt press and release MUST NOT cancel standalone Alt tap.
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.simulate_mouse_move(point(px(40.), px(40.)), None, Modifiers::alt());
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(
        root.read_with(&vcx, |root, _| root.observed.clone()),
        vec![("alt".to_string(), false, true)]
    );

    // Inactive window must neither synthesize on release nor keep stale Alt on activation.
    root.update(&mut vcx, |root, _| root.observed.clear());
    vcx.deactivate_window();
    send_alt_tap(&mut vcx);
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.update(|window, _| window.activate_window());
    draw_frames(&mut vcx);
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(root.read_with(&vcx, |root, _| root.observed.is_empty()));

    // Real held KeyDown propagates `is_held == true`.
    send_held_key(&mut vcx, "f10");
    assert_eq!(
        root.read_with(&vcx, |root, _| root.observed.last().cloned()),
        Some(("f10".to_string(), true, true))
    );
}

#[gpui_kit::test]
fn alt_f10_entry_focus_ring_and_chords_guard(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());

    // Simulate mouse click on editor so last input modality starts as Mouse.
    vcx.simulate_click(point(px(40.), px(80.)), Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!vcx.update(|window, _| window.last_input_was_keyboard()));
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // Clean Alt tap focuses the first item, flips modality to Keyboard for focus ring.
    send_alt_tap(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| window.last_input_was_keyboard()));
    let file_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("File"))
        .expect("File item should exist in tree");
    assert_eq!(a11y_focus(&mut vcx), Some(file_node.id));
    assert_eq!(file_node.expanded, None);
    assert_eq!(file_node.has_popup, Some(HasPopup::Menu));

    // Held F10 auto-repeat while active must not bounce the menu bar closed.
    send_held_key(&mut vcx, "f10");
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // Second clean F10 toggles the menu bar closed and restores editor focus.
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, cx| editor_focus.is_focused(window)
        && window.focused(cx).as_ref() == Some(&editor_focus)));

    // Modified F10 chords must not activate the bar.
    vcx.simulate_keystrokes("shift-f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    vcx.simulate_keystrokes("ctrl-f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // Bound F10 action (`event.action.is_some()`) must not activate the bar.
    let blocked_focus = view.read_with(&vcx, |view, _| view.blocked_key_focus.clone());
    vcx.update(|window, cx| blocked_focus.focus(window, cx));
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // Hidden / unrendered menu bar ignores Alt and F10.
    view.update(&mut vcx, |view, cx| {
        view.show_bar = false;
        cx.notify();
    });
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    send_alt_tap(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
}

#[gpui_kit::test]
fn closed_bar_navigation_scroll_and_open_variants(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, || {
        let mut many_menus = default_test_menus();
        for idx in 4..=10 {
            many_menus.push(
                Menu::new(format!("Menu{idx}")).items([MenuItem::action("Item", LastAction)]),
            );
        }
        many_menus
    });
    view.update(&mut vcx, |view, cx| {
        view.bar_width = Some(px(180.));
        cx.notify();
    });
    draw_frames(&mut vcx);

    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    let file_id = find_a11y_node(&mut vcx, Role::MenuItem, Some("File"))
        .expect("File exists")
        .id;
    assert_eq!(a11y_focus(&mut vcx), Some(file_id));

    // Left from index 0 wraps to Menu10 and scrolls into view inside 180px viewport.
    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    let bar_bounds = find_a11y_node(&mut vcx, Role::MenuBar, None)
        .and_then(|n| n.bounds)
        .expect("bar bounds");
    let menu10 = find_a11y_node(&mut vcx, Role::MenuItem, Some("Menu10")).expect("Menu10 exists");
    assert_eq!(a11y_focus(&mut vcx), Some(menu10.id));
    let menu10_bounds = menu10.bounds.expect("Menu10 bounds");
    assert!(
        menu10_bounds.right() <= bar_bounds.right() + px(1.),
        "Menu10 {menu10_bounds:?} should scroll into bar viewport {bar_bounds:?}"
    );

    // Right wraps back to File, Home/End jump to ends.
    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(file_id));

    vcx.simulate_keystrokes("end");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(menu10.id));

    vcx.simulate_keystrokes("home");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(file_id));

    // Tab and Shift-Tab stay trapped in the menu bar while focused.
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(file_id));
    vcx.simulate_keystrokes("shift-tab");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(file_id));

    // Down / Enter / Space open the first enabled item ("Primary"); Up opens the last ("Last Item").
    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Primary"));
    assert!(!popup_item_selected(&mut vcx, "Disabled First"));

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(false));
    assert_eq!(a11y_focus(&mut vcx), Some(file_id));

    vcx.simulate_keystrokes("enter");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Primary"));

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("space");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Primary"));

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("up");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Last Item"));
    assert!(!popup_item_selected(&mut vcx, "Disabled Last"));
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
}

#[gpui_kit::test]
fn expanded_menu_and_submenu_keyboard_navigation(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());

    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Primary"));

    // Space and Tab are absorbed while expanded (no BackgroundQuickLookAction leak).
    vcx.simulate_keystrokes("space");
    vcx.simulate_keystrokes("tab");
    vcx.simulate_keystrokes("shift-tab");
    draw_frames(&mut vcx);
    assert!(view.read_with(&vcx, |view, _| view.action_log.is_empty()));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));

    // Down skips separators/disabled and selects submenu "More"; Right opens it.
    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "More"));
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());

    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Sub Leaf"));

    // Escape closes submenu back to parent ("More" still selected), second Escape returns to bar,
    // third Escape restores focus to editor.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());
    assert!(popup_item_selected(&mut vcx, "More"));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(false));
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    // Open File -> submenu More -> Left returns to parent -> Left switches to View menu.
    vcx.simulate_keystrokes("f10 down down right");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Sub Leaf"));
    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());
    assert!(popup_item_selected(&mut vcx, "More"));

    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "View"), Some(true));
    assert!(popup_item_selected(&mut vcx, "View Action"));

    // From submenu leaf item, Right switches to next top-level menu (Edit).
    vcx.simulate_keystrokes("right down right");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Sub Leaf"));
    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(true));
    assert!(popup_item_selected(&mut vcx, "Second Action"));

    // Enter executes action, dismisses bar, and restores focus.
    vcx.simulate_keystrokes("enter");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert_eq!(
        view.read_with(&vcx, |view, _| view.action_log.clone()),
        vec!["second_menu"]
    );
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    // Stationary hover after Escape/Left collapses submenu does not immediately reopen it until
    // actual MouseMove happens.
    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    let more_center = popup_item_center(&mut vcx, "More");
    vcx.simulate_mouse_move(more_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_some());

    vcx.simulate_keystrokes("right escape");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());
    assert!(popup_item_selected(&mut vcx, "More"));

    // Redraw without moving the pointer: submenu must stay collapsed.
    view.update(&mut vcx, |_, cx| cx.notify());
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());

    // Actual MouseMove over the row reopens the submenu.
    vcx.simulate_mouse_move(
        point(more_center.x + px(3.), more_center.y),
        None,
        Modifiers::none(),
    );
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_some());
}

#[gpui_kit::test]
fn mouse_toggle_hover_gap_and_right_click_safety(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());

    let file_bounds = find_a11y_node(&mut vcx, Role::MenuItem, Some("File"))
        .and_then(|n| n.bounds)
        .expect("File bounds");
    let edit_bounds = find_a11y_node(&mut vcx, Role::MenuItem, Some("Edit"))
        .and_then(|n| n.bounds)
        .expect("Edit bounds");
    let file_center = file_bounds.center();
    let edit_center = edit_bounds.center();

    // Left click opens File without selecting any item; clicking File again toggles closed and restores focus.
    vcx.simulate_click(file_center, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    assert!(!popup_item_selected(&mut vcx, "Primary"));

    vcx.simulate_click(file_center, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    // Hover switches dropdown only when Expanded (not when Focused).
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(false));
    vcx.simulate_mouse_move(edit_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(false));

    vcx.simulate_click(file_center, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    // Keyboard Left/Right stays on Edit with its first item selected even while the pointer rests on File.
    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(true));
    let second_action =
        find_a11y_node(&mut vcx, Role::MenuItem, Some("Second Action")).expect("Second Action");
    assert_eq!(a11y_focus(&mut vcx), Some(second_action.id));
    // Redraw without moving pointer: Edit must remain open (no spurious hover reclaim onto File).
    view.update(&mut vcx, |_, cx| cx.notify());
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(true));
    assert_eq!(a11y_focus(&mut vcx), Some(second_action.id));

    vcx.simulate_mouse_move(file_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(true));

    vcx.simulate_mouse_move(
        point(file_center.x + px(2.), file_center.y),
        None,
        Modifiers::none(),
    );
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    vcx.simulate_mouse_move(edit_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(true));
    vcx.simulate_click(edit_center, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // Clicking the 4px gap while Inactive reaches TitleBar; while active it closes the bar.
    let gap_point = point(
        (file_bounds.right() + edit_bounds.left()) * 0.5,
        file_center.y,
    );
    let before_clicks = view.read_with(&vcx, |view, _| view.title_bar_clicks.get());
    vcx.simulate_click(gap_point, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(
        view.read_with(&vcx, |view, _| view.title_bar_clicks.get()),
        before_clicks + 1
    );

    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.simulate_click(gap_point, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    // Right-click while Inactive never steals focus from editor; while active it closes and restores focus.
    vcx.simulate_mouse_down(file_center, MouseButton::Right, Modifiers::none());
    vcx.simulate_mouse_up(file_center, MouseButton::Right, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    vcx.simulate_mouse_down(file_center, MouseButton::Right, Modifiers::none());
    vcx.simulate_mouse_up(file_center, MouseButton::Right, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));
}

#[gpui_kit::test]
fn focus_isolation_deactivation_reload_and_blockers(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());
    let secondary_focus = view.read_with(&vcx, |view, _| view.secondary_focus.clone());

    // Clicking outside while Focused closes bar and restores return_focus.
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.simulate_click(point(px(40.), px(80.)), Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    // Focusing another element while bar is Focused dismisses bar without stealing focus back.
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    vcx.update(|window, cx| secondary_focus.focus(window, cx));
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| secondary_focus.is_focused(window)));

    // Window deactivation from Focused dismisses the bar, restores return_focus, and keeps Tab routing working.
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);
    let editor_node =
        find_a11y_node(&mut vcx, Role::TextInput, Some("Editor")).expect("Editor node");
    send_alt_tap(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.deactivate_window();
    draw_frames(&mut vcx);
    vcx.update(|window, _| window.activate_window());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));
    assert_eq!(a11y_focus(&mut vcx), Some(editor_node.id));
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx);
    assert!(vcx.update(|window, _| secondary_focus.is_focused(window)));
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);

    // Window deactivation from Expanded dismisses the bar and restores return_focus.
    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.deactivate_window();
    draw_frames(&mut vcx);
    vcx.update(|window, _| window.activate_window());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    // Window deactivation from Focused with no return_focus blurs instead of stranding focus on File.
    vcx.update(|window, cx| window.blur(cx));
    draw_frames(&mut vcx);
    send_alt_tap(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.deactivate_window();
    draw_frames(&mut vcx);
    vcx.update(|window, _| window.activate_window());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, cx| window.focused(cx).is_none()));

    // Windowless dismiss(cx) while Focused leaves AppMenuBar Inactive without swallowing Tab.
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);
    send_alt_tap(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    menu_bar.update(&mut vcx, |bar, cx| bar.dismiss(cx));
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx);
    assert!(
        vcx.update(
            |window, _| editor_focus.is_focused(window) || secondary_focus.is_focused(window)
        )
    );

    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);

    // reload() while Expanded cleanly resets to Inactive.
    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    menu_bar.update(&mut vcx, |bar, cx| bar.reload(cx));
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // Blocker 1: active PopupMenu blocks Alt / F10 activation.
    let popup_entity = vcx.update(|window, cx| {
        let popup = PopupMenu::build(window, cx, |menu, _, _| {
            menu.item(PopupMenuItem::new("Ctx"))
        });
        popup.read(cx).focus_handle(cx).focus(window, cx);
        popup
    });
    view.update(&mut vcx, |view, cx| {
        view.floating_popup = Some(popup_entity);
        cx.notify();
    });
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    view.update(&mut vcx, |view, cx| {
        view.floating_popup = None;
        cx.notify();
    });
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);

    // Blocker 2: active FocusTrap blocks Alt / F10.
    let trap_handle = vcx.update(|_, cx| cx.focus_handle());
    view.update(&mut vcx, |view, cx| {
        view.trap_focus = Some(trap_handle.clone());
        cx.notify();
    });
    vcx.update(|window, cx| trap_handle.focus(window, cx));
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    view.update(&mut vcx, |view, cx| {
        view.trap_focus = None;
        cx.notify();
    });
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);

    // Blocker 3: open Dialog (and Sheet) blocks Alt / F10 and preserves dialog focus if opened while expanded.
    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    let dialog_focus = vcx.update(|window, cx| {
        let dialog_focus = cx.focus_handle();
        let focus_for_dialog = dialog_focus.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            focus_for_dialog.focus(window, cx);
            dialog.child(div().id("dlg-child").track_focus(&focus_for_dialog))
        });
        dialog_focus
    });
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| dialog_focus.is_focused(window)));

    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.update(|window, cx| window.close_dialog(cx));
    draw_frames(&mut vcx);

    vcx.update(|window, cx| {
        window.open_sheet(cx, |sheet, _, _| sheet);
    });
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.update(|window, cx| window.close_sheet(cx));
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);

    // Blocker 4: custom allow_activation guard blocks when returning false.
    let guard_allow = Rc::new(Cell::new(false));
    let guard_flag = guard_allow.clone();
    menu_bar.update(&mut vcx, |bar, _| {
        bar.set_activation_guard(move |_, _| guard_flag.get());
    });
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    guard_allow.set(true);
    send_alt_tap(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
}

#[gpui_kit::test]
fn a11y_roles_expanded_and_click_action(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);

    let bar_node = find_a11y_node(&mut vcx, Role::MenuBar, None).expect("MenuBar node");
    assert_eq!(bar_node.size_of_set, Some(3));

    let file_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("File")).expect("File node");
    let edit_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("Edit")).expect("Edit node");
    assert_eq!(file_node.expanded, None);
    assert_eq!(edit_node.expanded, None);
    assert_eq!(file_node.has_popup, Some(HasPopup::Menu));
    assert_eq!(edit_node.has_popup, Some(HasPopup::Menu));
    assert_eq!(file_node.position_in_set, Some(0));
    assert_eq!(edit_node.position_in_set, Some(1));

    vcx.update(|window, cx| window.simulate_a11y_action(file_node.id, Action::Click, None, cx));
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(false));

    let file_open_node =
        find_a11y_node(&mut vcx, Role::MenuItem, Some("File")).expect("File node while open");
    assert_eq!(file_open_node.expanded, None);
    assert_eq!(file_open_node.has_popup, Some(HasPopup::Menu));

    let file_popup = find_a11y_node(&mut vcx, Role::Menu, Some("File")).expect("File Role::Menu");
    assert_eq!(file_popup.size_of_set, Some(5));

    // Down inside the open menu moves AccessKit focus directly onto the active item.
    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    let primary_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("Primary")).expect("Primary");
    assert_eq!(primary_node.expanded, None);
    assert_eq!(primary_node.position_in_set, Some(1));
    assert_eq!(primary_node.size_of_set, None);
    assert_eq!(a11y_focus(&mut vcx), Some(primary_node.id));

    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    let more_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("More")).expect("More submenu");
    assert_eq!(more_node.has_popup, Some(HasPopup::Menu));
    assert_eq!(more_node.expanded, Some(false));
    assert_eq!(more_node.position_in_set, Some(2));
    assert_eq!(a11y_focus(&mut vcx), Some(more_node.id));

    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    let sub_leaf = find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).expect("Sub Leaf");
    assert_eq!(a11y_focus(&mut vcx), Some(sub_leaf.id));
    let more_open =
        find_a11y_node(&mut vcx, Role::MenuItem, Some("More")).expect("More submenu while open");
    assert_eq!(more_open.expanded, Some(true));

    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    let more_collapsed = find_a11y_node(&mut vcx, Role::MenuItem, Some("More"))
        .expect("More submenu after collapse");
    assert_eq!(more_collapsed.expanded, Some(false));
    assert_eq!(a11y_focus(&mut vcx), Some(more_collapsed.id));

    vcx.update(|window, cx| window.simulate_a11y_action(edit_node.id, Action::Click, None, cx));
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(false));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(true));

    vcx.update(|window, cx| window.simulate_a11y_action(edit_node.id, Action::Click, None, cx));
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(false));

    // Checkable popup items expose Role::MenuItemCheckBox and their toggled state.
    view.update_in(&mut vcx, |view, window, cx| {
        let popup = PopupMenu::build(window, cx, |menu, _, _| {
            menu.item(PopupMenuItem::new("Checkable").checked(true))
        });
        view.floating_popup = Some(popup);
        cx.notify();
    });
    draw_frames(&mut vcx);
    let check_node = find_a11y_node(&mut vcx, Role::MenuItemCheckBox, Some("Checkable"))
        .expect("MenuItemCheckBox node");
    assert_eq!(check_node.toggled, Some(gpui_kit::accesskit::Toggled::True));
    view.update(&mut vcx, |view, cx| {
        view.floating_popup = None;
        cx.notify();
    });
    draw_frames(&mut vcx);
}

#[gpui_kit::test]
fn quill_main_window_menu_bar_integration(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx);
    let composer_focus = app.read_with(&vcx, |app, cx| app.composer.read(cx).focus_handle(cx));

    // Alt tap activates the real main-window menu bar without expanded noise and exposes 1-based UIA set info.
    send_alt_tap(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    let bar_node = find_a11y_node(&mut vcx, Role::MenuBar, None).expect("main MenuBar node");
    assert_eq!(bar_node.size_of_set, Some(5));
    let file_bar_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("File")).expect("File item");
    assert_eq!(file_bar_node.has_popup, Some(HasPopup::Menu));
    assert_eq!(file_bar_node.expanded, None);
    assert_eq!(file_bar_node.position_in_set, Some(0));
    assert_eq!(a11y_focus(&mut vcx), Some(file_bar_node.id));

    // Down expands File and focuses the first item ("Close Window Ctrl+W"); second Down moves to "Quit Quill Ctrl+Q".
    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    let file_menu = find_a11y_node(&mut vcx, Role::Menu, Some("File")).expect("File menu open");
    assert_eq!(file_menu.size_of_set, Some(2));
    let close_item = find_a11y_node(&mut vcx, Role::MenuItem, Some("Close Window Ctrl+W"))
        .expect("Close Window item with shortcut");
    assert_eq!(close_item.position_in_set, Some(0));
    assert_eq!(close_item.keyboard_shortcut.as_deref(), Some("Ctrl+W"));
    assert_eq!(a11y_focus(&mut vcx), Some(close_item.id));

    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    let quit_item = find_a11y_node(&mut vcx, Role::MenuItem, Some("Quit Quill Ctrl+Q"))
        .expect("Quit Quill item with shortcut");
    assert_eq!(quit_item.position_in_set, Some(1));
    assert_eq!(quit_item.keyboard_shortcut.as_deref(), Some("Ctrl+Q"));
    assert_eq!(a11y_focus(&mut vcx), Some(quit_item.id));

    // Space is absorbed while expanded; Right / Left switch adjacent top-level menus and focus item 0.
    vcx.simulate_keystrokes("space");
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    assert!(find_a11y_node(&mut vcx, Role::Menu, Some("File")).is_some());

    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::Menu, Some("Edit")).is_some());
    let undo_item = find_a11y_node(&mut vcx, Role::MenuItem, Some("Undo Ctrl+Z"))
        .expect("Undo item with shortcut");
    assert_eq!(undo_item.position_in_set, Some(0));
    assert_eq!(undo_item.keyboard_shortcut.as_deref(), Some("Ctrl+Z"));
    assert_eq!(a11y_focus(&mut vcx), Some(undo_item.id));

    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::Menu, Some("View")).is_some());
    let quick_switch_item = find_a11y_node(&mut vcx, Role::MenuItem, Some("Quick Switch Ctrl+K"))
        .expect("Quick Switch item with shortcut");
    assert_eq!(quick_switch_item.position_in_set, Some(0));
    assert_eq!(
        quick_switch_item.keyboard_shortcut.as_deref(),
        Some("Ctrl+K")
    );
    assert_eq!(a11y_focus(&mut vcx), Some(quick_switch_item.id));

    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::Menu, Some("Edit")).is_some());
    let undo_again = find_a11y_node(&mut vcx, Role::MenuItem, Some("Undo Ctrl+Z"))
        .expect("Undo item after Left switch");
    assert_eq!(a11y_focus(&mut vcx), Some(undo_again.id));

    // First Escape returns focus to the Edit menu bar item; End / Home work without being stolen by HistoryToTop/Bottom.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::Menu, None).is_none());
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    let edit_bar_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("Edit")).expect("Edit item");
    assert_eq!(edit_bar_node.position_in_set, Some(1));
    assert_eq!(a11y_focus(&mut vcx), Some(edit_bar_node.id));

    vcx.simulate_keystrokes("end");
    draw_frames(&mut vcx);
    let help_bar_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("Help")).expect("Help item");
    assert_eq!(help_bar_node.position_in_set, Some(4));
    assert_eq!(a11y_focus(&mut vcx), Some(help_bar_node.id));

    vcx.simulate_keystrokes("home");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(file_bar_node.id));

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));

    // Media viewer blocks menu bar activation, and Space still reaches the viewer.
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut()
            && let Some(history) = session.histories.get_mut(&11)
            && let Some(mut msg) = history.messages.values().next().cloned()
        {
            msg.id = MessageId(8901);
            msg.content = MessageContent::Photo(PhotoContent {
                caption: String::new(),
                caption_entities: Vec::new(),
                show_caption_above_media: false,
                sizes: vec![PhotoSizeView {
                    type_name: "m".into(),
                    width: 100,
                    height: 100,
                    file_id: FileId(8901),
                }],
                is_secret: false,
                has_spoiler: false,
                has_stickers: false,
                minithumbnail: None,
            });
            history.messages.insert(8901, msg);
        }
        app.open_media_viewer(ChatId(11), MessageId(8901), cx);
    });
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.viewer.state.is_open()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| app.close_media_viewer(cx));
    draw_frames(&mut vcx);

    // Context menu blocks Alt / F10.
    app.update(&mut vcx, |app, cx| {
        app.message_ui.menu.open_archive(point(px(40.), px(80.)));
        cx.notify();
    });
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        cx.notify();
    });
    draw_frames(&mut vcx);

    // Settings and Shortcuts capture block Alt / F10.
    app.update(&mut vcx, |app, cx| {
        app.open_settings_on(quill::settings_catalog::Page::Shortcuts, cx);
        app.preferences.keybinding.start_capture("test".into());
    });
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.preferences.keybinding.start_capture("test".into());
        cx.notify();
    });
    draw_frames(&mut vcx);
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.preferences.keybinding.stop_capture();
        app.close_settings();
        cx.notify();
    });
    draw_frames(&mut vcx);

    // Armed push-to-talk blocks Alt / F10.
    app.update(&mut vcx, |app, cx| {
        app.preferences.keybinding.toggle_ptt_capture();
        cx.notify();
    });
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        if !app.preferences.keybinding.ptt_armed() {
            app.preferences.keybinding.toggle_ptt_capture();
        }
        cx.notify();
    });
    draw_frames(&mut vcx);
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.preferences.keybinding.end_ptt_capture();
        cx.notify();
    });
    draw_frames(&mut vcx);

    // Locking dismisses an active menu bar and blocks activation while locked.
    vcx.update(|window, cx| composer_focus.focus(window, cx));
    draw_frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app
            .topmost_esc_layer()
            .map(|layer| layer.name)),
        None
    );
    send_alt_tap(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    app.update(&mut vcx, |app, cx| app.set_locked(true, cx));
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
}
