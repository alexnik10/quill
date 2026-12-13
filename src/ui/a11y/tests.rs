//! Headless GPUI AccessKit tests for S01 core accessibility foundation (G1–G8).
#![cfg(test)]
#![cfg(feature = "demo-capture")]
#![deny(clippy::indexing_slicing)]

use super::test_support::{A11yTree, simulate_action, snapshot};
use super::{A11yExt as _, LIVE_ASSERTIVE_ID, LIVE_POLITE_ID};
use crate::ui::app::QuillApp;
use crate::ui::context_menu_keys::{
    ContextMenuItems, ContextMenuTriggerExt as _, context_menu_item,
};
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::empty_state::EmptyState;
use crate::ui::frame_clock::take_slice_renders;
use crate::ui::keybindings::bind_keys;
use crate::ui::menu_surface::submenu_panel;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::{QuillShell, dialog_heading};
use crate::ui::status_note::StatusNote;
use gpui_kit::accesskit::{Live, Toggled};
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{ActiveTheme as _, Root, Selectable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AccessibleAction, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Role, StatefulInteractiveElement, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px, size,
};
use quill::layout_style::Look;
use std::cell::Cell;
use std::rc::Rc;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open_quill_demo(
    cx: &mut TestAppContext,
    demo_name: &str,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named(demo_name);
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app created");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (app, vcx)
}

fn composer_focused(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    app.update_in(vcx, |app, window, cx| {
        app.composer.read(cx).focus_handle(cx).is_focused(window)
    })
}

fn focus_composer(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
}

// ---------------------------------------------------------------------------
// G1: Extended A11yNodeSnapshot fields + composable A11yExt chaining
// ---------------------------------------------------------------------------

struct G1View;

impl Render for G1View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("g1-root")
            .child(
                div()
                    .id("chained")
                    .role(Role::Dialog)
                    .aria_label("Chained dialog")
                    .a11y_modal()
                    .a11y_busy(true)
                    .a11y_invalid(true)
                    .a11y_disabled(true)
                    .a11y_read_only(true)
                    .a11y_role_description("Custom modal")
                    .a11y_live(Live::Assertive)
                    .aria_position_in_set(2)
                    .aria_size_of_set(5)
                    .aria_keyshortcuts("Ctrl+K")
                    .aria_numeric_value(42.0)
                    .aria_min_numeric_value(0.0)
                    .aria_max_numeric_value(100.0)
                    .aria_numeric_value_step(5.0)
                    .a11y_synthetic_children(|b| {
                        b.parent_node().set_author_id("chained-node");
                    }),
            )
            .child(
                div()
                    .id("false-flags")
                    .role(Role::Button)
                    .aria_label("Enabled button")
                    .a11y_disabled(false)
                    .a11y_busy(false)
                    .a11y_invalid(false)
                    .a11y_read_only(false),
            )
            .child(div().id("h-low").a11y_heading(0).aria_label("Low heading"))
            .child(
                div()
                    .id("h-high")
                    .a11y_heading(9)
                    .aria_label("High heading"),
            )
            .child(div().id("toggle-on").a11y_toggle("Mute", true))
            .child(div().id("toggle-off").a11y_toggle("Pin", false))
            .child(div().id("nav").a11y_landmark(Role::Navigation, "Chats"))
    }
}

