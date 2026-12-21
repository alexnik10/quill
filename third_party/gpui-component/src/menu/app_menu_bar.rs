#[cfg(not(target_os = "macos"))]
use std::rc::Rc;

use crate::beyond_window::ExtendBeyondWindow as _;
use crate::{
    InteractiveElementExt as _, Selectable, Sizable,
    actions::{Cancel, SelectLeft, SelectRight},
    button::{Button, ButtonVariants},
    global_state::GlobalState,
    h_flex,
    menu::PopupMenu,
    root::WindowState,
    scroll::ScrollableMask,
};
use gpui::{
    App, AppContext as _, ClickEvent, Context, DismissEvent, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent,
    OwnedMenu, ParentElement, Pixels, Point, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, WindowId, actions, anchored,
    deferred, div, prelude::FluentBuilder, px,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _};

const CONTEXT: &str = "AppMenuBar";

actions!(
    app_menu_bar,
    [ExpandMenu, ExpandMenuLast, SelectFirst, SelectLast, TrapTab]
);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("down", ExpandMenu, Some(CONTEXT)),
        KeyBinding::new("enter", ExpandMenu, Some(CONTEXT)),
        KeyBinding::new("space", ExpandMenu, Some(CONTEXT)),
        KeyBinding::new("up", ExpandMenuLast, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
        KeyBinding::new("tab", TrapTab, Some(CONTEXT)),
        KeyBinding::new("shift-tab", TrapTab, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InitialPopupSelection {
    None,
    First,
    Last,
}

enum MenuBarStage {
    Inactive,
    Focused {
        index: usize,
        return_focus: Option<FocusHandle>,
        _focus_out: Subscription,
    },
    Expanded {
        index: usize,
        return_focus: Option<FocusHandle>,
        popup: Entity<PopupMenu>,
        last_pointer_position: Point<Pixels>,
        _popup_dismiss: Subscription,
        _popup_focus_out: Subscription,
    },
}

/// The application menu bar, for Windows and Linux.
pub struct AppMenuBar {
    menus: Vec<Entity<AppMenu>>,
    stage: MenuBarStage,
    scroll_handle: ScrollHandle,
    #[cfg(not(target_os = "macos"))]
    allow_activation: Option<Rc<dyn Fn(&Window, &App) -> bool>>,
    #[cfg(not(target_os = "macos"))]
    allow_hidden_activation: bool,
    #[cfg(not(target_os = "macos"))]
    _keystroke_subscription: Subscription,
    window_activation_sub: Option<(WindowId, Subscription)>,
}

impl AppMenuBar {
    /// Create a new app menu bar.
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            #[cfg(not(target_os = "macos"))]
            let keystroke_subscription =
                cx.observe_keystrokes(|this: &mut Self, event, window, cx| {
                if event.is_held
                    || event.action.is_some()
                    || event.keystroke.modifiers.modified()
                    || !matches!(event.keystroke.key.as_str(), "alt" | "f10")
                {
                    return;
                }
                if !this.any_menu_rendered(window, cx) {
                    let same_window = this
                        .window_activation_sub
                        .as_ref()
                        .is_some_and(|(id, _)| *id == window.window_handle().window_id());
                    if same_window && this.is_active() {
                        this.dismiss_and_restore_if_owned(window, cx);
                        return;
                    }
                    if !this.allow_hidden_activation || this.is_active() {
                        return;
                    }
                }

                match &this.stage {
                    MenuBarStage::Inactive => {
                        if this.menus.is_empty()
                            || gpui_base::active_focus_trap(window, cx).is_some()
                            || has_active_dialog_or_sheet(window, cx)
                            || event
                                .context_stack
                                .iter()
                                .any(|context| context.contains("PopupMenu"))
                            || !this
                                .allow_activation
                                .as_ref()
                                .is_none_or(|guard| guard(window, cx))
                        {
                            return;
                        }
                        this.focus_bar(0, window, cx);
                    }
                    MenuBarStage::Focused { .. } | MenuBarStage::Expanded { .. } => {
                        this.deactivate_and_restore(window, cx);
                    }
                }
            });

            let mut this = Self {
                menus: Vec::new(),
                stage: MenuBarStage::Inactive,
                scroll_handle: ScrollHandle::new(),
                #[cfg(not(target_os = "macos"))]
                allow_activation: None,
                #[cfg(not(target_os = "macos"))]
                allow_hidden_activation: false,
                #[cfg(not(target_os = "macos"))]
                _keystroke_subscription: keystroke_subscription,
                window_activation_sub: None,
            };
            this.rebuild_menus(cx);
            this
        })
    }

    /// Whether the menu bar is currently focused or has a menu expanded.
    pub fn is_active(&self) -> bool {
        !matches!(self.stage, MenuBarStage::Inactive)
    }

    /// Dismiss the menu bar and any open dropdown without changing focus.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if matches!(self.stage, MenuBarStage::Inactive) {
            return;
        }
        self.stage = MenuBarStage::Inactive;
        cx.notify();
    }

    /// Install an application guard controlling when `Alt`/`F10` may activate the bar.
    pub fn set_activation_guard(&mut self, guard: impl Fn(&Window, &App) -> bool + 'static) {
        #[cfg(not(target_os = "macos"))]
        {
            self.allow_activation = Some(Rc::new(guard));
        }
        #[cfg(target_os = "macos")]
        {
            let _ = guard;
        }
    }

    /// Allow `Alt`/`F10` to activate the bar even when it is not currently
    /// rendered, so the host app can temporarily reveal a hidden menu bar on
    /// activation. When enabled, [`Self::set_activation_guard`] must restrict
    /// activation to the owning window.
    pub fn set_allow_hidden_activation(&mut self, allow: bool) {
        #[cfg(not(target_os = "macos"))]
        {
            self.allow_hidden_activation = allow;
        }
        #[cfg(target_os = "macos")]
        {
            let _ = allow;
        }
    }

    /// Reload the menus from the app. The rebuilt menus have new focus
    /// handles, so an active bar steps down first: given its `window`, focus
    /// goes back to what had it before the bar took it. Without one (a bar
    /// not yet drawn in a window) the bar is simply reset.
    pub fn reload(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(window) = window {
            self.deactivate_and_restore(window, cx);
        }
        self.rebuild_menus(cx);
    }

    fn rebuild_menus(&mut self, cx: &mut Context<Self>) {
        let menu_bar = cx.entity();
        let menus: Vec<OwnedMenu> = GlobalState::global(cx)
            .app_menus()
            .iter()
            .cloned()
            .collect();
        self.menus = menus
            .iter()
            .enumerate()
            .map(|(ix, menu)| AppMenu::new(ix, menu, menu_bar.clone(), cx))
            .collect();
        self.stage = MenuBarStage::Inactive;
        cx.notify();
    }

    #[cfg(not(target_os = "macos"))]
    fn any_menu_rendered(&self, window: &Window, cx: &App) -> bool {
        self.menus
            .iter()
            .any(|menu| menu.read(cx).focus_handle.is_rendered(window))
    }

    fn is_focused_item(&self, ix: usize) -> bool {
        matches!(self.stage, MenuBarStage::Focused { index, .. } if index == ix)
    }

    fn expanded_popup_for(&self, ix: usize) -> Option<Entity<PopupMenu>> {
        match &self.stage {
            MenuBarStage::Expanded { index, popup, .. } if *index == ix => Some(popup.clone()),
            _ => None,
        }
    }

    fn is_bar_focus_handle(&self, handle: &FocusHandle, cx: &App) -> bool {
        self.menus
            .iter()
            .any(|menu| menu.read(cx).focus_handle == *handle)
    }

    fn capture_or_keep_return_focus(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        match &self.stage {
            MenuBarStage::Inactive => window
                .focused(cx)
                .filter(|handle| !self.is_bar_focus_handle(handle, cx)),
            MenuBarStage::Focused { return_focus, .. }
            | MenuBarStage::Expanded { return_focus, .. } => return_focus.clone(),
        }
    }

    fn focus_in_bar_or_popup(&self, window: &Window, cx: &App) -> bool {
        if self
            .menus
            .iter()
            .any(|menu| menu.read(cx).focus_handle.is_focused(window))
        {
            return true;
        }
        match &self.stage {
            MenuBarStage::Expanded { popup, .. } => {
                popup.read(cx).contains_focused_chain(window, cx)
            }
            _ => false,
        }
    }

    fn focus_bar(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_window_activation_sub(window, cx);
        let Some(menu) = self.menus.get(index) else {
            return;
        };
        let return_focus = self.capture_or_keep_return_focus(window, cx);
        let menu_focus = menu.read(cx).focus_handle.clone();
        let focus_out = cx.on_focus_out(&menu_focus, window, |this, _, window, cx| {
            if !window.is_window_active() {
                this.dismiss_and_restore_if_owned(window, cx);
            } else if !this.focus_in_bar_or_popup(window, cx) {
                this.dismiss(cx);
            }
        });
        self.stage = MenuBarStage::Focused {
            index,
            return_focus,
            _focus_out: focus_out,
        };
        menu_focus.focus(window, cx);
        self.scroll_handle.scroll_to_item(index);
        cx.notify();
    }

    fn expand(
        &mut self,
        index: usize,
        selection: InitialPopupSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu_entity) = self.menus.get(index).cloned() else {
            return;
        };
        let return_focus = self.capture_or_keep_return_focus(window, cx);
        let (name, items) =
            menu_entity.read_with(cx, |menu, _| (menu.name.clone(), menu.menu.items.clone()));

        let popup = PopupMenu::build(window, cx, |menu, window, cx| {
            menu.accessibility_label(name)
                .with_menu_items(items, window, cx)
                .in_menu_bar(cx)
        });
        popup.update(cx, |menu, cx| {
            // Like a context menu, a menu bar menu holds commands, and
            // its checks are toggles: keep the first command in view.
            menu.set_opens_on_checked_item(false);
            menu.set_action_context(return_focus.clone(), cx);
            match selection {
                InitialPopupSelection::None => {}
                InitialPopupSelection::First => menu.select_first_enabled(cx),
                InitialPopupSelection::Last => menu.select_last_enabled(cx),
            }
        });

        let popup_focus = popup.read(cx).focus_handle(cx);
        let popup_dismiss = cx.subscribe_in(&popup, window, Self::handle_popup_dismiss);
        let popup_focus_out = cx.on_focus_out(&popup_focus, window, |this, _, window, cx| {
            if !window.is_window_active() {
                this.dismiss_and_restore_if_owned(window, cx);
            } else if !this.focus_in_bar_or_popup(window, cx) {
                this.dismiss(cx);
            }
        });

        self.stage = MenuBarStage::Expanded {
            index,
            return_focus,
            popup,
            last_pointer_position: window.mouse_position(),
            _popup_dismiss: popup_dismiss,
            _popup_focus_out: popup_focus_out,
        };

        if !popup_focus.contains_focused(window, cx) {
            popup_focus.focus(window, cx);
        }
        self.scroll_handle.scroll_to_item(index);
        cx.notify();
    }

    fn restore_focus(
        return_focus: Option<FocusHandle>,
        was_in_bar_or_popup: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(handle) = return_focus.filter(|handle| handle.is_rendered(window)) {
            handle.focus(window, cx);
        } else if was_in_bar_or_popup {
            window.blur(cx);
        }
    }

    fn deactivate_and_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_in_bar_or_popup = self.focus_in_bar_or_popup(window, cx);
        let return_focus = match std::mem::replace(&mut self.stage, MenuBarStage::Inactive) {
            MenuBarStage::Inactive => return,
            MenuBarStage::Focused { return_focus, .. }
            | MenuBarStage::Expanded { return_focus, .. } => return_focus,
        };
        Self::restore_focus(return_focus, was_in_bar_or_popup, window, cx);
        cx.notify();
    }

    fn dismiss_and_restore_if_owned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_in_bar_or_popup = self.focus_in_bar_or_popup(window, cx);
        let focus_moved_away = (window.focused(cx).is_some() && !was_in_bar_or_popup)
            || has_active_dialog_or_sheet(window, cx);
        let return_focus = match std::mem::replace(&mut self.stage, MenuBarStage::Inactive) {
            MenuBarStage::Inactive => return,
            MenuBarStage::Focused { return_focus, .. }
            | MenuBarStage::Expanded { return_focus, .. } => return_focus,
        };
        if !focus_moved_away {
            Self::restore_focus(return_focus, was_in_bar_or_popup, window, cx);
        }
        cx.notify();
    }

    fn handle_popup_dismiss(
        &mut self,
        popup: &Entity<PopupMenu>,
        _: &DismissEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_current = matches!(
            &self.stage,
            MenuBarStage::Expanded { popup: active, .. } if active == popup
        );
        if !is_current {
            return;
        }

        self.dismiss_and_restore_if_owned(window, cx);
    }

    fn handle_menu_mouse_down(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        match &self.stage {
            MenuBarStage::Expanded { index, .. } if *index == ix => {
                self.deactivate_and_restore(window, cx);
            }
            MenuBarStage::Inactive
            | MenuBarStage::Focused { .. }
            | MenuBarStage::Expanded { .. } => {
                self.expand(ix, InitialPopupSelection::None, window, cx);
            }
        }
    }

    fn handle_menu_mouse_move(
        &mut self,
        ix: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let MenuBarStage::Expanded {
            index,
            last_pointer_position,
            ..
        } = &mut self.stage
        else {
            return;
        };
        if *last_pointer_position == position {
            return;
        }
        *last_pointer_position = position;
        if *index != ix {
            self.expand(ix, InitialPopupSelection::None, window, cx);
        }
    }

    fn prev_index(&self, index: usize) -> Option<usize> {
        let len = self.menus.len();
        if len == 0 {
            return None;
        }
        Some(if index == 0 { len - 1 } else { index - 1 })
    }

    fn next_index(&self, index: usize) -> Option<usize> {
        let len = self.menus.len();
        if len == 0 {
            return None;
        }
        Some(if index + 1 >= len { 0 } else { index + 1 })
    }

    fn on_move_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.step_horizontal(false, window, cx);
    }

    fn on_move_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.step_horizontal(true, window, cx);
    }

    /// `Left`/`Right`: the neighbouring menu on screen (mirrored in RTL),
    /// focused if the bar is, opened on its first item if a menu is.
    fn step_horizontal(&mut self, move_right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (index, expanded) = match &self.stage {
            MenuBarStage::Inactive => return cx.propagate(),
            MenuBarStage::Focused { index, .. } => (*index, false),
            MenuBarStage::Expanded { index, .. } => (*index, true),
        };
        let forward = move_right != LayoutDirection::global(cx).is_rtl();
        let target = if forward {
            self.next_index(index)
        } else {
            self.prev_index(index)
        };
        let Some(target) = target else {
            return;
        };
        if expanded {
            self.expand(target, InitialPopupSelection::First, window, cx);
        } else {
            self.focus_bar(target, window, cx);
        }
    }

    fn on_expand_menu(&mut self, _: &ExpandMenu, window: &mut Window, cx: &mut Context<Self>) {
        match &self.stage {
            MenuBarStage::Inactive => cx.propagate(),
            MenuBarStage::Focused { index, .. } => {
                let index = *index;
                self.expand(index, InitialPopupSelection::First, window, cx);
            }
            // Absorb Down/Enter/Space when already open so Space never leaks to global shortcuts.
            MenuBarStage::Expanded { .. } => {}
        }
    }

    fn on_expand_menu_last(
        &mut self,
        _: &ExpandMenuLast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &self.stage {
            MenuBarStage::Inactive => cx.propagate(),
            MenuBarStage::Focused { index, .. } => {
                let index = *index;
                self.expand(index, InitialPopupSelection::Last, window, cx);
            }
            MenuBarStage::Expanded { .. } => {}
        }
    }

    fn on_select_first(&mut self, _: &SelectFirst, window: &mut Window, cx: &mut Context<Self>) {
        match &self.stage {
            MenuBarStage::Inactive => cx.propagate(),
            MenuBarStage::Focused { .. } if !self.menus.is_empty() => {
                self.focus_bar(0, window, cx);
            }
            MenuBarStage::Focused { .. } | MenuBarStage::Expanded { .. } => {}
        }
    }

    fn on_select_last(&mut self, _: &SelectLast, window: &mut Window, cx: &mut Context<Self>) {
        match &self.stage {
            MenuBarStage::Inactive => cx.propagate(),
            MenuBarStage::Focused { .. } => {
                if let Some(last) = self.menus.len().checked_sub(1) {
                    self.focus_bar(last, window, cx);
                }
            }
            MenuBarStage::Expanded { .. } => {}
        }
    }

    fn on_trap_tab(&mut self, _: &TrapTab, _: &mut Window, cx: &mut Context<Self>) {
        if !self.is_active() {
            cx.propagate();
        }
    }

    fn on_cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        match &self.stage {
            MenuBarStage::Inactive => cx.propagate(),
            MenuBarStage::Focused { .. } => self.deactivate_and_restore(window, cx),
            MenuBarStage::Expanded { index, .. } => {
                let index = *index;
                self.focus_bar(index, window, cx);
            }
        }
    }
}

