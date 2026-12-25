use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, Axis, Bounds, ClickEvent, Div, Element, ElementId, Entity, FocusHandle,
    GlobalElementId, InspectorElementId, InteractiveElement, Interactivity, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, ParentElement, Pixels, Refineable as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, StyleRefinement, Styled, WeakFocusHandle, Window,
    accesskit, div, prelude::FluentBuilder as _, relative,
};
use smallvec::SmallVec;

use crate::{
    LayoutDirection, StateStyle, StyledExt as _, TestSupportExt as _,
    a11y_disabled::A11yDisabledExt as _,
};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type FocusTabHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// An unstyled tab that owns pointer activation and accessibility behavior.
///
/// Inside a [`Tabs`] list the tab also takes part in the list's roving
/// keyboard focus: it is focusable, Enter and Space activate it like a click,
/// and the list moves focus between its tabs with the arrow keys. A tab
/// rendered outside a [`Tabs`] list is pointer-only, as before.
#[derive(IntoElement)]
pub struct Tab {
    id: ElementId,
    base: Div,
    style: StyleRefinement,
    semantic_styles: TabStyles,
    selected: bool,
    disabled: bool,
    children: SmallVec<[AnyElement; 2]>,
    on_click: Option<ClickHandler>,
    accessibility_label: Option<SharedString>,
    position_in_set: Option<usize>,
    size_of_set: Option<usize>,
}

impl Tab {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            base: div(),
            style: StyleRefinement::default(),
            semantic_styles: TabStyles::default(),
            selected: false,
            disabled: false,
            children: SmallVec::new(),
            on_click: None,
            accessibility_label: None,
            position_in_set: None,
            size_of_set: None,
        }
    }

    /// Updates the element identity used when the tab is rendered.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Sets this tab's one-based position and the tab list's total size, so
    /// assistive technology can announce "tab 2 of 5".
    ///
    /// When every tab in a [`Tabs`] list declares `set_position`, `Tabs`
    /// orders keyboard navigation, fallback tab-stop selection, and
    /// [`Tabs::on_focus_tab`]'s zero-based index by `position_in_set` (which
    /// equals `position - 1` for full `1..=N` sets).
    pub fn set_position(mut self, position: usize, size: usize) -> Self {
        // QUILL: Quill's gpui takes the 1-based WAI-ARIA position and stores
        // AccessKit's 0-based one (`Interactivity::aria_position_in_set`).
        self.position_in_set = Some(position);
        self.size_of_set = Some(size);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn styles(mut self, build: impl FnOnce(TabStyles) -> TabStyles) -> Self {
        self.semantic_styles = build(self.semantic_styles);
        self
    }

    fn resolved_style(&self) -> StyleRefinement {
        crate::state_style::resolve_style(
            &self.style,
            [
                self.selected.then_some(&self.semantic_styles.selected),
                self.disabled.then_some(&self.semantic_styles.disabled),
            ]
            .into_iter()
            .flatten(),
        )
    }
}

#[derive(Default)]
pub struct TabStyles {
    selected: StyleRefinement,
    disabled: StyleRefinement,
}

impl TabStyles {
    pub fn selected(mut self, build: impl FnOnce(StateStyle) -> StateStyle) -> Self {
        self.selected
            .refine(&build(StateStyle::default()).into_refinement());
        self
    }

    pub fn disabled(mut self, build: impl FnOnce(StateStyle) -> StateStyle) -> Self {
        self.disabled
            .refine(&build(StateStyle::default()).into_refinement());
        self
    }
}

impl Styled for Tab {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Tab {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for Tab {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Tab {}

impl RenderOnce for Tab {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let disabled = self.disabled;
        let style = self.resolved_style();

        // Join the enclosing tab list, if any. The handle is keyed by the
        // tab's id so focus survives rerenders and controlled selection
        // changes; the list decides which tab is the single tab stop.
        let list = TabListScope::current();
        let standalone_size = self.size_of_set.filter(|_| list.is_none());
        let focus_handle = list.as_ref().map(|list| {
            let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_stop(false)
            });
            let handle = state.read(cx).clone();
            list.registry.borrow_mut().push(TabEntry {
                state,
                focus_handle: handle.clone(),
                selected: self.selected,
                disabled,
                position_in_set: self.position_in_set,
                size_of_set: self.size_of_set,
            });
            handle
        });

        let pointer_focus = focus_handle.clone();
        let pointer_list = list;

        self.base
            .id(self.id)
            .test_support()
            .when_some(focus_handle, |this, handle| this.track_focus(&handle))
            .role(Role::Tab)
            // Match Button's neutral control geometry: a fixed-size tab
            // centers ordinary content, while callers still own its size,
            // spacing and visual treatment.
            .flex()
            .items_center()
            .justify_center()
            .line_height(relative(1.))
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .aria_selected(self.selected)
            .when_some(self.position_in_set, |this, position| {
                this.aria_position_in_set(position)
            })
            .when_some(standalone_size, |this, size| this.aria_size_of_set(size))
            .on_any_mouse_down(move |event, window, cx| {
                if event.button == MouseButton::Left {
                    // Stopping propagation skips Div's automatic focus handler.
                    // A nested control may already have claimed the pointer focus.
                    if !disabled
                        && !window.default_prevented()
                        && let Some(handle) = pointer_focus.as_ref()
                    {
                        if let Some(list) = pointer_list.as_ref() {
                            list.set_last_focused(Some(handle));
                        }
                        window.focus(handle, cx);
                        window.prevent_default();
                    }
                    cx.stop_propagation();
                } else {
                    // Non-left presses (Right/Middle) must not trigger Div's
                    // automatic focus transfer or `on_focus_tab` scrolling,
                    // while still bubbling to context-menu listeners.
                    window.prevent_default();
                }
            })
            .when_some(
                (!disabled).then_some(self.on_click).flatten(),
                |this, on_click| {
                    this.on_key_down(crate::actions::claim_enter)
                        .on_click(move |event, window, cx| on_click(event, window, cx))
                },
            )
            .children(self.children)
            .refine_style(&style)
            .a11y_disabled(disabled)
    }
}

