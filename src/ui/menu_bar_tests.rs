//! Deterministic tests for `AppMenuBar` keyboard navigation, `Alt`/`F10`
//! activation, `PopupMenu` step-back behavior, mouse/a11y handling, and Quill
//! main-window integration on Windows and Linux.
#![cfg(test)]
#![cfg(feature = "demo-capture")]
#![cfg(not(target_os = "macos"))]

use crate::ui::app::QuillApp;
use crate::ui::first_run_state::FirstRun;
use crate::ui::keybindings::bind_keys;
use crate::ui::media_panel::PanelTab;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{Action, HasPopup, NodeId, Role};
use gpui_kit::base::LayoutDirection;
use gpui_kit::component::menu::{AppMenuBar, PopupMenu, PopupMenuItem};
use gpui_kit::component::{FocusTrapElement, Root, TitleBar, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, AnyWindowHandle, AppContext, Capslock, Context, Entity, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyBinding, KeyDownEvent, Keystroke,
    KeystrokeEvent, Menu, MenuItem, Modifiers, ModifiersChangedEvent, MouseButton, ParentElement,
    PinchEvent, Pixels, PlatformInput, Point, Render, ScrollEvent, StatefulInteractiveElement,
    Styled, Subscription, TestAppContext, TouchEvent, VisualContext, VisualTestContext, Window,
    actions, div, point, px, size,
};
use quill::composer::ComposerReplyTo;
use quill::ids::{ChatId, FileId, MessageId};
use quill::state::InfoPanelTarget;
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
    for _ in 0..2 {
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
    open_quill_demo_named(cx, "ready-chats")
}

fn open_quill_demo_named(
    cx: &mut TestAppContext,
    demo: &'static str,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    cx.update(crate::ui::setup_app_menus);
    let slot = Rc::new(OnceCell::new());
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named(demo);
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

fn menu_bar_active(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    app.read_with(vcx, |app, cx| app.menu_bar.read(cx).is_active())
}

fn top_layer(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<&'static str> {
    app.read_with(vcx, |app, _| {
        app.topmost_esc_layer().map(|layer| layer.name)
    })
}

/// `F10` and an `Alt` tap each open the main menu bar over what is on
/// screen, and Escape closes it again.
fn assert_menu_bar_opens_over(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, over: &str) {
    assert!(
        !app.read_with(vcx, |app, _| app.blocks_menu_bar_activation()),
        "{over} must not block the menu bar"
    );
    vcx.simulate_keystrokes("f10");
    draw_frames(vcx);
    assert!(
        menu_bar_active(app, vcx),
        "F10 opens the menu bar over {over}"
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(vcx);
    assert!(!menu_bar_active(app, vcx));
    send_alt_tap(vcx);
    assert!(
        menu_bar_active(app, vcx),
        "Alt opens the menu bar over {over}"
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(vcx);
    assert!(!menu_bar_active(app, vcx));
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
    let ltr_popup_bounds = find_a11y_node(&mut vcx, Role::Menu, Some("File"))
        .and_then(|n| n.bounds)
        .expect("LTR File popup bounds");
    assert!(ltr_popup_bounds.size.width > px(0.));
    assert!(ltr_popup_bounds.top() >= file_bounds.bottom());
    assert!(
        (ltr_popup_bounds.left() - file_bounds.left()).abs() <= px(2.),
        "LTR File popup {ltr_popup_bounds:?} should left-align with File button {file_bounds:?}"
    );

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
fn outside_click_and_external_focus_dismiss_bar(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn window_deactivation_restores_return_focus_or_blurs(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());
    let secondary_focus = view.read_with(&vcx, |view, _| view.secondary_focus.clone());

    // Window deactivation from Focused dismisses the bar, restores return_focus, and keeps Tab routing working.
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

    // Window deactivation from Expanded dismisses the bar and restores return_focus.
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);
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
}

#[gpui_kit::test]
fn programmatic_dismiss_and_reload_deactivate_bar(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());
    let secondary_focus = view.read_with(&vcx, |view, _| view.secondary_focus.clone());

    // Windowless dismiss(cx) while Focused leaves AppMenuBar Inactive without swallowing Tab.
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

    // reload() while Expanded resets to Inactive and gives focus back to the editor.
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);
    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(!vcx.update(|window, _| editor_focus.is_focused(window)));
    menu_bar.update_in(&mut vcx, |bar, window, cx| bar.reload(Some(window), cx));
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));

    // The rebuilt bar still activates and navigates.
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(vcx.update(|window, _| editor_focus.is_focused(window)));
}