fn has_active_dialog_or_sheet(window: &Window, cx: &App) -> bool {
    WindowState::try_read(window, cx).is_some_and(|root| {
        root.active_sheet.is_some()
            || root.active_dialogs.iter().any(|dialog| !dialog.closing)
    })
}

impl AppMenuBar {
    /// Keep the window-deactivation subscription attached for the window this
    /// bar is active or rendered in. Installed on first activation as well as
    /// on render, so a hidden bar shown by `Alt`/`F10` dismisses on window
    /// deactivation before its first frame draws.
    fn ensure_window_activation_sub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_id = window.window_handle().window_id();
        if self
            .window_activation_sub
            .as_ref()
            .is_none_or(|(id, _)| *id != window_id)
        {
            let sub = cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.dismiss_and_restore_if_owned(window, cx);
                }
            });
            self.window_activation_sub = Some((window_id, sub));
        }
    }
}

impl Render for AppMenuBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_window_activation_sub(window, cx);

        let bar_focused = matches!(self.stage, MenuBarStage::Focused { .. });
        let bar_active = self.is_active();

        div()
            .relative()
            .size_full()
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .id("app-menu-bar")
                    .role(Role::MenuBar)
                    .when(!self.menus.is_empty(), |this| {
                        this.aria_size_of_set(self.menus.len())
                    })
                    .when(bar_focused, |this| {
                        this.on_mouse_down_out(cx.listener(|this, _, window, cx| {
                            this.deactivate_and_restore(window, cx);
                        }))
                    })
                    .when(bar_active, |this| {
                        this.key_context(CONTEXT)
                            .on_action(cx.listener(Self::on_move_left))
                            .on_action(cx.listener(Self::on_move_right))
                            .on_action(cx.listener(Self::on_expand_menu))
                            .on_action(cx.listener(Self::on_expand_menu_last))
                            .on_action(cx.listener(Self::on_select_first))
                            .on_action(cx.listener(Self::on_select_last))
                            .on_action(cx.listener(Self::on_trap_tab))
                            .on_action(cx.listener(Self::on_cancel))
                            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                                this.deactivate_and_restore(window, cx);
                            }))
                    })
                    .size_full()
                    .gap_x_1()
                    .overflow_x_scroll()
                    .lock_scroll_axis()
                    .track_scroll(&self.scroll_handle)
                    .children(self.menus.clone()),
            )
            .child(ScrollableMask::vertical_wheel(&self.scroll_handle))
    }
}