/// An unstyled collection root for [`Tab`] elements.
///
/// Controlled selection and activation stay with the child tabs: the
/// application decides which tab is selected and what activating one does.
/// The root supplies the tab-list semantics and the keyboard contract of the
/// ARIA tabs pattern (manual activation):
///
/// - The list is one tab stop. `Tab` enters it on the selected tab (the first
///   enabled tab when none is selected) and leaves it with the next `Tab`.
///   [`Tabs::tab_stop`] can take the list out of the `Tab` order.
/// - Left and Right move focus to the previous or next enabled tab, wrapping
///   at either end; in a right-to-left layout the next tab sits to the left.
///   A vertical list ([`Tabs::axis`]) uses Up and Down instead.
/// - Home and End move focus to the first and last enabled tab.
/// - Enter and Space activate the focused tab, running its click handler.
/// - Disabled tabs are skipped and never take focus from the keyboard.
///
/// Moving focus does not select: selection follows activation, so a
/// controlled list never changes behind the application's back.
#[derive(IntoElement)]
pub struct Tabs {
    id: ElementId,
    base: gpui::Stateful<Div>,
    style: StyleRefinement,
    axis: Axis,
    synthetic_children: Option<Box<dyn FnOnce(&mut gpui::A11ySubtreeBuilder)>>,
    tab_stop: bool,
    on_focus_tab: Option<FocusTabHandler>,
    children: SmallVec<[AnyElement; 2]>,
}

impl Tabs {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            style: StyleRefinement::default(),
            axis: Axis::Horizontal,
            synthetic_children: None,
            tab_stop: true,
            on_focus_tab: None,
            children: SmallVec::new(),
            id,
        }
    }

    /// The direction the tabs run: horizontal (Left/Right, the default) or
    /// vertical (Up/Down). Assistive technology hears the same orientation.
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    /// Whether the list is reachable with the `Tab` key, default is true.
    ///
    /// When false, no tab is a tab stop: `Tab` skips the list, while a pointer
    /// press and the arrow keys still move focus between its tabs.
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// Called when non-pointer focus arrives on a tab (`Tab`/`Shift+Tab`,
    /// `Left`/`Right`/`Up`/`Down`/`Home`/`End`, or AccessKit `Action::Focus`),
    /// with its zero-based logical index. Pointer presses (`Left`/`Right`/
    /// `Middle`) do not fire this callback.
    ///
    /// When every tab in the list declares [`Tab::set_position`], tabs are
    /// ordered by `position_in_set` so keyboard navigation, fallback tab-stop
    /// selection, and this zero-based index follow logical order (matching
    /// `position - 1` for full `1..=N` sets).
    pub fn on_focus_tab(
        mut self,
        listener: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_focus_tab = Some(Rc::new(listener));
        self
    }
}

/// A tab registered with its list during the list's layout, in logical order
/// (tree order, or sorted by `position_in_set` when every tab declares one).
struct TabEntry {
    /// Holds the handle the tab tracks; its tab-stop flag is what the
    /// window's tab order reads when the tab next paints.
    state: Entity<FocusHandle>,
    focus_handle: FocusHandle,
    selected: bool,
    disabled: bool,
    position_in_set: Option<usize>,
    size_of_set: Option<usize>,
}

type TabRegistry = RefCell<Vec<TabEntry>>;

/// Per-list state retained across frames so key handlers, pointer presses, and
/// prepaint focus-arrival detection stay in sync.
#[derive(Default)]
struct TabListState {
    registry: TabRegistry,
    last_focused: RefCell<Option<WeakFocusHandle>>,
}

impl TabListState {
    fn set_last_focused(&self, handle: Option<&FocusHandle>) {
        *self.last_focused.borrow_mut() = handle.map(FocusHandle::downgrade);
    }

    fn is_last_focused(&self, handle: &WeakFocusHandle) -> bool {
        self.last_focused.borrow().as_ref() == Some(handle)
    }
}

thread_local! {
    static TAB_LIST_STACK: RefCell<Vec<Rc<TabListState>>> = const { RefCell::new(Vec::new()) };
}

/// Wraps a tab list so the tabs rendered while it lays out register with it.
///
/// `Tabs` holds its children as erased elements, and each `Tab` renders
/// lazily while its parent lays out. Publishing the list's state for the
/// duration of that layout lets the tabs join it without a typed child API,
/// so tabs nested in wrappers or lists still count, and the registry always
/// matches what was rendered last.
struct TabListScope {
    state: Rc<TabListState>,
    tab_stop: bool,
    on_focus_tab: Option<FocusTabHandler>,
    inner: AnyElement,
}