#[gpui_kit::test]
fn harness_overlay_blockers_and_activation_guard(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());

    // Active PopupMenu blocks Alt / F10 activation.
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

    // Active FocusTrap blocks Alt / F10.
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

    // Open Dialog dismisses an expanded bar, preserves dialog focus, and blocks Alt / F10.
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

    // Open Sheet blocks F10.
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

    // Custom activation guard blocks when false and allows activation once true.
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
fn submenu_enter_space_and_disabled_or_separator_clicks_keep_open(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, || {
        vec![
            Menu::new("File").items([
                MenuItem::action("Enabled A", PrimaryAction),
                MenuItem::separator(),
                MenuItem::action("Disabled Mid", PrimaryAction).disabled(true),
                MenuItem::submenu(Menu::new("More").items([
                    MenuItem::action("Sub Leaf", SubmenuLeafAction),
                    MenuItem::action("Sub Other", LastAction),
                ])),
                MenuItem::action("Enabled B", LastAction),
            ]),
            Menu::new("Edit").items([MenuItem::action("Second Action", SecondMenuAction)]),
        ]
    });

    // Arrow down to Submenu item "More": Space is absorbed without opening or leaking; Enter opens it.
    vcx.simulate_keystrokes("f10 down down");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "More"));

    vcx.simulate_keystrokes("space");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(popup_item_selected(&mut vcx, "More"));
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());
    assert!(view.read_with(&vcx, |view, _| view.action_log.is_empty()));

    vcx.simulate_keystrokes("enter");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_some());
    assert!(popup_item_selected(&mut vcx, "Sub Leaf"));

    // Collapse back to File popup and verify clicking disabled item or separator keeps menu open.
    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));

    let a_bounds = find_a11y_node(&mut vcx, Role::MenuItem, Some("Enabled A"))
        .and_then(|n| n.bounds)
        .expect("Enabled A bounds");
    let disabled_bounds = find_a11y_node(&mut vcx, Role::MenuItem, Some("Disabled Mid"))
        .and_then(|n| n.bounds)
        .expect("Disabled Mid bounds");
    let separator_point = point(
        a_bounds.center().x,
        (a_bounds.bottom() + disabled_bounds.top()) * 0.5,
    );

    vcx.simulate_click(disabled_bounds.center(), Modifiers::none());
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    assert!(view.read_with(&vcx, |view, _| view.action_log.is_empty()));

    vcx.simulate_click(separator_point, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    assert!(view.read_with(&vcx, |view, _| view.action_log.is_empty()));
}

#[gpui_kit::test]
fn three_level_nested_submenu_clears_stale_selection_on_switch(cx: &mut TestAppContext) {
    let (_view, _menu_bar, mut vcx) = open_harness(cx, || {
        vec![
            Menu::new("File").items([
                MenuItem::action("Primary", PrimaryAction),
                MenuItem::submenu(Menu::new("More").items([
                    MenuItem::submenu(
                        Menu::new("Deep").items([MenuItem::action("Deep Leaf", SubmenuLeafAction)]),
                    ),
                    MenuItem::action("More Leaf", LastAction),
                ])),
                MenuItem::action("Last Item", LastAction),
            ]),
            Menu::new("Edit").items([MenuItem::action("Second Action", SecondMenuAction)]),
        ]
    });

    // Open File -> More -> Deep -> Deep Leaf via keyboard.
    vcx.simulate_keystrokes("f10 down down right right");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Deep Leaf"));

    // Move pointer from Deep Leaf directly onto Primary in File: all descendant submenus collapse
    // and focus returns to File.
    let primary_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("Primary")).expect("Primary");
    let leaf_center = popup_item_center(&mut vcx, "Deep Leaf");
    let primary_center = primary_node.bounds.expect("Primary bounds").center();
    vcx.simulate_mouse_move(leaf_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    vcx.simulate_mouse_move(primary_center, None, Modifiers::none());
    draw_frames(&mut vcx);

    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Deep Leaf")).is_none());
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Deep")).is_none());
    assert!(popup_item_selected(&mut vcx, "Primary"));
    assert_eq!(a11y_focus(&mut vcx), Some(primary_node.id));

    // Re-hovering More opens More cleanly with no stale selection and Deep still collapsed.
    let more_center = popup_item_center(&mut vcx, "More");
    vcx.simulate_mouse_move(more_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("More Leaf")).is_some());
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Deep Leaf")).is_none());
    assert!(!popup_item_selected(&mut vcx, "Deep"));
    assert!(!popup_item_selected(&mut vcx, "More Leaf"));

    // Also test arrow navigation back out of 3 levels onto Last Item, then re-hover More.
    vcx.simulate_keystrokes("right right");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Deep Leaf"));
    vcx.simulate_keystrokes("left left down");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Last Item"));
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Deep Leaf")).is_none());

    vcx.simulate_mouse_move(more_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("More Leaf")).is_some());
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Deep Leaf")).is_none());
    assert!(!popup_item_selected(&mut vcx, "Deep"));
}