#[gpui_kit::test]
fn snapshot_exposes_extended_a11y_properties_and_a11y_ext_chains_without_clobbering(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(600.), px(400.)), |window, cx| {
        let view = cx.new(|_| G1View);
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let tree = snapshot(&mut vcx);

    let chained = tree
        .by_author_id("chained-node")
        .expect("chained-node must be present");
    assert_eq!(chained.role, Role::Dialog);
    assert!(chained.modal);
    assert!(chained.busy);
    assert!(chained.invalid);
    assert!(chained.disabled);
    assert!(chained.read_only);
    assert_eq!(chained.role_description.as_deref(), Some("Custom modal"));
    assert_eq!(chained.live, Some(Live::Assertive));
    // `aria_position_in_set(2)` converts 1-based ARIA position to AccessKit's 0-based index.
    assert_eq!(chained.position_in_set, Some(1));
    assert_eq!(chained.size_of_set, Some(5));
    assert_eq!(chained.keyboard_shortcut.as_deref(), Some("Ctrl+K"));
    assert_eq!(chained.numeric_value, Some(42.0));
    assert_eq!(chained.min_numeric_value, Some(0.0));
    assert_eq!(chained.max_numeric_value, Some(100.0));
    assert_eq!(chained.numeric_value_step, Some(5.0));

    let enabled = tree
        .by_label("Enabled button")
        .into_iter()
        .next()
        .expect("enabled button");
    assert!(!enabled.disabled);
    assert!(!enabled.busy);
    assert!(!enabled.invalid);
    assert!(!enabled.read_only);

    let h_low = tree
        .by_label("Low heading")
        .into_iter()
        .next()
        .expect("low heading");
    assert_eq!(h_low.role, Role::Heading);
    assert_eq!(h_low.level, Some(1));

    let h_high = tree
        .by_label("High heading")
        .into_iter()
        .next()
        .expect("high heading");
    assert_eq!(h_high.role, Role::Heading);
    assert_eq!(h_high.level, Some(6));

    let mute = tree.by_label("Mute").into_iter().next().expect("mute");
    assert_eq!(mute.role, Role::Button);
    assert_eq!(mute.toggled, Some(Toggled::True));

    let pin = tree.by_label("Pin").into_iter().next().expect("pin");
    assert_eq!(pin.role, Role::Button);
    assert_eq!(pin.toggled, Some(Toggled::False));

    let nav = tree.by_label("Chats").into_iter().next().expect("nav");
    assert_eq!(nav.role, Role::Navigation);
}

// ---------------------------------------------------------------------------
// G2: Vendored gpui-component widgets (Alert, RadioGroup, Slider, Popover, Button)
// ---------------------------------------------------------------------------

struct G2View {
    slider: Entity<SliderState>,
    popover_open: bool,
    closed_count: Rc<Cell<usize>>,
}

impl Render for G2View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let closed = self.closed_count.clone();
        div()
            .id("g2-root")
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Alert::error("err-alert", "Disk full")
                    .title("Storage")
                    .on_close(move |_, _, _| {
                        closed.set(closed.get() + 1);
                    }),
            )
            .child(
                Alert::warning("banner-alert", "Reconnecting")
                    .banner()
                    .title("Hidden"),
            )
            .child(
                RadioGroup::new("theme-rg")
                    .accessibility_label("Theme")
                    .child(Radio::new("light").label("Light")),
            )
            .child(
                Slider::new(&self.slider)
                    .accessibility_label("Cache")
                    .accessibility_value("5 GB"),
            )
            .child(
                Popover::new("opts-pop")
                    .accessibility_label("Options")
                    .open(self.popover_open)
                    .trigger(Button::new("pop-trigger").label("Trigger").open(false))
                    .content(|_, _, _| div().child("Popover body")),
            )
            .child(
                Button::new("override-btn")
                    .label("Override")
                    .open(false)
                    .aria_expanded(true),
            )
            .child(Button::new("plain-btn").label("Plain"))
    }
}

