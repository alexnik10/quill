use crate::{ActiveTheme, Disableable, StyledExt, h_flex};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, accesskit::Toggled, prelude::FluentBuilder as _,
};
use gpui_base::{A11yDisabledExt as _, LogicalStyledExt as _, TestSupportExt as _};
use smallvec::SmallVec;

/// QUILL: how much of the text's color a ripple on a row has.
const ROW_RIPPLE: f32 = 0.11;

#[derive(IntoElement)]
pub(crate) struct MenuItemElement {
    id: ElementId,
    /// `None` leaves the row out of the accessibility tree.
    role: Option<Role>,
    aria_label: Option<SharedString>,
    keyshortcuts: Option<SharedString>,
    /// The item's 1-based position among its menu's items.
    position: Option<usize>,
    has_popup: Option<gpui::accesskit::HasPopup>,
    expanded: Option<bool>,
    style: StyleRefinement,
    disabled: bool,
    danger: bool,
    selected: bool,
    checked: Option<bool>,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    on_hover: Option<Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
    on_mouse_move: Option<Box<dyn Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static>>,
    /// Whether the pointer over the item lights it. Off while the menu's
    /// pointer heads for an open submenu across this item (`SubmenuAim`).
    lit_by_pointer: bool,
    children: SmallVec<[AnyElement; 2]>,
}

impl MenuItemElement {
    /// Create a new MenuItem with the given ID.
    pub(crate) fn new(id: impl Into<ElementId>) -> Self {
        let id: ElementId = id.into();
        Self {
            id,
            role: Some(Role::MenuItem),
            aria_label: None,
            keyshortcuts: None,
            position: None,
            has_popup: None,
            expanded: None,
            style: StyleRefinement::default(),
            disabled: false,
            danger: false,
            selected: false,
            checked: None,
            on_click: None,
            on_hover: None,
            on_mouse_move: None,
            lit_by_pointer: true,
            children: SmallVec::new(),
        }
    }

    /// Set ListItem as the selected item style.
    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Style the item as a destructive action using danger colors on hover and selection.
    pub(crate) fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    /// Set whether the menu item is checked, for assistive technology, or
    /// `None` for an item that is not an option. The check mark itself is
    /// drawn by the menu.
    pub(crate) fn checked(mut self, checked: Option<bool>) -> Self {
        self.checked = checked;
        self
    }

    /// Set the accessible label for the menu item.
    pub(crate) fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Set the keyboard shortcut exposed to assistive technology for this item.
    pub(crate) fn aria_keyshortcuts(mut self, keyshortcuts: impl Into<SharedString>) -> Self {
        self.keyshortcuts = Some(keyshortcuts.into());
        self
    }

    /// Set the popup type controlled by this menu item (e.g. a submenu).
    pub(crate) fn aria_has_popup(mut self, has_popup: gpui::accesskit::HasPopup) -> Self {
        self.has_popup = Some(has_popup);
        self
    }

    /// Set the expanded state exposed to assistive technology for this item (e.g. a submenu).
    pub(crate) fn aria_expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Leave the row out of the accessibility tree, as for a separator, which
    /// only draws a line.
    pub(crate) fn presentational(mut self) -> Self {
        self.role = None;
        self
    }

    /// Set the item's 1-based position among its menu's items.
    pub(crate) fn position_in_set(mut self, position: usize) -> Self {
        self.position = Some(position);
        self
    }

    /// Set the disabled state of the MenuItem.
    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set a handler for when the MenuItem is clicked.
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Set a handler for when the mouse enters the MenuItem.
    #[allow(unused)]
    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Box::new(handler));
        self
    }
}

impl MenuItemElement {
    /// Set a handler for each pointer move over the MenuItem.
    pub(crate) fn on_mouse_move(
        mut self,
        handler: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_move = Some(Box::new(handler));
        self
    }

    /// Whether the pointer over the item lights it (on by default).
    pub(crate) fn lit_by_pointer(mut self, lit: bool) -> Self {
        self.lit_by_pointer = lit;
        self
    }
}

impl Disableable for MenuItemElement {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for MenuItemElement {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuItemElement {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for MenuItemElement {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let role = match (self.role, self.checked) {
            (Some(Role::MenuItem), Some(_)) => Some(Role::MenuItemCheckBox),
            (role, _) => role,
        };