#[gpui_kit::test]
fn rtl_menu_bar_and_popup_arrow_navigation(cx: &mut TestAppContext) {
    let (_view, _menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    vcx.update(|_, cx| LayoutDirection::Rtl.set_global(cx));
    draw_frames(&mut vcx);

    let file_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("File")).expect("File");
    let edit_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("Edit")).expect("Edit");
    let view_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("View")).expect("View");
    let file_bounds = file_node.bounds.expect("File bounds");
    let edit_bounds = edit_node.bounds.expect("Edit bounds");
    let view_bounds = view_node.bounds.expect("View bounds");
    assert!(file_bounds.left() > edit_bounds.left());
    assert!(edit_bounds.left() > view_bounds.left());

    // In RTL: Left moves visually left (File -> Edit), Right moves visually right (Edit -> File).
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(file_node.id));
    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(edit_node.id));
    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(file_node.id));

    // Expanded popup in RTL: Left enters submenu / advances bar visually left; Right collapses / returns visually right.
    vcx.simulate_keystrokes("down down");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "More"));

    vcx.simulate_keystrokes("left");
    draw_frames(&mut vcx);
    assert!(popup_item_selected(&mut vcx, "Sub Leaf"));

    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());
    assert!(popup_item_selected(&mut vcx, "More"));

    vcx.simulate_keystrokes("left left");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "Edit"), Some(true));
    assert!(popup_item_selected(&mut vcx, "Second Action"));

    vcx.simulate_keystrokes("right");
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    assert!(popup_item_selected(&mut vcx, "Primary"));
    let file_popup_bounds = find_a11y_node(&mut vcx, Role::Menu, Some("File"))
        .and_then(|n| n.bounds)
        .expect("File popup bounds");
    assert!(file_popup_bounds.size.width > px(0.));
    assert!(file_popup_bounds.top() >= file_bounds.bottom());
    assert!(
        (file_popup_bounds.right() - file_bounds.right()).abs() <= px(2.),
        "RTL File popup {file_popup_bounds:?} should right-align with File button {file_bounds:?}"
    );

    vcx.update(|_, cx| LayoutDirection::Ltr.set_global(cx));
}

#[gpui_kit::test]
fn hiding_active_menu_bar_dismisses_on_alt_tap(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);

    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    view.update(&mut vcx, |view, cx| {
        view.show_bar = false;
        cx.notify();
    });
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    send_alt_tap(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
}

#[gpui_kit::test]
fn quill_main_window_menu_bar_navigation_and_shortcuts(cx: &mut TestAppContext) {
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

    // First Escape returns focus to Edit; End / Home work without being stolen by HistoryToTop/Bottom.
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
}

#[gpui_kit::test]
fn quill_ctrl_tab_ignored_while_menu_bar_active(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx);
    let initial_chat = app.read_with(&vcx, |app, _| app.session().and_then(|s| s.open_chat_id()));
    assert!(initial_chat.is_some());

    send_alt_tap(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    vcx.simulate_keystrokes("ctrl-tab");
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    assert_eq!(
        app.read_with(&vcx, |app, _| app.session().and_then(|s| s.open_chat_id())),
        initial_chat
    );

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    vcx.simulate_keystrokes("ctrl-tab");
    draw_frames(&mut vcx);
    assert_ne!(
        app.read_with(&vcx, |app, _| app.session().and_then(|s| s.open_chat_id())),
        initial_chat
    );
}

