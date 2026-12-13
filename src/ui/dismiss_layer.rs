//! Full-window layers that close on a click outside their content.
//!
//! GPUI hit tests every hitbox under the pointer, topmost first, down to the
//! first one that occludes (`.occlude()`), and a mouse handler fires for each
//! of them. A backdrop that closes on click, drawn beside or around a panel
//! that does not occlude, therefore also closes when the panel itself is
//! clicked; and a backdrop that does not occlude lets the click, hover and
//! scroll reach whatever is drawn behind it as well.
//!
//! [`DismissLayer`] encodes the one arrangement that avoids both. The layer
//! covers the window and occludes, so nothing behind it is reached. Its
//! content is added through [`DismissLayer::content`] or
//! [`DismissLayer::anchored`], which make the content occlude too, so a
//! click on the content never reaches the backdrop. Only a click whose press
//! and release both land outside every content element dismisses it, as a
//! click outside a tdesktop layer or popup does.
//! `scripts/check-click-through.py` rejects hand-built layers of this kind.
#![deny(clippy::indexing_slicing)]

use super::a11y::A11yExt as _;
use gpui_base::FocusTrapElement;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, Global, InteractiveElement,
    IntoElement, MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent, ParentElement, Pixels,
    PlatformInput, Point, Role, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    anchored, div, px,
};
use std::rc::Rc;

/// Whether a modal `DismissLayer` has already moved initial focus inside itself
/// on this mount. Stored in keyed window state so closing and re-opening the
/// modal starts `Fresh` again and simultaneous modals do not collide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ModalFocusEntry {
    #[default]
    Fresh,
    Entered,
}

type OnDismiss = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A window-covering layer that closes when clicked outside its content.
///
/// Three tiers, bottom to top: the root (occludes everything behind; takes
/// the layout, scrim and focus tracking), a backdrop over it that takes the
/// dismissing click, and the content, which occludes the backdrop. The
/// backdrop keeps a click outside the content off the root, so a root that
/// tracks focus does not take focus from the press that closes it.
pub(super) struct DismissLayer {
    id: ElementId,
    root: Stateful<Div>,
    backdrop: Stateful<Div>,
    children: Vec<AnyElement>,
}

impl DismissLayer {
    /// A layer over the whole window that calls `on_dismiss` on a click
    /// that lands outside its content.
    pub(super) fn new(
        id: impl Into<ElementId>,
        on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self::with_backdrop(id, Rc::new(on_dismiss)).0
    }

    /// The layer of a menu: as [`Self::new`], and a right press outside
    /// the content closes the menu and then reaches whatever is under it,
    /// so right-clicking another row, message or tab while a menu is open
    /// opens that one's menu at once, as macOS and tdesktop menus do.
    pub(super) fn menu(
        id: impl Into<ElementId>,
        on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let (mut layer, on_dismiss) = Self::with_backdrop(id, Rc::new(on_dismiss));
        layer.backdrop =
            layer
                .backdrop
                .on_mouse_down(MouseButton::Right, move |press, window, cx| {
                    on_dismiss(&right_click(press), window, cx);
                    pass_on(press, window, cx);
                });
        layer
    }