        h_flex()
            .flex_row_dir(cx)
            .id(self.id)
            .test_support()
            .when_some(role, |this, role| this.role(role))
            .when(self.selected && role.is_some(), |this| {
                this.aria_active_descendant()
            })
            .when_some(self.aria_label, |this, label| this.aria_label(label))
            .when_some(self.keyshortcuts, |this, shortcuts| {
                this.aria_keyshortcuts(shortcuts)
            })
            .when_some(self.position, |this, position| {
                this.aria_position_in_set(position)
            })
            .when_some(self.has_popup, |this, has_popup| {
                this.aria_has_popup(has_popup)
            })
            .when_some(self.expanded, |this, expanded| {
                this.aria_expanded(expanded)
            })
            .aria_selected(self.selected)
            .when_some(self.checked, |this, checked| {
                this.aria_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
            })
            .gap_x_1()
            .py_1()
            .px_2()
            .text_base()
            .text_color(cx.theme().foreground)
            .relative()
            .items_center()
            .justify_between()
            .refine_style(&self.style)
            .when_some(self.on_hover, |this, on_hover| {
                this.on_hover(move |hovered, window, cx| (on_hover)(hovered, window, cx))
            })
            .when_some(self.on_mouse_move, |this, on_mouse_move| {
                this.on_mouse_move(move |event, window, cx| (on_mouse_move)(event, window, cx))
            })
            .when(!self.disabled, |this| {
                // Not `group_hover` on the item's own group: GPUI styles an
                // element before registering its group, and that fallback keeps
                // the pointer's item lit after a key moves the highlight away.
                // QUILL (glass effects): the lit row is glass in a glass menu, in
                // upstream's danger colors for a destructive item.
                let danger = self.danger;
                // QUILL: a style may have the row show the press.
                let ripple = cx.theme().shape.press.ripple(
                    cx.theme().foreground.opacity(ROW_RIPPLE),
                );
                this.when_some(ripple, |this, ripple| this.press_ripple(ripple))
                    .when(danger, |this| this.text_color(cx.theme().danger))
                    .when(self.lit_by_pointer, |this| {
                        this.hover(|this| crate::popover_glass::highlight_item(this, danger, cx))
                    })
                    .when(self.selected, |this| {
                        crate::popover_glass::highlight_item(this, danger, cx)
                    })
                    .when_some(self.on_click, |this, on_click| {
                        this.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(on_click)
                    })
            })
            .when(self.disabled, |this| {
                this.text_color(cx.theme().muted_foreground)
            })
            .children(self.children)
            .a11y_disabled(self.disabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Element as _;

    #[gpui::test]
    fn aria_label_sets_accessible_name(_cx: &mut gpui::TestAppContext) {
        let item = MenuItemElement::new("open").aria_label("Open");

        assert_eq!(item.aria_label, Some("Open".into()));
    }

    struct Probe {
        nodes: std::rc::Rc<std::cell::RefCell<Vec<(bool, gpui::accesskit::Node)>>>,
    }

    impl gpui::Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let nodes = self.nodes.clone();
            gpui::canvas(
                move |_, window, cx| {
                    let mut nodes = nodes.borrow_mut();
                    nodes.clear();
                    for disabled in [false, true] {
                        let element = MenuItemElement::new("open")
                            .disabled(disabled)
                            .render(window, cx)
                            .into_element();
                        let mut node = gpui::accesskit::Node::new(Role::Unknown);
                        element.write_a11y_info(&mut node);
                        nodes.push((disabled, node));
                    }
                },
                |_, _, _, _| {},
            )
        }
    }

    #[gpui::test]
    fn a_disabled_item_marks_its_node_disabled(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| crate::init(cx));
        let nodes = std::rc::Rc::default();
        let (_, cx) = cx.add_window_view({
            let nodes = std::rc::Rc::clone(&nodes);
            move |_, _| Probe { nodes }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let nodes = nodes.borrow();
        assert_eq!(nodes.len(), 2);
        for (disabled, node) in nodes.iter() {
            assert_eq!(node.is_disabled(), *disabled, "disabled {disabled}");
        }
    }

    #[gpui::test]
    fn danger_item_sets_danger_flag(_cx: &mut gpui::TestAppContext) {
        let normal = MenuItemElement::new("open");
        let danger = MenuItemElement::new("delete").danger(true);

        assert!(!normal.danger);
        assert!(danger.danger);
    }
}