#[gpui_kit::test]
fn quill_secondary_chat_window_does_not_toggle_main_menu_bar(cx: &mut TestAppContext) {
    let (app, mut main_vcx) = open_quill_demo(cx);
    let main_id = main_vcx.window_handle().window_id();

    app.update_in(&mut main_vcx, |app, window, cx| {
        app.open_chat_in_new_window(ChatId(12), window, cx);
    });
    draw_frames(&mut main_vcx);

    let chat_window: AnyWindowHandle = cx
        .windows()
        .into_iter()
        .find(|handle| handle.window_id() != main_id)
        .expect("secondary chat window should open");
    let mut chat_vcx = VisualTestContext::from_window(chat_window, cx);
    chat_vcx.update(|window, _| window.activate_window());
    draw_frames(&mut chat_vcx);

    // Alt and F10 in the secondary window must not activate the main window's menu bar.
    chat_vcx.simulate_keystrokes("f10");
    draw_frames(&mut chat_vcx);
    send_alt_tap(&mut chat_vcx);
    assert!(!app.read_with(&main_vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    // Activate the main menu bar; keystrokes dispatched to the secondary window must not dismiss it.
    main_vcx.update(|window, _| window.activate_window());
    draw_frames(&mut main_vcx);
    send_alt_tap(&mut main_vcx);
    assert!(app.read_with(&main_vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    chat_vcx.simulate_keystrokes("f10");
    chat_vcx.simulate_keystrokes("a");
    draw_frames(&mut chat_vcx);
    assert!(app.read_with(&main_vcx, |app, cx| app.menu_bar.read(cx).is_active()));
}

#[gpui_kit::test]
fn quill_modal_overlays_block_menu_bar_activation(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx);

    // Media viewer.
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
    assert!(app.read_with(&vcx, |app, _| app.viewer.state.is_open()
        && app.blocks_menu_bar_activation()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| app.close_media_viewer(cx));
    draw_frames(&mut vcx);

    // Context menu.
    app.update(&mut vcx, |app, cx| {
        app.message_ui.menu.open_archive(point(px(40.), px(80.)));
        cx.notify();
    });
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.context_menu_open()
        && app.blocks_menu_bar_activation()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        cx.notify();
    });
    draw_frames(&mut vcx);

    // Open media panel (without selector anchor).
    app.update(&mut vcx, |app, cx| {
        app.open_media_panel(PanelTab::Emoji, cx);
    });
    draw_frames(&mut vcx);
    assert!(
        app.read_with(&vcx, |app, _| app.pickers.media_panel.is_open()
            && app.blocks_menu_bar_activation())
    );
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| app.close_media_panel(cx));
    draw_frames(&mut vcx);

    // Main menu grid overlay.
    app.update_in(&mut vcx, |app, window, cx| {
        app.set_main_menu_open(true, window, cx);
    });
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.main_menu_grid_open()
        && app.blocks_menu_bar_activation()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update_in(&mut vcx, |app, window, cx| {
        app.set_main_menu_open(false, window, cx);
    });
    draw_frames(&mut vcx);

    // Main-window call error overlay.
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.calls.active_call = None;
            session.calls.error = Some("call failed".into());
        }
        cx.notify();
    });
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.call_overlay_open()
        && app.blocks_menu_bar_activation()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.calls.error = None;
        }
        cx.notify();
    });
    draw_frames(&mut vcx);

    // First-run onboarding active.
    app.update(&mut vcx, |app, cx| {
        app.first_run = FirstRun::Highlights {
            since: quill::clock::Instant::now(),
        };
        cx.notify();
    });
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.first_run_active()
        && app.blocks_menu_bar_activation()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.first_run = FirstRun::Done;
        cx.notify();
    });
    draw_frames(&mut vcx);

    // Disk-full / refused screen.
    app.update(&mut vcx, |app, cx| app.refuse_screen_open(cx));
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.shows_disk_screen()
        && app.blocks_menu_bar_activation()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
}

#[gpui_kit::test]
fn quill_non_modal_layers_leave_menu_bar_activation_open(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx);
    let vcx = &mut vcx;
    let (chat, message) = app
        .read_with(vcx, |app, _| {
            let session = app.session()?;
            let chat = session.open_chat_id()?;
            let history = session.histories.get(&chat.0)?;
            Some((chat, history.messages.values().next_back()?.id))
        })
        .expect("the demo opens a chat with messages");

    // A pending reply.
    app.update(vcx, |app, cx| {
        app.chat_ui
            .set_reply(Some(ComposerReplyTo::new(chat, message)));
        cx.notify();
    });
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), Some("pending-reply"));
    assert_menu_bar_opens_over(&app, vcx, "a pending reply");

    // A context menu over the reply still blocks Alt / F10.
    app.update(vcx, |app, cx| {
        app.message_ui.menu.open_archive(point(px(40.), px(80.)));
        cx.notify();
    });
    draw_frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.blocks_menu_bar_activation()));
    vcx.simulate_keystrokes("f10");
    send_alt_tap(vcx);
    assert!(!menu_bar_active(&app, vcx));
    app.update(vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        app.chat_ui.set_reply(None);
        cx.notify();
    });
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), None);

    // Message selection.
    app.update(vcx, |app, cx| {
        app.toggle_forward_select(chat, message, false, cx);
    });
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), Some("selection-mode"));
    assert_menu_bar_opens_over(&app, vcx, "message selection");
    app.update_in(vcx, |app, window, cx| app.end_selection(window, cx));
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), None);

    // The chat info panel beside the conversation.
    app.update_in(vcx, |app, window, cx| {
        app.open_info_panel_target(InfoPanelTarget::User(11), window, cx);
    });
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), Some("info-panel"));
    assert_menu_bar_opens_over(&app, vcx, "the info panel");
    app.update(vcx, |app, cx| app.close_info_panel(cx));
    draw_frames(vcx);

    // The Downloads panel.
    app.update(vcx, |app, cx| {
        app.chat_list.downloads_panel_open = true;
        cx.notify();
    });
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), Some("downloads-panel"));
    assert_menu_bar_opens_over(&app, vcx, "the Downloads panel");
    app.update(vcx, |app, cx| {
        app.chat_list.downloads_panel_open = false;
        cx.notify();
    });
    draw_frames(vcx);

    // The global search.
    app.update_in(vcx, |app, window, cx| app.open_search_ui(window, cx));
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), Some("search"));
    assert_menu_bar_opens_over(&app, vcx, "the search");
    app.update_in(vcx, |app, window, cx| app.close_search_ui(window, cx));
    draw_frames(vcx);

    // The in-chat search with its hits listed.
    app.update_in(vcx, |app, window, cx| {
        app.open_chat_search_ui(window, cx);
        app.sync_chat_search_query("e", cx);
    });
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), Some("chat-search-list"));
    assert_menu_bar_opens_over(&app, vcx, "the in-chat search");
}