/// A menu in the menu bar.
pub(super) struct AppMenu {
    menu_bar: Entity<AppMenuBar>,
    ix: usize,
    name: SharedString,
    menu: OwnedMenu,
    focus_handle: FocusHandle,
}

impl AppMenu {
    pub(super) fn new(
        ix: usize,
        menu: &OwnedMenu,
        menu_bar: Entity<AppMenuBar>,
        cx: &mut App,
    ) -> Entity<Self> {
        let name = menu.name.clone();
        cx.new(|cx| Self {
            ix,
            menu_bar,
            name,
            menu: menu.clone(),
            focus_handle: cx.focus_handle().tab_stop(false),
        })
    }
}

impl Render for AppMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu_bar = self.menu_bar.clone();
        let ix = self.ix;
        let (is_bar_focused, expanded_popup) = {
            let bar = menu_bar.read(cx);
            (bar.is_focused_item(ix), bar.expanded_popup_for(ix))
        };
        let is_open = expanded_popup.is_some();

        div()
            .id(ix)
            .relative()
            .capture_any_mouse_down(window.listener_for(
                &menu_bar,
                move |bar, event: &MouseDownEvent, window, cx| {
                    if event.button == MouseButton::Left {
                        // Handle before deferred `PopupMenu::on_mouse_down_out` and `TitleBar` drag.
                        window.prevent_default();
                        cx.stop_propagation();
                        GlobalState::suppress_text_selection(cx);
                        bar.handle_menu_mouse_down(ix, window, cx);
                    } else {
                        // Prevent `Button::track_focus` from stealing focus on non-left clicks.
                        window.prevent_default();
                        if bar.is_active() {
                            bar.deactivate_and_restore(window, cx);
                        }
                    }
                },
            ))
            .child(
                Button::new("menu")
                    .small()
                    .py_0p5()
                    .compact()
                    .ghost()
                    .label(self.name.clone())
                    .track_focus(&self.focus_handle)
                    .tab_stop(false)
                    .role(Role::MenuItem)
                    .aria_has_popup(gpui::accesskit::HasPopup::Menu)
                    .aria_position_in_set(ix + 1)
                    .selected(is_bar_focused)
                    .open(is_open)
                    .on_click(window.listener_for(
                        &menu_bar,
                        move |bar, event: &ClickEvent, window, cx| {
                            if matches!(event, ClickEvent::Mouse(_)) {
                                return;
                            }
                            bar.handle_menu_mouse_down(ix, window, cx);
                        },
                    )),
            )
            .on_mouse_move(window.listener_for(
                &menu_bar,
                move |bar, event: &MouseMoveEvent, window, cx| {
                    bar.handle_menu_mouse_move(ix, event.position, window, cx);
                },
            ))
            .when_some(expanded_popup, |this, popup| {
                let anchor = gpui_base::logical_anchor(
                    gpui::Anchor::TopLeft,
                    LayoutDirection::global(cx),
                );
                this.child(
                    div()
                        .absolute()
                        .top_full()
                        .inset_s(px(0.), cx)
                        .child(
                            deferred(
                                anchored()
                                    .anchor(anchor)
                                    .snap_to_window_with_margin(px(8.))
                                    .child(div().size_full().occlude().top_1().child(popup)),
                            )
                            .extend_beyond_window(cx),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gpui::{Menu, MenuItem, TestAppContext};

    struct TestRoot {
        menu_bar: Entity<AppMenuBar>,
        first_focus: FocusHandle,
        second_focus: FocusHandle,
    }

    impl Render for TestRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(div().id("first").track_focus(&self.first_focus))
                .child(div().id("second").track_focus(&self.second_focus))
                .child(self.menu_bar.clone())
        }
    }

    impl AppMenuBar {
        fn return_focus_for_test(&self) -> Option<&FocusHandle> {
            match &self.stage {
                MenuBarStage::Inactive => None,
                MenuBarStage::Focused { return_focus, .. }
                | MenuBarStage::Expanded { return_focus, .. } => return_focus.as_ref(),
            }
        }
    }

    #[gpui::test]
    fn preserves_action_context_while_switching_menus(cx: &mut TestAppContext) {
        cx.update(crate::init);
        cx.update(|cx| {
            let build_menus = || {
                vec![
                    Menu::new("File").items([MenuItem::separator()]),
                    Menu::new("Edit").items([MenuItem::separator()]),
                ]
            };
            cx.set_menus(build_menus());
            GlobalState::global_mut(cx)
                .set_app_menus(build_menus().into_iter().map(Menu::owned).collect());
        });

        let (root, cx) = cx.add_window_view(|window, cx| {
            let first_focus = cx.focus_handle();
            let second_focus = cx.focus_handle();
            first_focus.focus(window, cx);

            let menu_bar = AppMenuBar::new(cx);
            crate::Root::new(
                TestRoot {
                    menu_bar,
                    first_focus,
                    second_focus,
                },
                window,
                cx,
            )
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let (menu_bar, first_focus, second_focus) = root.read_with(cx, |root, cx| {
            let view = root
                .view()
                .clone()
                .downcast::<TestRoot>()
                .expect("root view is TestRoot");
            view.read_with(cx, |view, _| {
                (
                    view.menu_bar.clone(),
                    view.first_focus.clone(),
                    view.second_focus.clone(),
                )
            })
        });

        menu_bar.update_in(cx, |menu_bar, window, cx| {
            menu_bar.focus_bar(0, window, cx);
            assert_eq!(menu_bar.return_focus_for_test(), Some(&first_focus));

            second_focus.focus(window, cx);
            menu_bar.expand(1, InitialPopupSelection::None, window, cx);
            assert_eq!(menu_bar.return_focus_for_test(), Some(&first_focus));

            menu_bar.deactivate_and_restore(window, cx);
            assert!(menu_bar.return_focus_for_test().is_none());
            assert_eq!(window.focused(cx).as_ref(), Some(&first_focus));

            second_focus.focus(window, cx);
            menu_bar.focus_bar(0, window, cx);
            assert_eq!(menu_bar.return_focus_for_test(), Some(&second_focus));
        });
    }
}