impl TabListScope {
    fn current() -> Option<Rc<TabListState>> {
        TAB_LIST_STACK.with(|stack| stack.borrow().last().cloned())
    }
}

impl Element for TabListScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.state.registry.borrow_mut().clear();
        TAB_LIST_STACK.with(|stack| stack.borrow_mut().push(self.state.clone()));
        let layout_id = self.inner.request_layout(window, cx);
        TAB_LIST_STACK.with(|stack| stack.borrow_mut().pop());
        let mut entries = self.state.registry.borrow_mut();
        if entries.len() > 1 && entries.iter().all(|e| e.position_in_set.is_some()) {
            entries.sort_by_key(|e| e.position_in_set);
        }
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if sync_tab_stops(&self.state.registry.borrow(), self.tab_stop, window, cx) {
            // QUILL: the tabs pick up the flag when the view that draws them
            // renders again; re-render that view on the next frame, not the
            // whole window (upstream refreshes the window, which redraws every
            // cached view on each tab switch).
            let view = window.current_view();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        let now_focused = self
            .state
            .registry
            .borrow()
            .iter()
            .find(|entry| entry.focus_handle.is_focused(window))
            .map(|entry| entry.focus_handle.downgrade());
        match now_focused {
            None => self.state.set_last_focused(None),
            Some(focused) if !self.state.is_last_focused(&focused) => {
                *self.state.last_focused.borrow_mut() = Some(focused.clone());
                if let Some(on_focus_tab) = self.on_focus_tab.clone() {
                    let state = self.state.clone();
                    window.defer(cx, move |window, cx| {
                        if !state.is_last_focused(&focused) {
                            return;
                        }
                        let live_ix = state.registry.borrow().iter().position(|entry| {
                            entry.focus_handle == focused && entry.focus_handle.is_focused(window)
                        });
                        if let Some(ix) = live_ix {
                            on_focus_tab(ix, window, cx);
                        }
                    });
                }
            }
            Some(_) => {}
        }
        self.inner.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

/// Make exactly one enabled tab the list's tab stop: the focused tab while
/// the list has focus, otherwise the selected tab, otherwise the first.
/// A list that is not a tab stop leaves every tab out of the `Tab` order.
/// Returns `true` when any tab's flag changed and tabs need another render.
fn sync_tab_stops(entries: &[TabEntry], tab_stop: bool, window: &Window, cx: &mut App) -> bool {
    let enabled = |entry: &&TabEntry| !entry.disabled;
    let stop = tab_stop
        .then(|| {
            entries
                .iter()
                .filter(enabled)
                .find(|entry| entry.focus_handle.is_focused(window))
                .or_else(|| entries.iter().filter(enabled).find(|entry| entry.selected))
                .or_else(|| entries.iter().find(|entry| !entry.disabled))
        })
        .flatten()
        .map(|entry| entry.focus_handle.clone());

    let mut changed = false;
    for entry in entries {
        let is_stop = stop.as_ref() == Some(&entry.focus_handle);
        entry.state.update(cx, |handle, _| {
            if handle.tab_stop != is_stop {
                *handle = handle.clone().tab_stop(is_stop);
                changed = true;
            }
        });
    }
    changed
}

enum Step {
    Next,
    Previous,
    First,
    Last,
}

fn handle_key_down(
    axis: Axis,
    tab_stop: bool,
    state: &TabListState,
    on_focus_tab: Option<&FocusTabHandler>,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let modifiers = &event.keystroke.modifiers;
    if modifiers.modified() {
        return;
    }
    let rtl = LayoutDirection::global(cx).is_rtl();
    let step = match (axis, event.keystroke.key.as_str()) {
        (Axis::Horizontal, "left") if rtl => Step::Next,
        (Axis::Horizontal, "left") => Step::Previous,
        (Axis::Horizontal, "right") if rtl => Step::Previous,
        (Axis::Horizontal, "right") => Step::Next,
        (Axis::Vertical, "up") => Step::Previous,
        (Axis::Vertical, "down") => Step::Next,
        (_, "home") => Step::First,
        (_, "end") => Step::Last,
        _ => return,
    };

    let (current, target, focus_target) = {
        let entries = state.registry.borrow();
        let Some(current) = entries
            .iter()
            .position(|entry| entry.focus_handle.is_focused(window))
        else {
            return;
        };
        let enabled: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter_map(|(ix, entry)| (!entry.disabled).then_some(ix))
            .collect();
        let (Some(&first), Some(&last)) = (enabled.first(), enabled.last()) else {
            return;
        };
        let target = match step {
            Step::First => first,
            Step::Last => last,
            Step::Next => enabled
                .iter()
                .copied()
                .find(|&ix| ix > current)
                .unwrap_or(first),
            Step::Previous => enabled
                .iter()
                .rev()
                .copied()
                .find(|&ix| ix < current)
                .unwrap_or(last),
        };
        let Some(focus_target) = entries.get(target).map(|entry| entry.focus_handle.clone()) else {
            return;
        };
        (current, target, focus_target)
    };

    if target != current {
        state.set_last_focused(Some(&focus_target));
        window.focus(&focus_target, cx);
        let tab_stops_changed = sync_tab_stops(&state.registry.borrow(), tab_stop, window, cx);
        if tab_stops_changed {
            window.refresh();
        }
        if let Some(on_focus_tab) = on_focus_tab {
            on_focus_tab(target, window, cx);
        }
    }
    cx.stop_propagation();
}

impl Styled for Tabs {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Tabs {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for Tabs {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Tabs {
    fn a11y_synthetic_children(
        mut self,
        f: impl FnOnce(&mut gpui::A11ySubtreeBuilder) + 'static,
    ) -> Self {
        self.synthetic_children = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Tabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            base,
            style,
            axis,
            synthetic_children,
            tab_stop,
            on_focus_tab,
            children,
        } = self;

        // The state outlives the frame so key handlers, pointer presses, and
        // prepaint see the tabs rendered last in logical order.
        let state = window
            .use_keyed_state(id, cx, |_, _| Rc::new(TabListState::default()))
            .read(cx)
            .clone();
        let key_handler = {
            let state = state.clone();
            let on_focus_tab = on_focus_tab.clone();
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                handle_key_down(
                    axis,
                    tab_stop,
                    &state,
                    on_focus_tab.as_ref(),
                    event,
                    window,
                    cx,
                );
            }
        };

        TabListScope {
            state: state.clone(),
            tab_stop,
            on_focus_tab,
            inner: tab_list(base, axis)
                .on_key_down(key_handler)
                // The items register during layout. Use their declared total
                // since the group may render only part of the set.
                .a11y_synthetic_children(move |builder| {
                    let entries = state.registry.borrow();
                    if let Some(size) = entries.iter().find_map(|entry| entry.size_of_set) {
                        builder.parent_node().set_size_of_set(size);
                    }
                    if let Some(build) = synthetic_children {
                        build(builder);
                    }
                })
                .children(children)
                .refine_style(&style)
                .into_any_element(),
        }
    }
}

/// The tab list's own semantics: its role and the orientation that tells
/// assistive technology which arrow keys move between the tabs.
fn tab_list(base: gpui::Stateful<Div>, axis: Axis) -> gpui::Stateful<Div> {
    base.role(Role::TabList).aria_orientation(match axis {
        Axis::Horizontal => accesskit::Orientation::Horizontal,
        Axis::Vertical => accesskit::Orientation::Vertical,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ElementExt as _;
    use std::{
        cell::Cell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    use gpui::{
        Context, Modifiers, Render, Role, VisualTestContext, accesskit, canvas, hsla, point, px,
    };

    struct TabHarness {
        disabled: bool,
        clicks: Rc<Cell<usize>>,
    }

    impl Render for TabHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.clicks.clone();
            Tab::new("tab")
                .disabled(self.disabled)
                .size(px(100.))
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
        }
    }

    fn harness(
        cx: &mut gpui::TestAppContext,
        disabled: bool,
    ) -> (&mut VisualTestContext, Rc<Cell<usize>>) {
        let clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let clicks = clicks.clone();
            move |_, _| TabHarness { disabled, clicks }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (cx, clicks)
    }

    #[gpui::test]
    fn pointer_activation_and_disabled_gating_match_tabs(cx: &mut gpui::TestAppContext) {
        let (cx, clicks) = harness(cx, false);
        cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());
        assert_eq!(clicks.get(), 1);

        let (cx, clicks) = harness(cx, true);
        cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());
        assert_eq!(clicks.get(), 0);
    }

    #[gpui::test]
    fn fixed_height_tab_centers_ordinary_child_geometry(cx: &mut gpui::TestAppContext) {
        type Captured = Arc<
            Mutex<(
                Option<gpui::Bounds<gpui::Pixels>>,
                Option<gpui::Bounds<gpui::Pixels>>,
            )>,
        >;

        struct AlignmentProbe(Captured);

        impl Render for AlignmentProbe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let root_capture = self.0.clone();
                let child_capture = self.0.clone();
                Tab::new("alignment-tab")
                    .w(px(120.))
                    .h(px(40.))
                    .child(
                        div()
                            .w(px(48.))
                            .h(px(12.))
                            .on_prepaint(move |bounds, _, _| {
                                child_capture.lock().unwrap().1 = Some(bounds);
                            }),
                    )
                    .on_prepaint(move |bounds, _, _| {
                        root_capture.lock().unwrap().0 = Some(bounds);
                    })
            }
        }

        let captured = Arc::new(Mutex::new((None, None)));
        let (_, context) = cx.add_window_view({
            let captured = captured.clone();
            move |_, _| AlignmentProbe(captured)
        });
        context.update(|window, cx| window.draw(cx).clear(cx));

        let (root, child) = *captured.lock().unwrap();
        assert_eq!(
            child.expect("child bounds").center(),
            root.expect("tab bounds").center()
        );
    }

    #[gpui::test]
    fn standalone_tab_keeps_its_set_size(cx: &mut gpui::TestAppContext) {
        cx.add_empty_window().update(|window, cx| {
            let mut node = accesskit::Node::new(Role::Tab);
            Tab::new("last")
                .set_position(3, 3)
                .render(window, cx)
                .into_element()
                .write_a11y_info(&mut node);
            assert_eq!(node.position_in_set(), Some(2));
            assert_eq!(node.size_of_set(), Some(3));
        });
    }

    #[gpui::test]
    fn exposes_tab_accessibility_state(cx: &mut gpui::TestAppContext) {
        type Captured = Arc<Mutex<Option<(accesskit::Node, accesskit::Node)>>>;

        struct Probe(Captured);

        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let captured = self.0.clone();
                canvas(
                    move |_, window, cx| {
                        let mut info = |tab: Tab| {
                            let mut node = accesskit::Node::new(Role::Tab);
                            tab.render(window, cx)
                                .into_element()
                                .write_a11y_info(&mut node);
                            node
                        };
                        let selected = info(
                            Tab::new("selected")
                                .selected(true)
                                .set_position(1, 3)
                                .accessibility_label("Account")
                                .accessibility_id("settings.account")
                                .on_click(|_, _, _| {}),
                        );
                        let disabled =
                            info(Tab::new("disabled").disabled(true).on_click(|_, _, _| {}));
                        *captured.lock().unwrap() = Some((selected, disabled));
                    },
                    |_, _, _, _| {},
                )
            }
        }

        let captured: Captured = Arc::new(Mutex::new(None));
        let result = captured.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Probe(captured));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let (selected, disabled) = result.lock().unwrap().take().unwrap();

        assert_eq!(selected.role(), Role::Tab);
        assert_eq!(selected.label(), Some("Account"));
        assert_eq!(selected.author_id(), Some("settings.account"));
        assert_eq!(selected.position_in_set(), Some(0));
        assert_eq!(selected.is_selected(), Some(true));
        assert!(selected.supports_action(accesskit::Action::Click));
        assert!(!disabled.supports_action(accesskit::Action::Click));
    }

    #[gpui::test]
    fn semantic_styles_preserve_the_legacy_state_priority(_cx: &mut gpui::TestAppContext) {
        let expected = hsla(0.3, 0.4, 0.5, 1.0);
        let mut tab = Tab::new("tab")
            .selected(true)
            .disabled(true)
            .styles(|styles| {
                styles
                    .selected(|style| style.opacity(0.8))
                    .disabled(|style| style.opacity(0.5))
            })
            .opacity(0.9);

        assert_eq!(tab.resolved_style().opacity, Some(0.5));
        tab.style().background = Some(expected.into());
        assert_eq!(tab.resolved_style().background, Some(expected.into()));
    }

    #[gpui::test]
    fn tabs_report_positions_and_list_size(cx: &mut gpui::TestAppContext) {
        struct Probe;

        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                Tabs::new("group")
                    .a11y_synthetic_children(|builder| {
                        builder.parent_node().set_description("Choices")
                    })
                    .child(div().child(Tab::new("last").set_position(3, 3)))
            }
        }

        let (_, cx) = cx.add_window_view(|_, _| Probe);
        cx.simulate_accessibility_activation();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let json = cx
            .update(|window, _| window.debug_a11y_tree_json())
            .unwrap();
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let nodes = tree["nodes"].as_object().unwrap();
        let group = nodes
            .values()
            .find(|node| node["aria"]["role"] == "TabList")
            .unwrap();
        assert_eq!(group["aria"]["description"], "Choices");
        assert_eq!(group["aria"]["size_of_set"], 3);
        let item = &nodes[group["children"][0].as_str().unwrap()]["aria"];
        assert_eq!(item["role"], "Tab");
        assert_eq!(item["position_in_set"], 2);
        assert!(item["size_of_set"].is_null());
    }

    mod keyboard {
        use super::*;
        use gpui::{FocusHandle, TestAppContext};

        /// Four tabs, the third disabled, between two plain focus stops.
        struct KeyHarness {
            axis: Axis,
            tab_stop: bool,
            selected: usize,
            activated: Rc<RefCell<Vec<usize>>>,
            before: FocusHandle,
            after: FocusHandle,
        }

        impl Render for KeyHarness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let tabs = (0..4).map(|ix| {
                    let activated = self.activated.clone();
                    let entity = cx.entity();
                    Tab::new(("tab", ix))
                        .size(px(20.))
                        .selected(self.selected == ix)
                        .disabled(ix == 2)
                        .on_click(move |_, _, cx| {
                            activated.borrow_mut().push(ix);
                            entity.update(cx, |this, cx| {
                                this.selected = ix;
                                cx.notify();
                            });
                        })
                });
                div()
                    .child(div().id("before").size(px(10.)).track_focus(&self.before))
                    .child(
                        Tabs::new("tabs")
                            .axis(self.axis)
                            .tab_stop(self.tab_stop)
                            .children(tabs),
                    )
                    .child(div().id("after").size(px(10.)).track_focus(&self.after))
            }
        }

        struct Fixture<'a> {
            cx: &'a mut VisualTestContext,
            activated: Rc<RefCell<Vec<usize>>>,
            after: FocusHandle,
        }

        impl Fixture<'_> {
            /// A full key press: GPUI activates a focused element on release.
            fn press(&mut self, key: &'static str) {
                self.cx.simulate_keystrokes(key);
                self.cx.simulate_event(gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse(key).unwrap(),
                });
            }

            /// Activate whichever tab has focus and report its index.
            fn focused_tab(&mut self) -> Option<usize> {
                self.activated.borrow_mut().clear();
                self.press("enter");
                self.activated.borrow().last().copied()
            }
        }

        fn fixture(cx: &mut TestAppContext, axis: Axis, selected: usize) -> Fixture<'_> {
            fixture_with_tab_stop(cx, axis, selected, true)
        }

        fn fixture_with_tab_stop(
            cx: &mut TestAppContext,
            axis: Axis,
            selected: usize,
            tab_stop: bool,
        ) -> Fixture<'_> {
            let activated: Rc<RefCell<Vec<usize>>> = Rc::default();
            let (view, cx) = cx.add_window_view({
                let activated = activated.clone();
                move |window, cx| {
                    let before = cx.focus_handle().tab_stop(true);
                    before.focus(window, cx);
                    KeyHarness {
                        axis,
                        tab_stop,
                        selected,
                        activated,
                        before,
                        after: cx.focus_handle().tab_stop(true),
                    }
                }
            });
            let after = view.read_with(cx, |this, _| this.after.clone());
            // The first frame chooses the roving tab stop and schedules a next-frame refresh.
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            // Enter the list from the stop before it. `Tab` itself is bound by
            // the window root; moving to the next tab stop is what it does.
            cx.update(|window, cx| window.focus_next(cx));
            Fixture {
                cx,
                activated,
                after,
            }
        }

        #[gpui::test]
        fn tab_enters_on_the_selected_tab_and_leaves_with_one_press(cx: &mut TestAppContext) {
            let mut f = fixture(cx, Axis::Horizontal, 1);
            assert_eq!(f.focused_tab(), Some(1));

            // Moving inside the list keeps it a single stop.
            f.cx.simulate_keystrokes("right");
            f.cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.focus_next(cx);
            });
            f.cx.update(|window, _| assert!(f.after.is_focused(window)));
        }

        #[gpui::test]
        fn tab_skips_a_list_that_is_not_a_tab_stop(cx: &mut TestAppContext) {
            let mut f = fixture_with_tab_stop(cx, Axis::Horizontal, 1, false);
            f.cx.update(|window, _| assert!(f.after.is_focused(window)));
            assert_eq!(f.focused_tab(), None);
        }

        #[gpui::test]
        fn without_a_selection_the_first_enabled_tab_is_the_stop(cx: &mut TestAppContext) {
            let mut f = fixture(cx, Axis::Horizontal, usize::MAX);
            assert_eq!(f.focused_tab(), Some(0));
        }

        #[gpui::test]
        fn arrows_move_focus_skip_disabled_tabs_and_wrap(cx: &mut TestAppContext) {
            let mut f = fixture(cx, Axis::Horizontal, 0);

            // Moving focus alone never activates a tab.
            f.cx.simulate_keystrokes("right");
            assert!(f.activated.borrow().is_empty());
            assert_eq!(f.focused_tab(), Some(1));

            f.cx.simulate_keystrokes("right");
            assert_eq!(f.focused_tab(), Some(3), "the disabled tab is skipped");
            f.cx.simulate_keystrokes("right");
            assert_eq!(f.focused_tab(), Some(0), "wraps past the last tab");
            f.cx.simulate_keystrokes("left");
            assert_eq!(f.focused_tab(), Some(3), "wraps before the first tab");
            f.cx.simulate_keystrokes("left");
            assert_eq!(f.focused_tab(), Some(1), "skips the disabled tab back");

            // A horizontal list ignores the vertical arrows.
            f.cx.simulate_keystrokes("down");
            assert_eq!(f.focused_tab(), Some(1));
        }

        #[gpui::test]
        fn home_and_end_reach_the_outer_enabled_tabs(cx: &mut TestAppContext) {
            let mut f = fixture(cx, Axis::Horizontal, 1);
            f.cx.simulate_keystrokes("end");
            assert_eq!(f.focused_tab(), Some(3));
            f.cx.simulate_keystrokes("home");
            assert_eq!(f.focused_tab(), Some(0));
        }

        #[gpui::test]
        fn space_activates_and_focus_survives_the_selection_rerender(cx: &mut TestAppContext) {
            let mut f = fixture(cx, Axis::Horizontal, 0);
            f.cx.simulate_keystrokes("right");
            f.press("space");
            assert_eq!(*f.activated.borrow(), vec![1]);

            // The click handler selected tab 1 and rerendered the list; focus
            // stays put and keeps roving from there.
            f.cx.run_until_parked();
            f.cx.simulate_keystrokes("right");
            assert_eq!(f.focused_tab(), Some(3));
        }

        #[gpui::test]
        fn a_vertical_list_roves_with_up_and_down(cx: &mut TestAppContext) {
            let mut f = fixture(cx, Axis::Vertical, 0);
            f.cx.simulate_keystrokes("right");
            assert_eq!(f.focused_tab(), Some(0), "Left/Right do not move a column");
            f.cx.simulate_keystrokes("down");
            assert_eq!(f.focused_tab(), Some(1));
            f.cx.simulate_keystrokes("up up");
            assert_eq!(f.focused_tab(), Some(3));
        }

        #[gpui::test]
        fn horizontal_arrows_follow_the_global_rtl_direction(cx: &mut TestAppContext) {
            let mut f = fixture(cx, Axis::Horizontal, 0);
            f.cx.update(|_, cx| crate::LayoutDirection::Rtl.set_global(cx));
            f.cx.simulate_keystrokes("left");
            assert_eq!(f.focused_tab(), Some(1), "the next tab sits to the left");
            f.cx.simulate_keystrokes("right");
            assert_eq!(f.focused_tab(), Some(0));
        }

        #[gpui::test]
        fn first_frame_schedules_a_refresh_to_install_the_tab_stop(cx: &mut TestAppContext) {
            let activated: Rc<RefCell<Vec<usize>>> = Rc::default();
            let (view, cx) = cx.add_window_view({
                let activated = activated.clone();
                move |window, cx| {
                    let before = cx.focus_handle().tab_stop(true);
                    before.focus(window, cx);
                    KeyHarness {
                        axis: Axis::Horizontal,
                        tab_stop: true,
                        selected: 1,
                        activated,
                        before,
                        after: cx.focus_handle().tab_stop(true),
                    }
                }
            });
            let after = view.read_with(cx, |this, _| this.after.clone());

            cx.run_until_parked();
            let scheduled = cx.update(|window, cx| window.simulate_next_frame(cx));
            assert!(
                scheduled > 0,
                "prepaint must schedule a follow-up frame when the tab stop changes"
            );
            cx.run_until_parked();
            assert_eq!(
                cx.update(|window, cx| window.simulate_next_frame(cx)),
                0,
                "once installed, the tab list stops requesting frames"
            );

            cx.update(|window, cx| {
                window.focus_next(cx);
                assert!(
                    !after.is_focused(window),
                    "Tab enters the tab list instead of skipping it"
                );
            });
            cx.simulate_keystrokes("enter");
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            });
            assert_eq!(
                *activated.borrow(),
                vec![1],
                "Tab landed on the selected tab"
            );
            cx.update(|window, cx| {
                window.focus_next(cx);
                assert!(after.is_focused(window));
            });
        }

        struct CallbackHarness {
            selected: usize,
            reversed: bool,
            set_positions: bool,
            focused: Rc<RefCell<Vec<usize>>>,
            activated: Rc<RefCell<Vec<usize>>>,
            parent_right_clicks: Rc<Cell<usize>>,
            before: FocusHandle,
        }

        impl Render for CallbackHarness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let mut order: Vec<usize> = (0..4).collect();
                if self.reversed {
                    order.reverse();
                }
                let set_positions = self.set_positions;
                let tabs = order.into_iter().map(|ix| {
                    Tab::new(("cb-tab", ix))
                        .debug_selector(move || format!("cb-tab-{ix}"))
                        .size(px(20.))
                        .selected(self.selected == ix)
                        .disabled(ix == 2)
                        .when(set_positions, |tab| tab.set_position(ix + 1, 4))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected = ix;
                            this.activated.borrow_mut().push(ix);
                            cx.notify();
                        }))
                });
                let focused = self.focused.clone();
                let parent_right_clicks = self.parent_right_clicks.clone();
                div()
                    .child(div().id("before").size(px(10.)).track_focus(&self.before))
                    .child(
                        div()
                            .id("cb-parent")
                            .on_mouse_down(MouseButton::Right, move |_, _, _| {
                                parent_right_clicks.set(parent_right_clicks.get() + 1);
                            })
                            .child(
                                Tabs::new("cb-tabs")
                                    .axis(Axis::Horizontal)
                                    .on_focus_tab(move |ix, _, _| focused.borrow_mut().push(ix))
                                    .children(tabs),
                            ),
                    )
            }
        }

        struct CallbackFixture<'a> {
            vcx: &'a mut VisualTestContext,
            focused: Rc<RefCell<Vec<usize>>>,
            activated: Rc<RefCell<Vec<usize>>>,
            parent_right_clicks: Rc<Cell<usize>>,
            before: FocusHandle,
        }

        fn open_callback_harness(
            cx: &mut TestAppContext,
            selected: usize,
            reversed: bool,
            set_positions: bool,
        ) -> CallbackFixture<'_> {
            let focused: Rc<RefCell<Vec<usize>>> = Rc::default();
            let activated: Rc<RefCell<Vec<usize>>> = Rc::default();
            let parent_right_clicks = Rc::new(Cell::new(0));
            let (view, vcx) = cx.add_window_view({
                let focused = focused.clone();
                let activated = activated.clone();
                let parent_right_clicks = parent_right_clicks.clone();
                move |window, cx| {
                    let before = cx.focus_handle().tab_stop(true);
                    before.focus(window, cx);
                    CallbackHarness {
                        selected,
                        reversed,
                        set_positions,
                        focused,
                        activated,
                        parent_right_clicks,
                        before,
                    }
                }
            });
            let before = view.read_with(vcx, |this, _| this.before.clone());
            vcx.update(|window, cx| window.draw(cx).clear(cx));
            vcx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            CallbackFixture {
                vcx,
                focused,
                activated,
                parent_right_clicks,
                before,
            }
        }

        #[gpui::test]
        fn on_focus_tab_reports_tab_entry_keyboard_moves_and_ignores_no_ops(
            cx: &mut TestAppContext,
        ) {
            let f = open_callback_harness(cx, 0, false, false);
            assert!(f.focused.borrow().is_empty());

            // Entering the list via Tab reports the landed tab once drawn.
            f.vcx.update(|window, cx| window.focus_next(cx));
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(*f.focused.borrow(), vec![0]);

            // Redrawing with focus unchanged does not re-fire.
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(*f.focused.borrow(), vec![0]);

            f.vcx.simulate_keystrokes("right");
            f.vcx.simulate_keystrokes("right");
            f.vcx.simulate_keystrokes("right");
            f.vcx.simulate_keystrokes("left");
            f.vcx.simulate_keystrokes("home");
            // Already on the first enabled tab: must not re-fire.
            f.vcx.simulate_keystrokes("home");
            f.vcx.simulate_keystrokes("end");
            // Already on the last enabled tab: must not re-fire.
            f.vcx.simulate_keystrokes("end");
            assert_eq!(*f.focused.borrow(), vec![0, 1, 3, 0, 3, 0, 3]);

            // Tab -> draw (queues deferred 0) -> immediate Right before flush:
            // synchronous move updates `last_focused` to tab 1 so the stale
            // deferred 0 is skipped and never overwrites 1.
            let f = open_callback_harness(cx, 0, false, false);
            f.vcx.update(|window, cx| {
                window.focus_next(cx);
                window.draw(cx).clear(cx);
                window.dispatch_keystroke(gpui::Keystroke::parse("right").unwrap(), cx);
            });
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            f.vcx.run_until_parked();
            assert_eq!(*f.focused.borrow(), vec![1]);
        }

        #[gpui::test]
        fn on_focus_tab_ignores_pointer_presses_and_lets_right_click_bubble(
            cx: &mut TestAppContext,
        ) {
            let f = open_callback_harness(cx, 0, false, true);
            f.vcx.simulate_accessibility_activation();
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));

            // Right-clicking an unfocused enabled tab does NOT steal focus or
            // fire `on_focus_tab`, and still bubbles to parents.
            let tab1 = f.vcx.debug_bounds("cb-tab-1").unwrap().center();
            f.vcx
                .simulate_mouse_down(tab1, MouseButton::Right, Modifiers::default());
            f.vcx
                .simulate_mouse_up(tab1, MouseButton::Right, Modifiers::default());
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(f.parent_right_clicks.get(), 1);
            assert!(f.focused.borrow().is_empty());
            f.vcx
                .update(|window, _| assert!(f.before.is_focused(window)));

            // Left-clicking an unfocused tab focuses and activates it without
            // firing `on_focus_tab`.
            let tab3 = f.vcx.debug_bounds("cb-tab-3").unwrap().center();
            f.vcx.simulate_click(tab3, Modifiers::default());
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(*f.activated.borrow(), vec![3]);
            assert!(f.focused.borrow().is_empty());

            // Blurring out of the tab list clears `last_focused`, so Tab-reentering
            // the same tab (`3`) fires `on_focus_tab` with `[3]`.
            f.vcx.update(|window, cx| {
                f.before.focus(window, cx);
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            f.vcx.update(|window, cx| window.focus_next(cx));
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(*f.focused.borrow(), vec![3]);
            f.focused.borrow_mut().clear();

            // AccessKit Action::Focus on another tab DOES fire `on_focus_tab`
            // with its logical index.
            let tree = f
                .vcx
                .update(|window, _| window.a11y_tree_snapshot())
                .expect("a11y tree snapshot");
            let tab1_node = tree
                .nodes
                .iter()
                .find(|node| node.role == Role::Tab && node.position_in_set == Some(1))
                .expect("tab 1 a11y node")
                .id;
            f.vcx.update(|window, cx| {
                window.simulate_a11y_action(tab1_node, gpui::AccessibleAction::Focus, None, cx);
            });
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(*f.focused.borrow(), vec![1]);
        }

        #[gpui::test]
        fn set_position_orders_reversed_children_in_rtl(cx: &mut TestAppContext) {
            cx.update(|cx| crate::LayoutDirection::Rtl.set_global(cx));
            // Without any selection (`usize::MAX`), fallback tab-stop selection
            // must pick logical tab 0 even though DOM order is [3, 2, 1, 0].
            let f = open_callback_harness(cx, usize::MAX, true, true);
            f.vcx.update(|window, cx| window.focus_next(cx));
            f.vcx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(*f.focused.borrow(), vec![0]);

            f.vcx.simulate_keystrokes("enter");
            f.vcx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            });
            assert_eq!(*f.activated.borrow(), vec![0]);

            // In RTL, Left moves to the next logical tab; disabled tab 2 is skipped.
            f.vcx.simulate_keystrokes("left");
            f.vcx.simulate_keystrokes("left");
            // Already on last logical enabled tab (3): End is a no-op.
            f.vcx.simulate_keystrokes("end");
            // Home returns to logical tab 0; Right wraps back to logical tab 3.
            f.vcx.simulate_keystrokes("home");
            f.vcx.simulate_keystrokes("right");
            assert_eq!(*f.focused.borrow(), vec![0, 1, 3, 0, 3]);

            f.activated.borrow_mut().clear();
            f.vcx.simulate_keystrokes("enter");
            f.vcx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            });
            assert_eq!(*f.activated.borrow(), vec![3]);
        }
    }

    #[test]
    fn tabs_expose_tab_list_role_and_orientation() {
        for (axis, orientation) in [
            (Axis::Horizontal, accesskit::Orientation::Horizontal),
            (Axis::Vertical, accesskit::Orientation::Vertical),
        ] {
            let list = tab_list(div().id("tabs"), axis);
            let mut node = accesskit::Node::new(Role::TabList);
            list.write_a11y_info(&mut node);
            assert_eq!(list.a11y_role(), Some(Role::TabList));
            assert_eq!(node.orientation(), Some(orientation));
        }
    }
}