#[gpui_kit::test]
fn quill_pending_edit_leaves_menu_bar_activation_open(cx: &mut TestAppContext) {
    const GROUP: ChatId = ChatId(-2002);
    let (app, mut vcx) = open_quill_demo_named(cx, "ready-composer-bars");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(GROUP);
        }
        cx.notify();
    });
    draw_frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        let edit = app
            .session()
            .and_then(|session| session.last_editable_message(GROUP));
        assert!(edit.is_some(), "the group has an own message to edit");
        if let Some(edit) = edit {
            app.begin_edit(edit, window, cx);
        }
    });
    draw_frames(vcx);
    assert_eq!(top_layer(&app, vcx), Some("pending-edit"));
    assert_menu_bar_opens_over(&app, vcx, "a message being edited");
    assert!(app.read_with(vcx, |app, _| app.chat_ui.is_editing()));
}

#[gpui_kit::test]
fn quill_chat_actions_respect_active_menu_bar(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx);
    let vcx = &mut vcx;
    let composer_focus = app.read_with(vcx, |app, cx| app.composer.read(cx).focus_handle(cx));
    let selected_hit = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            app.session()
                .and_then(|session| session.search.chat_search.selected())
        })
    };

    // Ctrl+F from an active bar closes it and opens the in-chat search.
    send_alt_tap(vcx);
    assert!(menu_bar_active(&app, vcx));
    vcx.simulate_keystrokes("ctrl-f");
    draw_frames(vcx);
    assert!(!menu_bar_active(&app, vcx));
    assert!(app.read_with(vcx, |app, _| app.chat_search_is_open()));
    assert!(!vcx.update(|window, _| composer_focus.is_focused(window)));

    // Three hits for "e", the newest selected.
    app.update(vcx, |app, cx| app.sync_chat_search_query("e", cx));
    draw_frames(vcx);
    assert_eq!(selected_hit(&app, vcx), Some(0));

    // The next / previous hit keys leave the hits alone while the bar is active.
    send_alt_tap(vcx);
    assert!(menu_bar_active(&app, vcx));
    vcx.simulate_keystrokes("ctrl-shift-g");
    draw_frames(vcx);
    assert!(menu_bar_active(&app, vcx));
    assert_eq!(selected_hit(&app, vcx), Some(0));
    vcx.simulate_keystrokes("ctrl-g");
    draw_frames(vcx);
    assert!(menu_bar_active(&app, vcx));
    assert_eq!(selected_hit(&app, vcx), Some(0));

    // Ctrl+Shift+L from an active bar closes it and focuses the composer.
    vcx.simulate_keystrokes("ctrl-shift-l");
    draw_frames(vcx);
    assert!(!menu_bar_active(&app, vcx));
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));

    // With the bar closed the same keys step the hits.
    vcx.simulate_keystrokes("ctrl-shift-g");
    draw_frames(vcx);
    assert_eq!(selected_hit(&app, vcx), Some(1));
    vcx.simulate_keystrokes("ctrl-g");
    draw_frames(vcx);
    assert_eq!(selected_hit(&app, vcx), Some(0));
}