    fn with_backdrop(id: impl Into<ElementId>, on_dismiss: OnDismiss) -> (Self, OnDismiss) {
        let id = id.into();
        let on_click = on_dismiss.clone();
        let layer = Self {
            root: div().id(id.clone()).occlude().absolute().inset_0(),
            id,
            backdrop: div()
                .id("dismiss-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .on_click(move |event, window, cx| on_click(event, window, cx)),
            children: Vec::new(),
        };
        (layer, on_dismiss)
    }

    /// Style the layer itself: its scrim, how it lays out the content,
    /// focus. Content goes through [`Self::content`].
    pub(super) fn layer(mut self, style: impl FnOnce(Stateful<Div>) -> Stateful<Div>) -> Self {
        self.root = style(self.root);
        self
    }

    /// Content laid out by the layer (centered panels, cards). It occludes,
    /// so its clicks, hover and scroll stay on it.
    pub(super) fn content<E>(mut self, content: E) -> Self
    where
        E: InteractiveElement + IntoElement,
    {
        self.children.push(content.occlude().into_any_element());
        self
    }

    /// Content at `position` in the window, kept 8 px inside its edges
    /// (menus and popups). Wrapped in an occluding box of its own size.
    /// In Floating it pops in from the corner at `position`
    /// (`chrome::menu_pop`).
    pub(super) fn anchored(
        mut self,
        position: Point<Pixels>,
        content: impl IntoElement,
        look: quill::layout_style::Look,
        cx: &App,
    ) -> Self {
        let content = div().occlude().child(content).into_any_element();
        self.children.push(
            anchored()
                .position(position)
                .snap_to_window_with_margin(px(8.))
                .child(super::chrome::menu_pop::menu_pop(
                    content, position, look, cx,
                ))
                .into_any_element(),
        );
        self
    }

    /// Things drawn over the layer that take no input of their own (an
    /// animation painter). Clicks through them still dismiss.
    pub(super) fn decorations(
        mut self,
        decorations: impl IntoIterator<Item = impl IntoElement>,
    ) -> Self {
        self.children
            .extend(decorations.into_iter().map(IntoElement::into_any_element));
        self
    }

    fn build(self) -> Stateful<Div> {
        self.root.child(self.backdrop).children(self.children)
    }

    /// Finish the layer with Tab kept inside it (menus): `focus` should be
    /// tracked on the layer through [`Self::layer`].
    pub(super) fn focus_trap(self, id: impl Into<ElementId>, focus: &FocusHandle) -> AnyElement {
        self.build().focus_trap(id, focus).into_any_element()
    }

    /// Finish the layer as a modal `Role::Dialog`: sets `aria_label`,
    /// `node.set_modal()`, traps Tab/Shift+Tab inside via `FocusTrapElement`
    /// (which owns `track_focus(focus)`), and focuses `focus` on first mount
    /// unless a descendant already holds focus.
    ///
    /// Close-time focus restoration is handled by `esc_stack::track_layer_focus`
    /// for layers listed in `esc_stack::FOCUS_RETURN_LAYERS`; overlays not in
    /// that list must either be added there or restore focus in their close handler.
    #[allow(dead_code)]
    pub(super) fn modal_dialog(
        self,
        label: impl Into<SharedString>,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.modal_with_role(Role::Dialog, label, focus, window, cx)
    }

    /// Like [`Self::modal_dialog`] with `Role::AlertDialog` for destructive
    /// confirmations and urgent modal prompts.
    ///
    /// Close-time focus restoration requires listing the overlay in
    /// `esc_stack::FOCUS_RETURN_LAYERS` or restoring focus in its close handler.
    #[allow(dead_code)]
    pub(super) fn alert_dialog(
        self,
        label: impl Into<SharedString>,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.modal_with_role(Role::AlertDialog, label, focus, window, cx)
    }

    #[allow(dead_code)]
    fn modal_with_role(
        mut self,
        role: Role,
        label: impl Into<SharedString>,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let entry = window.use_keyed_state((self.id.clone(), "modal-focus-entry"), cx, |_, _| {
            ModalFocusEntry::Fresh
        });
        if *entry.read(cx) == ModalFocusEntry::Fresh {
            entry.update(cx, |stage, _| *stage = ModalFocusEntry::Entered);
            let focus = focus.clone();
            // window-scope: modal focus handle belongs to this native window, not swapped QuillApp state.
            window.defer(cx, move |window, cx| {
                if !focus.contains_focused(window, cx) {
                    window.focus(&focus, cx);
                }
            });
        }
        let trap_id = (self.id.clone(), "modal-trap");
        self.root = self.root.role(role).aria_label(label).a11y_modal();
        // FocusTrapElement::focus_trap owns track_focus(focus) on the root.
        self.build().focus_trap(trap_id, focus).into_any_element()
    }
}

/// The click a menu's dismiss callback is handed for a right press.
fn right_click(press: &MouseDownEvent) -> ClickEvent {
    ClickEvent::Mouse(MouseClickEvent {
        down: press.clone(),
        up: MouseUpEvent {
            button: press.button,
            position: press.position,
            modifiers: press.modifiers,
            click_count: press.click_count,
        },
    })
}

/// Set while a right press that closed a menu is sent on, so a press that
/// lands on another menu layer closes that one only and goes no further.
struct PassingOn;

impl Global for PassingOn {}

/// Send `press` again once the closed menu is out of the frame: GPUI hit
/// tests against the last drawn frame, where the layer still covers the
/// window, so the frame is drawn first (as GPUI does before a key press).
fn pass_on(press: &MouseDownEvent, window: &mut Window, cx: &mut App) {
    if cx.has_global::<PassingOn>() {
        return;
    }
    let press = press.clone();
    window.defer(cx, move |window, cx| {
        window.draw(cx).clear(cx);
        cx.set_global(PassingOn);
        window.dispatch_event(PlatformInput::MouseDown(press), cx);
        cx.remove_global::<PassingOn>();
        window.refresh();
    });
}

impl IntoElement for DismissLayer {
    type Element = Stateful<Div>;