#[gpui_kit::test]
fn gpui_component_widgets_forward_labels_values_live_and_expanded_states(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let closed_count = Rc::new(Cell::new(0usize));
    let closed_in = closed_count.clone();
    let view_slot = Rc::new(std::cell::RefCell::new(None));
    let view_slot_in = view_slot.clone();

    let handle = cx.open_window(size(px(800.), px(600.)), move |window, cx| {
        let slider = cx.new(|_| SliderState::new().min(0.0).max(10.0).default_value(5.0));
        let view = cx.new(|_| G2View {
            slider,
            popover_open: false,
            closed_count: closed_in,
        });
        *view_slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view: Entity<G2View> = view_slot.borrow().clone().expect("view created");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);

    let tree = snapshot(&mut vcx);

    // Alert::error with title + on_close
    let alerts = tree.by_role(Role::Alert);
    let err_alert = alerts
        .iter()
        .find(|n| n.label.as_deref() == Some("Storage: Disk full"))
        .expect("error alert with synthesized label");
    assert_eq!(err_alert.live, Some(Live::Assertive));

    // Alert close button is a named Role::Button child supporting Click
    let close_btn = err_alert
        .children
        .iter()
        .filter_map(|id| tree.node(*id))
        .find(|n| n.role == Role::Button)
        .expect("alert close button must be a Role::Button");
    assert!(
        close_btn
            .label
            .as_deref()
            .is_some_and(|l| !l.trim().is_empty()),
        "close button must have non-empty accessible label"
    );
    simulate_action(&mut vcx, close_btn.id, AccessibleAction::Click, None);
    assert_eq!(
        closed_count.get(),
        1,
        "a11y Click must invoke Alert::on_close"
    );

    // Alert::warning in banner mode omits hidden title from fallback label
    let banner = alerts
        .iter()
        .find(|n| n.label.as_deref() == Some("Reconnecting"))
        .expect("banner alert must omit hidden title");
    assert_eq!(banner.live, Some(Live::Assertive));
    assert!(
        tree.by_label_contains("Hidden").is_empty(),
        "hidden banner title must not appear in AccessKit labels"
    );

    // RadioGroup forwards accessibility_label
    let rg = tree
        .by_role(Role::RadioGroup)
        .into_iter()
        .next()
        .expect("RadioGroup node");
    assert_eq!(rg.label.as_deref(), Some("Theme"));

    // Slider forwards accessibility_value
    let slider = tree
        .by_role(Role::Slider)
        .into_iter()
        .next()
        .expect("Slider node");
    assert_eq!(slider.label.as_deref(), Some("Cache"));
    assert_eq!(slider.value.as_deref(), Some("5 GB"));

    // Popover trigger with initial .open(false) starts collapsed; explicit aria_expanded overrides;
    // plain button has expanded == None.
    let trigger = tree
        .by_label("Trigger")
        .into_iter()
        .next()
        .expect("popover trigger");
    assert_eq!(trigger.expanded, Some(false));

    let override_btn = tree
        .by_label("Override")
        .into_iter()
        .next()
        .expect("override button");
    assert_eq!(override_btn.expanded, Some(true));

    let plain_btn = tree
        .by_label("Plain")
        .into_iter()
        .next()
        .expect("plain button");
    assert_eq!(plain_btn.expanded, None);

    // Open Popover -> double-.open() transitions trigger expanded to Some(true),
    // and open Popover exposes Role::Dialog labeled "Options".
    view.update(&mut vcx, |v, cx| {
        v.popover_open = true;
        cx.notify();
    });
    frames(&mut vcx);
    let open_tree = snapshot(&mut vcx);
    let trigger_open = open_tree
        .by_label("Trigger")
        .into_iter()
        .next()
        .expect("open popover trigger");
    assert_eq!(trigger_open.expanded, Some(true));
    let dialog = open_tree
        .by_role(Role::Dialog)
        .into_iter()
        .find(|n| n.label.as_deref() == Some("Options"))
        .expect("open popover must expose Role::Dialog with accessibility_label");
    assert_eq!(dialog.label.as_deref(), Some("Options"));
}

// ---------------------------------------------------------------------------
// G3: DismissLayer::modal_dialog & alert_dialog (modal, Tab trap, mount focus, reopen, multi-modal)
// ---------------------------------------------------------------------------

struct G3View {
    bg_focus: FocusHandle,
    modal_a_focus: FocusHandle,
    modal_a_btn1: FocusHandle,
    modal_a_btn2: FocusHandle,
    modal_b_focus: FocusHandle,
    alert_focus: FocusHandle,
    show_a: bool,
    show_b: bool,
    show_alert: bool,
}

impl Render for G3View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("g3-root")
            .size_full()
            .relative()
            .child(
                div()
                    .id("bg-btn")
                    .role(Role::Button)
                    .aria_label("Background")
                    .track_focus(&self.bg_focus)
                    .tab_stop(true)
                    .child("Background"),
            )
            .when(self.show_a, |this| {
                this.child(
                    DismissLayer::new("modal-a", |_, _, _| {})
                        .content(
                            div()
                                .id("modal-a-card")
                                .child(
                                    div()
                                        .id("modal-a-btn1")
                                        .role(Role::Button)
                                        .aria_label("First action")
                                        .track_focus(&self.modal_a_btn1)
                                        .tab_stop(true)
                                        .child("First"),
                                )
                                .child(
                                    div()
                                        .id("modal-a-btn2")
                                        .role(Role::Button)
                                        .aria_label("Second action")
                                        .track_focus(&self.modal_a_btn2)
                                        .tab_stop(true)
                                        .child("Second"),
                                ),
                        )
                        .modal_dialog("Confirm", &self.modal_a_focus, window, cx),
                )
            })
            .when(self.show_b, |this| {
                this.child(
                    DismissLayer::new("modal-b", |_, _, _| {})
                        .content(div().id("modal-b-card").child("Second modal"))
                        .modal_dialog("Secondary", &self.modal_b_focus, window, cx),
                )
            })
            .when(self.show_alert, |this| {
                this.child(
                    DismissLayer::new("modal-alert", |_, _, _| {})
                        .content(div().id("modal-alert-card").child("Delete item?"))
                        .alert_dialog("Delete?", &self.alert_focus, window, cx),
                )
            })
    }
}