#[gpui_kit::test]
fn submenu_dismiss_restores_focus_or_blurs(cx: &mut TestAppContext) {
    let (view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);
    let editor_focus = view.read_with(&vcx, |view, _| view.editor_focus.clone());

    // Open File -> More (submenu focused), then click outside: return_focus is restored.
    vcx.simulate_keystrokes("f10 down down right");
    draw_frames(&mut vcx);
    let sub_leaf = find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).expect("Sub Leaf");
    assert_eq!(a11y_focus(&mut vcx), Some(sub_leaf.id));

    vcx.simulate_click(point(px(700.), px(500.)), Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(find_a11y_node(&mut vcx, Role::Menu, None).is_none());
    assert!(vcx.update(|window, cx| editor_focus.is_focused(window)
        && window.focused(cx).as_ref() == Some(&editor_focus)));

    // Repeat with return_focus == None (window blurred before activation): focus clears cleanly.
    vcx.update(|window, cx| window.blur(cx));
    draw_frames(&mut vcx);
    assert!(vcx.update(|window, cx| window.focused(cx).is_none()));

    vcx.simulate_keystrokes("f10 down down right");
    draw_frames(&mut vcx);
    let sub_leaf_blurred =
        find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).expect("Sub Leaf");
    assert_eq!(a11y_focus(&mut vcx), Some(sub_leaf_blurred.id));

    vcx.simulate_click(point(px(700.), px(500.)), Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    assert!(find_a11y_node(&mut vcx, Role::Menu, None).is_none());
    assert!(vcx.update(|window, cx| window.focused(cx).is_none()));

    // Activating a callback-only item inside a focused submenu restores return_focus.
    let callback_clicked = Rc::new(Cell::new(false));
    vcx.update(|window, cx| editor_focus.focus(window, cx));
    draw_frames(&mut vcx);

    let _dismiss_sub = view.update_in(&mut vcx, |view, window, cx| {
        let clicked = callback_clicked.clone();
        let popup = PopupMenu::build(window, cx, move |menu, window, cx| {
            menu.action_context(editor_focus.clone()).submenu(
                "More",
                window,
                cx,
                move |sub, _, _| {
                    let clicked = clicked.clone();
                    sub.item(
                        PopupMenuItem::new("Callback Only").on_click(move |_, _, _| {
                            clicked.set(true);
                        }),
                    )
                },
            )
        });
        let sub = cx.subscribe(&popup, |view, _, _: &gpui_kit::DismissEvent, cx| {
            view.floating_popup = None;
            cx.notify();
        });
        popup.read(cx).focus_handle(cx).focus(window, cx);
        view.floating_popup = Some(popup);
        cx.notify();
        sub
    });
    draw_frames(&mut vcx);

    vcx.simulate_keystrokes("down right");
    draw_frames(&mut vcx);
    let callback_item =
        find_a11y_node(&mut vcx, Role::MenuItem, Some("Callback Only")).expect("Callback Only");
    assert_eq!(a11y_focus(&mut vcx), Some(callback_item.id));

    vcx.simulate_keystrokes("enter");
    draw_frames(&mut vcx);
    assert!(callback_clicked.get());
    assert!(view.read_with(&vcx, |view, _| view.floating_popup.is_none()));
    let editor_after = view.read_with(&vcx, |view, _| view.editor_focus.clone());
    assert!(vcx.update(|window, cx| editor_after.is_focused(window)
        && window.focused(cx).as_ref() == Some(&editor_after)));
}

#[gpui_kit::test]
fn submenu_hover_transfers_focus_and_escape_steps_back(cx: &mut TestAppContext) {
    let (_view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);

    let file_center = find_a11y_node(&mut vcx, Role::MenuItem, Some("File"))
        .and_then(|n| n.bounds)
        .expect("File bounds")
        .center();
    vcx.simulate_click(file_center, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));

    // Hover "More" to open its submenu while File still owns focus.
    let more_center = popup_item_center(&mut vcx, "More");
    vcx.simulate_mouse_move(more_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    let sub_leaf = find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).expect("Sub Leaf");
    assert_ne!(a11y_focus(&mut vcx), Some(sub_leaf.id));

    // Hover "Sub Leaf" inside More: keyboard/a11y focus moves into the hovered submenu.
    let sub_leaf_center = sub_leaf.bounds.expect("Sub Leaf bounds").center();
    vcx.simulate_mouse_move(sub_leaf_center, None, Modifiers::none());
    draw_frames(&mut vcx);
    assert_eq!(a11y_focus(&mut vcx), Some(sub_leaf.id));
    assert!(popup_item_selected(&mut vcx, "Sub Leaf"));

    // Down targets the hovered submenu, and Escape steps back to File rather than the menu bar.
    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    let sub_other = find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Other")).expect("Sub Other");
    assert_eq!(a11y_focus(&mut vcx), Some(sub_other.id));
    assert!(popup_item_selected(&mut vcx, "Sub Other"));

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuItem, Some("Sub Leaf")).is_none());
    assert!(popup_item_selected(&mut vcx, "More"));
    assert_eq!(menu_bar_expanded_label(&mut vcx, "File"), Some(true));
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
}

#[gpui_kit::test]
fn quill_settings_key_capture_ptt_and_lock_block_menu_bar(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx);

    // Settings open without shortcut capture allows both Alt and F10 to toggle the menu bar.
    app.update(&mut vcx, |app, cx| {
        app.open_settings_on(quill::settings_catalog::Page::Shortcuts, cx);
    });
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.settings.open()
        && !app.blocks_menu_bar_activation()));
    send_alt_tap(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    // Shortcut capture inside Settings blocks Alt (checked before F10 consumes capture) and F10.
    app.update(&mut vcx, |app, _| {
        app.preferences.keybinding.start_capture("test".into());
    });
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.blocks_menu_bar_activation()));
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.preferences.keybinding.stop_capture();
        app.close_settings();
        cx.notify();
    });
    draw_frames(&mut vcx);

    // Armed push-to-talk blocks Alt and F10.
    app.update(&mut vcx, |app, cx| {
        app.preferences.keybinding.toggle_ptt_capture();
        cx.notify();
    });
    draw_frames(&mut vcx);
    assert!(
        app.read_with(&vcx, |app, _| app.preferences.keybinding.ptt_armed()
            && app.blocks_menu_bar_activation())
    );
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    app.update(&mut vcx, |app, cx| {
        app.preferences.keybinding.end_ptt_capture();
        cx.notify();
    });
    draw_frames(&mut vcx);

    // Locking dismisses an active menu bar and blocks activation while locked.
    send_alt_tap(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));

    app.update(&mut vcx, |app, cx| app.set_locked(true, cx));
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    assert!(app.read_with(&vcx, |app, _| app.blocks_menu_bar_activation()));

    vcx.simulate_keystrokes("f10");
    send_alt_tap(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
}