    fn into_element(self) -> Self::Element {
        self.build()
    }
}

/// The layers in the app, over the screenshot demos.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "click_through_tests.rs"]
mod click_through_tests;

/// A right press outside a menu opens the next target's menu.
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "menu_switch_tests.rs"]
mod menu_switch_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use super::DismissLayer;
    use gpui_kit::prelude::FluentBuilder;
    use gpui_kit::{
        ClickEvent, Context, Entity, InteractiveElement, IntoElement, Modifiers, MouseButton,
        ParentElement, Render, ScrollDelta, ScrollEvent, ScrollSource, StatefulInteractiveElement,
        Styled, TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px, size,
    };

    /// A button behind, and a layer over it with a panel that holds a
    /// button of its own: centered by the layer, or anchored at 100,100.
    #[derive(Default)]
    struct Probe {
        anchored: bool,
        /// Built with `DismissLayer::menu`.
        menu: bool,
        open: bool,
        behind_clicks: u32,
        behind_right_presses: u32,
        behind_scrolls: u32,
        behind_hovered: bool,
        panel_clicks: u32,
        panel_scrolls: u32,
    }

    impl Render for Probe {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let panel = div()
                .id("panel")
                .w(px(200.))
                .h(px(100.))
                .p(px(20.))
                .on_scroll(cx.listener(|this, _, _, _| this.panel_scrolls += 1))
                .child(
                    div()
                        .id("panel-button")
                        .size(px(20.))
                        .on_click(cx.listener(|this, _, _, _| this.panel_clicks += 1)),
                );
            let anchored = self.anchored;
            let menu = self.menu;
            div()
                .size_full()
                .child(
                    div()
                        .id("behind")
                        .size_full()
                        .on_click(cx.listener(|this, _, _, _| this.behind_clicks += 1))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, _, _| this.behind_right_presses += 1),
                        )
                        .on_scroll(cx.listener(|this, _, _, _| this.behind_scrolls += 1))
                        .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                            this.behind_hovered |= *hovered;
                        })),
                )
                .when(self.open, |root| {
                    let dismiss = cx.listener(|this: &mut Self, _: &ClickEvent, _, cx| {
                        this.open = false;
                        cx.notify();
                    });
                    let layer = if menu {
                        DismissLayer::menu("layer", dismiss)
                    } else {
                        DismissLayer::new("layer", dismiss)
                    };
                    let layer = if anchored {
                        layer.anchored(
                            point(px(100.), px(100.)),
                            panel,
                            quill::layout_style::CLASSIC.look,
                            cx,
                        )
                    } else {
                        layer
                            .layer(|layer| layer.flex().items_center().justify_center())
                            .content(panel)
                    };
                    root.child(layer)
                })
        }
    }

    // A 400x300 window: either way the panel spans x 100..300, y 100..200,
    // its button x 120..140, y 120..140.
    fn open_probe(
        cx: &mut TestAppContext,
        anchored: bool,
    ) -> (Entity<Probe>, &mut VisualTestContext) {
        open_layer(cx, anchored, false)
    }

    fn open_layer(
        cx: &mut TestAppContext,
        anchored: bool,
        menu: bool,
    ) -> (Entity<Probe>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (view, vcx) = cx.add_window_view(move |_, _| Probe {
            anchored,
            menu,
            open: true,
            ..Probe::default()
        });
        vcx.simulate_resize(size(px(400.), px(300.)));
        vcx.run_until_parked();
        (view, vcx)
    }

    #[gpui_kit::test]
    fn clicks_on_the_content_keep_the_layer_open(cx: &mut TestAppContext) {
        for anchored in [false, true] {
            let (view, vcx) = open_probe(cx, anchored);
            vcx.simulate_click(point(px(130.), px(130.)), Modifiers::default());
            vcx.simulate_click(point(px(250.), px(180.)), Modifiers::default());
            vcx.run_until_parked();
            view.read_with(vcx, |probe, _| {
                assert!(
                    probe.open,
                    "a click on the panel or its button ({anchored})"
                );
                assert_eq!(probe.panel_clicks, 1, "the button still works ({anchored})");
                assert_eq!(probe.behind_clicks, 0);
            });
        }
    }

    #[gpui_kit::test]
    fn a_click_outside_closes_it_and_reaches_nothing_behind(cx: &mut TestAppContext) {
        for anchored in [false, true] {
            let (view, vcx) = open_probe(cx, anchored);
            vcx.simulate_click(point(px(20.), px(20.)), Modifiers::default());
            vcx.run_until_parked();
            view.read_with(vcx, |probe, _| {
                assert!(!probe.open, "the layer closes ({anchored})");
                assert_eq!(probe.behind_clicks, 0, "the button behind is not pressed");
            });
        }
    }

    #[gpui_kit::test]
    fn a_press_on_the_content_released_outside_keeps_it_open(cx: &mut TestAppContext) {
        for anchored in [false, true] {
            let (view, vcx) = open_probe(cx, anchored);
            let (inside, outside) = (point(px(250.), px(150.)), point(px(20.), px(20.)));
            vcx.simulate_mouse_down(inside, MouseButton::Left, Modifiers::default());
            vcx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
            vcx.run_until_parked();
            view.read_with(vcx, |probe, _| {
                assert!(probe.open, "a drag out ({anchored})")
            });
        }
    }

    #[gpui_kit::test]
    fn hover_and_scroll_stay_on_the_layer(cx: &mut TestAppContext) {
        for anchored in [false, true] {
            let (view, vcx) = open_probe(cx, anchored);
            for position in [point(px(250.), px(150.)), point(px(20.), px(20.))] {
                vcx.simulate_mouse_move(position, None, Modifiers::default());
                vcx.simulate_event(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                    source: ScrollSource::Pointer,
                });
            }
            vcx.run_until_parked();
            view.read_with(vcx, |probe, _| {
                assert_eq!(probe.panel_scrolls, 1, "the panel scrolls ({anchored})");
                assert_eq!(probe.behind_scrolls, 0, "nothing behind scrolls");
                assert!(!probe.behind_hovered, "nothing behind is hovered");
            });
        }
    }

    #[gpui_kit::test]
    fn a_right_press_outside_a_menu_closes_it_and_reaches_what_is_behind(cx: &mut TestAppContext) {
        for anchored in [false, true] {
            let (view, vcx) = open_layer(cx, anchored, true);
            vcx.simulate_mouse_down(
                point(px(20.), px(20.)),
                MouseButton::Right,
                Modifiers::default(),
            );
            vcx.run_until_parked();
            view.read_with(vcx, |probe, _| {
                assert!(!probe.open, "the menu closes ({anchored})");
                assert_eq!(
                    probe.behind_right_presses, 1,
                    "the press reaches behind once"
                );
                assert_eq!(probe.behind_clicks, 0);
            });
        }
    }

    #[gpui_kit::test]
    fn a_right_press_on_a_menu_or_outside_another_layer_reaches_nothing_behind(
        cx: &mut TestAppContext,
    ) {
        for anchored in [false, true] {
            // On the menu's own panel: it stays.
            let (view, vcx) = open_layer(cx, anchored, true);
            vcx.simulate_mouse_down(
                point(px(250.), px(150.)),
                MouseButton::Right,
                Modifiers::default(),
            );
            vcx.run_until_parked();
            view.read_with(vcx, |probe, _| {
                assert!(probe.open, "a right press on the menu ({anchored})");
                assert_eq!(probe.behind_right_presses, 0);
            });
            // Outside a layer that is not a menu (a dialog): nothing behind.
            let (view, vcx) = open_layer(cx, anchored, false);
            vcx.simulate_mouse_down(
                point(px(20.), px(20.)),
                MouseButton::Right,
                Modifiers::default(),
            );
            vcx.run_until_parked();
            view.read_with(vcx, |probe, _| {
                assert!(probe.open, "a dialog ignores a right press ({anchored})");
                assert_eq!(probe.behind_right_presses, 0);
            });
        }
    }
}