#[gpui_kit::test]
fn dismiss_layer_modal_dialog_sets_modal_traps_tab_and_focuses_on_mount(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let view_slot = Rc::new(std::cell::RefCell::new(None));
    let view_slot_in = view_slot.clone();

    let handle = cx.open_window(size(px(800.), px(600.)), move |window, cx| {
        let view = cx.new(|cx| G3View {
            bg_focus: cx.focus_handle().tab_stop(true),
            modal_a_focus: cx.focus_handle(),
            modal_a_btn1: cx.focus_handle().tab_stop(true),
            modal_a_btn2: cx.focus_handle().tab_stop(true),
            modal_b_focus: cx.focus_handle(),
            alert_focus: cx.focus_handle(),
            show_a: false,
            show_b: false,
            show_alert: false,
        });
        *view_slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view: Entity<G3View> = view_slot.borrow().clone().expect("view");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);

    // Focus background button first.
    view.update_in(&mut vcx, |v, window, cx| {
        window.focus(&v.bg_focus, cx);
    });
    frames(&mut vcx);
    assert!(view.update_in(&mut vcx, |v, window, _| v.bg_focus.is_focused(window)));

    // Open modal A -> Role::Dialog + modal == true + initial focus inside modal A.
    view.update(&mut vcx, |v, cx| {
        v.show_a = true;
        cx.notify();
    });
    frames(&mut vcx);

    let tree = snapshot(&mut vcx);
    let dialog = tree.assert_modal_dialog("Confirm");
    assert_eq!(dialog.role, Role::Dialog);
    assert!(dialog.modal);

    let in_modal = view.update_in(&mut vcx, |v, window, cx| {
        v.modal_a_focus.contains_focused(window, cx)
    });
    assert!(
        in_modal,
        "initial focus must move into modal_dialog on mount"
    );

    // Repeated Tab stays trapped inside modal A and never reaches background button.
    for _ in 0..6 {
        vcx.simulate_keystrokes("tab");
        let (inside, on_bg) = view.update_in(&mut vcx, |v, window, cx| {
            (
                v.modal_a_focus.contains_focused(window, cx),
                v.bg_focus.is_focused(window),
            )
        });
        assert!(inside, "Tab must stay trapped inside modal_dialog");
        assert!(!on_bg, "Tab must not escape to background button");
    }

    // Close modal A, focus background button, and re-open modal A -> initial focus re-triggers.
    view.update_in(&mut vcx, |v, window, cx| {
        v.show_a = false;
        window.focus(&v.bg_focus, cx);
        cx.notify();
    });
    frames(&mut vcx);

    view.update(&mut vcx, |v, cx| {
        v.show_a = true;
        cx.notify();
    });
    frames(&mut vcx);
    let reentered = view.update_in(&mut vcx, |v, window, cx| {
        v.modal_a_focus.contains_focused(window, cx)
    });
    assert!(
        reentered,
        "re-opening modal_dialog must reset keyed ModalFocusEntry and refocus"
    );

    // Mount modal B simultaneously with modal A -> distinct keyed states do not collide.
    view.update(&mut vcx, |v, cx| {
        v.show_b = true;
        cx.notify();
    });
    frames(&mut vcx);
    let both_tree = snapshot(&mut vcx);
    let _ = both_tree.assert_modal_dialog("Confirm");
    let _ = both_tree.assert_modal_dialog("Secondary");
    let in_b = view.update_in(&mut vcx, |v, window, cx| {
        v.modal_b_focus.contains_focused(window, cx)
    });
    assert!(
        in_b,
        "simultaneous modal B with distinct id must trigger its own initial focus"
    );

    // alert_dialog emits Role::AlertDialog + modal == true.
    view.update(&mut vcx, |v, cx| {
        v.show_a = false;
        v.show_b = false;
        v.show_alert = true;
        cx.notify();
    });
    frames(&mut vcx);
    let alert_tree = snapshot(&mut vcx);
    let alert = alert_tree.assert_modal_dialog("Delete?");
    assert_eq!(alert.role, Role::AlertDialog);
    assert!(alert.modal);
}

// ---------------------------------------------------------------------------
// G4: Opening a modal (kit DialogKind & tracked DismissLayer) from context menu restores pre-menu focus
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn opening_modal_from_context_menu_restores_focus_to_pre_menu_owner(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx, "ready-chats-composer");
    let vcx = &mut vcx;

    // Part 1: Kit DialogKind (ArchiveHint) opened while Archive context menu has item focus.
    focus_composer(&app, vcx);
    assert!(composer_focused(&app, vcx));

    app.update(vcx, |app, cx| {
        app.message_ui.menu.open_archive(point(px(40.), px(80.)));
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes("tab");
    assert!(
        !composer_focused(&app, vcx),
        "focus moved into archive context menu item"
    );

    // Menu item action closes the context menu and opens ArchiveHint kit dialog.
    app.update(vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        app.open_archive_hint(cx);
        cx.notify();
    });
    frames(vcx);
    assert!(
        !composer_focused(&app, vcx),
        "kit dialog holds focus while open"
    );

    // Dismiss the kit dialog with Escape -> focus returns to pre-menu owner (composer).
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(
        composer_focused(&app, vcx),
        "dismissing kit dialog opened from context menu must return focus to composer"
    );

    // Part 2: Tracked DismissLayer overlay (sticker-panel) opened from context menu.
    app.update(vcx, |app, cx| {
        app.message_ui.menu.open_archive(point(px(40.), px(80.)));
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes("tab");
    assert!(!composer_focused(&app, vcx));

    app.update(vcx, |app, cx| {
        app.message_ui.menu.close_menu();
        if let Some(session) = app.demo_session.as_mut() {
            session.stickers.stickers.open = true;
        }
        cx.notify();
    });
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        app.pickers
            .reaction_search_input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    assert!(!composer_focused(&app, vcx));

    app.update_in(vcx, |app, window, cx| {
        assert!(app.dismiss_topmost_layer(window, cx));
    });
    frames(vcx);
    assert!(
        composer_focused(&app, vcx),
        "dismissing tracked overlay opened from context menu must return focus to composer"
    );
}

// ---------------------------------------------------------------------------
// G5: ContextMenuTriggerExt (Shift+F10 + ShowContextMenu), disabled menu item, submenu Role::Menu
// ---------------------------------------------------------------------------

struct G5View {
    trigger_focus: FocusHandle,
    opened: Rc<Cell<usize>>,
    items: ContextMenuItems,
}

impl Render for G5View {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opened = self.opened.clone();
        self.items.reset_claims();
        let disabled_row = context_menu_item(
            "disabled-action",
            IconName::Copy,
            "Disabled action",
            cx.theme().foreground,
            false,
            &self.items,
            cx,
        );
        div()
            .id("g5-root")
            .size_full()
            .relative()
            .child(
                div()
                    .id("ctx-trigger")
                    .role(Role::Button)
                    .aria_label("Message row")
                    .track_focus(&self.trigger_focus)
                    .tab_stop(true)
                    .on_context_menu_trigger(move |_, _| {
                        opened.set(opened.get() + 1);
                    })
                    .child("Message"),
            )
            .child(disabled_row)
            .child(submenu_panel(
                "test-submenu",
                vec![div().id("sub-row").child("Sub item").into_any_element()],
                |_| {},
                |_, _, _| {},
                Look::Lines,
                cx,
            ))
    }
}

#[gpui_kit::test]
fn context_menu_trigger_handles_shift_f10_and_a11y_show_context_menu_and_disabled_menu_item(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let opened = Rc::new(Cell::new(0usize));
    let opened_in = opened.clone();
    let view_slot = Rc::new(std::cell::RefCell::new(None));
    let view_slot_in = view_slot.clone();

    let handle = cx.open_window(size(px(800.), px(600.)), move |window, cx| {
        let view = cx.new(|cx| G5View {
            trigger_focus: cx.focus_handle().tab_stop(true),
            opened: opened_in,
            items: ContextMenuItems::default(),
        });
        *view_slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view: Entity<G5View> = view_slot.borrow().clone().expect("view");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    view.update_in(&mut vcx, |v, window, cx| {
        window.focus(&v.trigger_focus, cx);
    });
    frames(&mut vcx);

    // Shift+F10 invokes on_context_menu_trigger.
    vcx.simulate_keystrokes("shift-f10");
    assert_eq!(opened.get(), 1, "Shift+F10 must trigger context menu");

    // AccessibleAction::ShowContextMenu also invokes on_context_menu_trigger.
    let tree = snapshot(&mut vcx);
    let trigger = tree
        .by_label("Message row")
        .into_iter()
        .next()
        .expect("trigger node");
    simulate_action(
        &mut vcx,
        trigger.id,
        AccessibleAction::ShowContextMenu,
        None,
    );
    assert_eq!(
        opened.get(),
        2,
        "AccessibleAction::ShowContextMenu must trigger context menu"
    );

    // Disabled context_menu_item exposes disabled == true.
    let disabled = tree
        .by_label("Disabled action")
        .into_iter()
        .next()
        .expect("disabled menu item");
    assert_eq!(disabled.role, Role::MenuItem);
    assert!(
        disabled.disabled,
        "disabled context_menu_item must set disabled"
    );

    // submenu_panel exposes Role::Menu.
    assert!(
        !tree.by_role(Role::Menu).is_empty(),
        "submenu_panel must expose Role::Menu"
    );
}

// ---------------------------------------------------------------------------
// G6: A11yAnnouncer pre-mounted live regions, single speech, repeat disambiguation & slice replay
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn announcer_pre_mounts_live_regions_announces_status_notes_once_and_survives_slice_replay(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = open_quill_demo(cx, "ready-chats");
    let vcx = &mut vcx;

    // Initial frame: both polite and assertive live regions are pre-mounted and silent.
    let initial = snapshot(vcx);
    let polite = initial
        .by_author_id(LIVE_POLITE_ID)
        .expect("polite live channel pre-mounted");
    assert_eq!(polite.live, Some(Live::Polite));
    assert_eq!(polite.label, None);
    let assertive = initial
        .by_author_id(LIVE_ASSERTIVE_ID)
        .expect("assertive live channel pre-mounted");
    assert_eq!(assertive.live, Some(Live::Assertive));
    assert_eq!(assertive.label, None);

    // Post Info note -> polite channel announces "Copied", zero duplicate polite live region.
    app.update(vcx, |app, cx| {
        app.set_note(StatusNote::info("Copied"));
        cx.notify();
    });
    frames(vcx);
    let after_info = snapshot(vcx);
    let polite = after_info
        .by_author_id(LIVE_POLITE_ID)
        .expect("polite channel");
    assert_eq!(polite.label.as_deref(), Some("Copied"));
    let copied_live: Vec<_> = after_info
        .live_nodes(Live::Polite)
        .into_iter()
        .filter(|n| n.label.as_deref() == Some("Copied"))
        .collect();
    assert_eq!(
        copied_live.len(),
        1,
        "status-toast-text must not create a duplicate live region"
    );

    // Repeat identical Info note -> wire text alternates with ZWSP.
    app.update(vcx, |app, cx| {
        app.set_note(StatusNote::info("Copied"));
        cx.notify();
    });
    frames(vcx);
    let after_repeat = snapshot(vcx);
    assert_eq!(
        after_repeat
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some("Copied\u{200B}")
    );

    // Two identical Info notes in the same frame still flip wire text vs prior frame.
    app.update(vcx, |app, cx| {
        app.set_note(StatusNote::info("Copied"));
        app.set_note(StatusNote::info("Copied"));
        cx.notify();
    });
    frames(vcx);
    let after_double_same_frame = snapshot(vcx);
    assert_eq!(
        after_double_same_frame
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some("Copied")
    );

    // Post Error note -> assertive channel announces "Failed".
    app.update(vcx, |app, cx| {
        app.set_note(StatusNote::error("Failed"));
        cx.notify();
    });
    frames(vcx);
    let after_error = snapshot(vcx);
    assert_eq!(
        after_error
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        Some("Failed")
    );

    // Conversation-only cached slice redraw preserves both live channels intact.
    let (conv_slice, _) = app
        .read_with(vcx, |app, _| app.slices.conversation_ids())
        .expect("conversation slice");
    let _ = take_slice_renders();
    vcx.update(|_, cx| cx.notify(conv_slice));
    let after_replay = snapshot(vcx);
    assert_eq!(
        after_replay
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some("Copied")
    );
    assert_eq!(
        after_replay
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        Some("Failed")
    );
}

// ---------------------------------------------------------------------------
// G7: step_slider_row, EmptyState (busy + duplicate-free description), dialog_heading H1
// ---------------------------------------------------------------------------

struct G7View;

impl Render for G7View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("g7-root")
            .flex()
            .flex_col()
            .child(dialog_heading("Settings"))
            .child(EmptyState::loading("empty-loading").title("Loading chats"))
            .child(
                EmptyState::new("empty-titled", IconName::Search)
                    .title("No results")
                    .hint("Try a different query"),
            )
            .child(EmptyState::new("empty-one-hint", IconName::Search).hint("Only one hint"))
            .child(
                EmptyState::new("empty-two-hints", IconName::Search)
                    .hint("Primary hint\nSecondary hint"),
            )
            .child(EmptyState::new("empty-bare", IconName::Search))
            .child(EmptyState::loading("empty-loading-bare"))
            .child(EmptyState::new("empty-trail-nl", IconName::Search).hint("TrailOnly\n"))
            .child(EmptyState::new("empty-lead-nl", IconName::Search).hint("\nLeadSecond"))
            .child(
                EmptyState::new("empty-blank-nl", IconName::Search)
                    .title("BlankNL")
                    .hint("\n"),
            )
    }
}

#[gpui_kit::test]
fn step_slider_empty_state_and_dialog_heading_emit_expected_semantics(cx: &mut TestAppContext) {
    // Part 1: EmptyState + dialog_heading
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(800.), px(600.)), |window, cx| {
        let view = cx.new(|_| G7View);
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    let tree = snapshot(&mut vcx);

    let heading = tree
        .by_label("Settings")
        .into_iter()
        .next()
        .expect("dialog heading");
    assert_eq!(heading.role, Role::Heading);
    assert_eq!(heading.level, Some(1));

    let loading = tree
        .by_label("Loading chats")
        .into_iter()
        .next()
        .expect("loading empty state");
    assert_eq!(loading.role, Role::Status);
    assert!(loading.busy, "EmptyState::loading must set busy");

    let titled = tree
        .by_label("No results")
        .into_iter()
        .next()
        .expect("titled empty state");
    assert!(!titled.busy);
    assert_eq!(titled.description.as_deref(), Some("Try a different query"));

    let one_hint = tree
        .by_label("Only one hint")
        .into_iter()
        .next()
        .expect("title-less 1-hint empty state");
    assert_eq!(
        one_hint.description, None,
        "single hint promoted to label must not duplicate into description"
    );

    let two_hints = tree
        .by_label("Primary hint")
        .into_iter()
        .next()
        .expect("title-less 2-hint empty state");
    assert_eq!(two_hints.description.as_deref(), Some("Secondary hint"));

    // Empty and newline-padded EmptyStates never emit empty/whitespace label or description.
    let statuses = tree.by_role(Role::Status);
    for status in &statuses {
        assert!(
            status
                .label
                .as_deref()
                .is_none_or(|label| !label.trim().is_empty()),
            "EmptyState must omit empty/whitespace label: {status:#?}"
        );
        assert!(
            status
                .description
                .as_deref()
                .is_none_or(|desc| !desc.trim().is_empty()),
            "EmptyState must omit empty/whitespace description: {status:#?}"
        );
    }
    let unnamed: Vec<_> = statuses.iter().filter(|n| n.label.is_none()).collect();
    assert_eq!(
        unnamed.len(),
        2,
        "bare EmptyState::new and EmptyState::loading must have label == None"
    );
    assert!(unnamed.iter().any(|n| !n.busy && n.description.is_none()));
    assert!(unnamed.iter().any(|n| n.busy && n.description.is_none()));

    for expected in ["TrailOnly", "LeadSecond", "BlankNL"] {
        let node = tree
            .by_label(expected)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("expected EmptyState with label {expected:?}"));
        assert_eq!(
            node.description, None,
            "newline-padded hint for {expected:?} must not emit empty/whitespace description"
        );
    }

    // Part 2: Real QuillApp step_slider_row exposes formatted value on Role::Slider.
    let (app, mut app_vcx) = open_quill_demo(cx, "ready-chats");
    app.update_in(&mut app_vcx, |app, window, cx| {
        app.demo_ready_storage_usage(window, cx);
    });
    frames(&mut app_vcx);
    let storage_tree = snapshot(&mut app_vcx);
    let sliders = storage_tree.by_role(Role::Slider);
    assert!(
        !sliders.is_empty(),
        "storage settings must render step_slider_row sliders"
    );
    assert!(
        sliders
            .iter()
            .all(|s| s.value.as_deref().is_some_and(|v| !v.trim().is_empty())),
        "every step_slider_row slider must expose formatted accessibility_value: {sliders:#?}"
    );
}

// ---------------------------------------------------------------------------
// G8: Security-critical lock-screen privacy isolation & lock-screen announcements
// ---------------------------------------------------------------------------

fn assert_tree_contains_no_text(tree: &A11yTree, forbidden: &str) {
    for node in &tree.0.nodes {
        assert!(
            !node.label.as_deref().is_some_and(|s| s.contains(forbidden)),
            "locked tree leaked {forbidden:?} in node label: {node:#?}"
        );
        assert!(
            !node.value.as_deref().is_some_and(|s| s.contains(forbidden)),
            "locked tree leaked {forbidden:?} in node value: {node:#?}"
        );
    }
}

#[gpui_kit::test]
fn announcer_clears_unlocked_text_on_lock_and_announces_lock_errors(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_quill_demo(cx, "ready-chats");
    let vcx = &mut vcx;

    // Announce unlocked text and verify it is exposed while unlocked.
    app.update(vcx, |app, cx| {
        app.set_note(StatusNote::info("Secret unlocked text"));
        cx.notify();
    });
    frames(vcx);
    let unlocked = snapshot(vcx);
    assert_eq!(
        unlocked
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some("Secret unlocked text")
    );

    // Lock the app -> locked_root transitions announcer to Locked and clears channels.
    app.update(vcx, |app, cx| {
        app.set_locked(true, cx);
    });
    frames(vcx);
    let locked = snapshot(vcx);
    assert_tree_contains_no_text(&locked, "Secret unlocked text");
    assert!(
        locked.by_author_id(LIVE_POLITE_ID).is_some(),
        "polite live channel stays mounted on locked screen"
    );
    assert!(
        locked.by_author_id(LIVE_ASSERTIVE_ID).is_some(),
        "assertive live channel stays mounted on locked screen"
    );

    // Announce an error while locked -> exposed on LIVE_ASSERTIVE_ID on the locked screen.
    app.update(vcx, |app, cx| {
        app.announce_assertive("Wrong passcode", cx);
    });
    frames(vcx);
    let locked_err = snapshot(vcx);
    assert_tree_contains_no_text(&locked_err, "Secret unlocked text");
    let assertive = locked_err
        .by_author_id(LIVE_ASSERTIVE_ID)
        .expect("assertive channel on locked screen");
    assert_eq!(assertive.live, Some(Live::Assertive));
    assert_eq!(assertive.label.as_deref(), Some("Wrong passcode"));

    // Queue an unlocked status note while locked -> it must stay hidden on the
    // locked screen, and on the very first unlocked frame the lock-screen error
    // is cleared while the queued note IS announced (enter_unlocked before upkeep).
    app.update(vcx, |app, cx| {
        app.set_note(StatusNote::info("Queued while locked"));
        cx.notify();
    });
    frames(vcx);
    let locked_with_queued = snapshot(vcx);
    assert_tree_contains_no_text(&locked_with_queued, "Queued while locked");

    app.update(vcx, |app, cx| {
        app.set_locked(false, cx);
    });
    let first_unlocked = snapshot(vcx);
    assert_eq!(
        first_unlocked
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        None,
        "lock-screen error must clear on unlock"
    );
    assert_eq!(
        first_unlocked
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some("Queued while locked"),
        "note queued while locked must announce on the first unlocked frame"
    );
}