/// Settings > System "Show menu bar" off: the bar leaves the title row and
/// the accessibility tree, `Alt`/`F10` neither open it nor take the focus
/// from the composer, and hiding it while a menu is open closes the menu.
#[gpui_kit::test]
fn quill_hidden_menu_bar_ignores_alt_f10_and_closes_an_open_menu(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-hidden-menu-bar");
    let (app, mut vcx) = open_quill_demo(cx);
    let composer_focus = app.read_with(&vcx, |app, cx| app.composer.read(cx).focus_handle(cx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());

    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| a.show_menu_bar = false)
    });
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());
    assert!(app.read_with(&vcx, |app, _| app.blocks_menu_bar_activation()));
    send_alt_tap(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));

    // Shown again, the bar is back and opens; hiding it with File expanded
    // closes the menu at once, no popup stays behind, and the composer has
    // the focus again.
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| a.show_menu_bar = true)
    });
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());
    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    assert!(menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::Menu, Some("File")).is_some());

    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| a.show_menu_bar = false)
    });
    draw_frames(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::Menu, None).is_none());
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));
    send_alt_tap(&mut vcx);
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));
}

/// Settings > System "Show title bar" off: the top bar leaves the window,
/// hiding it with a menu open closes the menu and restores focus, and
/// tapping `Alt` or `F10` temporarily reveals the menu bar strip until
/// dismissed (as long as "Show menu bar" is still on).
#[gpui_kit::test]
fn quill_hidden_title_bar_reveals_menu_bar_on_alt_f10_and_hides_on_dismiss(
    cx: &mut TestAppContext,
) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-hidden-title-bar");
    let (app, mut vcx) = open_quill_demo(cx);
    let composer_focus = app.read_with(&vcx, |app, cx| app.composer.read(cx).focus_handle(cx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());
    assert!(vcx.debug_bounds("title-strip-buttons").is_some());

    vcx.simulate_keystrokes("f10 down");
    draw_frames(&mut vcx);
    assert!(menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::Menu, Some("File")).is_some());

    // Turning off "Show title bar" closes the open menu and hides the top bar.
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| a.show_title_bar = false)
    });
    draw_frames(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::Menu, None).is_none());
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());
    assert!(vcx.debug_bounds("title-strip-buttons").is_none());
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));

    // Clean Alt tap temporarily reveals the menu bar strip without the title
    // bar's search/caption controls; Down expands File, Escape collapses and
    // hides the strip again, restoring composer focus.
    send_alt_tap(&mut vcx);
    assert!(menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());
    assert!(vcx.debug_bounds("title-strip-buttons").is_none());
    let file_node = find_a11y_node(&mut vcx, Role::MenuItem, Some("File"))
        .expect("File item revealed in peek strip");
    assert_eq!(a11y_focus(&mut vcx), Some(file_node.id));

    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::Menu, Some("File")).is_some());

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::Menu, None).is_none());
    assert!(menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));

    // F10 toggles the temporary strip open and closed as well.
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());

    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));

    // Turning "Show menu bar" off too keeps Alt/F10 ignored.
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| a.show_menu_bar = false)
    });
    draw_frames(&mut vcx);
    send_alt_tap(&mut vcx);
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());
    assert!(vcx.update(|window, _| composer_focus.is_focused(window)));

    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.show_menu_bar = true;
            a.show_title_bar = true;
        })
    });
    draw_frames(&mut vcx);
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());
    assert!(vcx.debug_bounds("title-strip-buttons").is_some());
}

/// Clean launch with "Show title bar" off: the menu bar has never rendered.
/// The first `Alt`/`F10` must install the window-activation subscription while
/// activating, because the bar's subscription is otherwise only attached in
/// `render()`. Two taps dispatched with no draw between them toggle the
/// temporary strip open and closed again; a render between them would mask a
/// missing activation-time subscription.
#[gpui_kit::test]
fn quill_cold_start_hidden_title_bar_toggles_before_first_draw(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-cold-start-hidden-menu-bar");
    let mut prefs = QuillApp::load_appearance();
    prefs.show_title_bar = false;
    prefs.show_menu_bar = true;
    quill::settings::save_appearance_prefs(&QuillApp::appearance_paths(), &prefs);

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
    app.update_in(&mut vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    draw_frames(&mut vcx);
    app.read_with(&vcx, |app, cx| {
        assert!(!app.shows_title_bar());
        assert!(app.appearance.show_menu_bar);
        assert!(!app.blocks_menu_bar_activation());
        assert!(!app.menu_bar.read(cx).is_active());
    });
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());

    // Keep activation from moving window focus, which would mark the window
    // dirty and let `dispatch_key_event` draw before the second key arrives.
    // The warm-up key puts input in keyboard modality and both draws clear
    // the resulting dirty flag while the hidden bar is still inactive and
    // therefore unrendered.
    vcx.update(|window, cx| {
        let _ = window.dispatch_keystroke(keystroke("escape"), cx);
        window.draw(cx).clear(cx);
        window.disable_focus(cx);
        window.draw(cx).clear(cx);
    });

    // Two F10s with no draw between: activate, then toggle back off.
    vcx.update(|window, cx| {
        let _ = window.dispatch_keystroke(keystroke("f10"), cx);
        let _ = window.dispatch_keystroke(keystroke("f10"), cx);
    });
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());

    // Two Alt taps with no draw between likewise open and close the strip.
    vcx.update(|window, cx| {
        for modifiers in [
            Modifiers::alt(),
            Modifiers::none(),
            Modifiers::alt(),
            Modifiers::none(),
        ] {
            window.dispatch_event(
                PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                    modifiers,
                    capslock: Capslock { on: false },
                }),
                cx,
            );
        }
    });
    assert!(!menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_none());

    // A single F10 still reveals the temporary strip on the next frame.
    vcx.simulate_keystrokes("f10");
    draw_frames(&mut vcx);
    assert!(menu_bar_active(&app, &mut vcx));
    assert!(find_a11y_node(&mut vcx, Role::MenuBar, None).is_some());
    assert!(vcx.debug_bounds("title-strip-buttons").is_none());
}

#[gpui_kit::test]
fn quill_account_switch_shortcuts_blocked_while_menu_bar_active(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx);
    let primary = quill::ids::AccountKey::primary();
    let work = quill::ids::AccountKey::new("account-1").expect("valid account key");
    let accounts = vec![
        quill::settings::AccountRecord {
            key: primary.clone(),
            display_name: "Primary".into(),
        },
        quill::settings::AccountRecord {
            key: work,
            display_name: "Work".into(),
        },
    ];
    let initial_chat = app.read_with(&vcx, |app, _| app.session().and_then(|s| s.open_chat_id()));

    assert!(!app.update_in(&mut vcx, |app, window, cx| {
        app.account_shortcut_blocked(window, cx)
    }));

    // Activate menu bar: account switch shortcut guard blocks both direct calls and Alt+2.
    send_alt_tap(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    assert!(app.update_in(&mut vcx, |app, window, cx| {
        app.account_shortcut_blocked(window, cx)
    }));
    assert!(!app.update_in(&mut vcx, |app, window, cx| {
        app.show_account_from_records(&accounts, Some(&primary), 1, window, cx)
    }));
    vcx.simulate_keystrokes("alt-2");
    draw_frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    assert_eq!(
        app.read_with(&vcx, |app, _| app.session().and_then(|s| s.open_chat_id())),
        initial_chat
    );

    // Deactivate menu bar: the guard clears and switching to the second account proceeds.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, cx| app.menu_bar.read(cx).is_active()));
    assert!(!app.update_in(&mut vcx, |app, window, cx| {
        app.account_shortcut_blocked(window, cx)
    }));
    assert!(app.update_in(&mut vcx, |app, window, cx| {
        app.show_account_from_records(&accounts, Some(&primary), 1, window, cx)
    }));
}

#[gpui_kit::test]
fn cancel_pending_modifier_and_capslock_block_alt_tap_activation(cx: &mut TestAppContext) {
    let (_view, menu_bar, mut vcx) = open_harness(cx, default_test_menus);

    // PlatformInput::CancelPendingModifier between Alt press and release cancels activation.
    vcx.simulate_modifiers_change(Modifiers::alt());
    vcx.update(|window, cx| {
        window.dispatch_event(PlatformInput::CancelPendingModifier, cx);
    });
    vcx.simulate_modifiers_change(Modifiers::none());
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // A subsequent clean standalone Alt tap still activates the menu bar.
    send_alt_tap(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    // Capslock toggling while Alt is held cancels activation without blocking a later tap.
    vcx.simulate_event(ModifiersChangedEvent {
        modifiers: Modifiers::alt(),
        capslock: Capslock { on: false },
    });
    vcx.simulate_event(ModifiersChangedEvent {
        modifiers: Modifiers::alt(),
        capslock: Capslock { on: true },
    });
    vcx.simulate_event(ModifiersChangedEvent {
        modifiers: Modifiers::none(),
        capslock: Capslock { on: true },
    });
    draw_frames(&mut vcx);
    assert!(!menu_bar.read_with(&vcx, |bar, _| bar.is_active()));

    vcx.simulate_event(ModifiersChangedEvent {
        modifiers: Modifiers::alt(),
        capslock: Capslock { on: true },
    });
    vcx.simulate_event(ModifiersChangedEvent {
        modifiers: Modifiers::none(),
        capslock: Capslock { on: true },
    });
    draw_frames(&mut vcx);
    assert!(menu_bar.read_with(&vcx, |bar, _| bar.is_active()));
}
