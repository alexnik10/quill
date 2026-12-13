//! Reusable headless AccessKit snapshot query and action harness for UI
//! accessibility tests across S01–S19.
#![cfg(test)]
#![cfg(feature = "demo-capture")]
#![deny(clippy::indexing_slicing)]

use gpui_kit::accesskit::{ActionData, Live, NodeId};
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AccessibleAction, Role, VisualTestContext, Window,
};

/// Wrapper around [`A11yTreeSnapshot`] with ergonomic query and assertion helpers.
#[derive(Debug, Clone)]
pub(in crate::ui) struct A11yTree(pub(in crate::ui) A11yTreeSnapshot);

/// Force AccessKit tree construction for the next frame, draw one frame, and
/// return the resulting [`A11yTree`].
pub(in crate::ui) fn snapshot(vcx: &mut VisualTestContext) -> A11yTree {
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        read_snapshot(window)
    })
}

/// Read the last drawn frame's accessibility snapshot from `window`.
pub(in crate::ui) fn read_snapshot(window: &Window) -> A11yTree {
    A11yTree(
        window
            .a11y_tree_snapshot()
            .expect("window must have a built a11y tree snapshot"),
    )
}

/// Dispatch an assistive-technology [`AccessibleAction`] onto `node` and pump
/// pending effects on `vcx`.
pub(in crate::ui) fn simulate_action(
    vcx: &mut VisualTestContext,
    node: NodeId,
    action: AccessibleAction,
    data: Option<ActionData>,
) {
    vcx.update(|window, cx| {
        window.simulate_a11y_action(node, action, data, cx);
    });
    vcx.run_until_parked();
}

fn is_interactive_role(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::Switch
            | Role::RadioButton
            | Role::Tab
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Slider
            | Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::PasswordInput
            | Role::ComboBox
            | Role::ListBox
            | Role::ListBoxOption
            | Role::Link
            | Role::SpinButton
            | Role::TreeItem
    )
}

#[allow(dead_code)]
impl A11yTree {
    /// Look up a node by its AccessKit [`NodeId`].
    pub(in crate::ui) fn node(&self, id: NodeId) -> Option<&A11yNodeSnapshot> {
        self.0.nodes.iter().find(|node| node.id == id)
    }

    /// Return the currently focused AccessKit node, if any.
    pub(in crate::ui) fn focused_node(&self) -> Option<&A11yNodeSnapshot> {
        let focus = self.0.focus?;
        self.node(focus)
    }

    /// Return all nodes with the exact `role`.
    pub(in crate::ui) fn by_role(&self, role: Role) -> Vec<&A11yNodeSnapshot> {
        self.0
            .nodes
            .iter()
            .filter(|node| node.role == role)
            .collect()
    }

    /// Return all nodes whose accessible `label` equals `label`.
    pub(in crate::ui) fn by_label(&self, label: &str) -> Vec<&A11yNodeSnapshot> {
        self.0
            .nodes
            .iter()
            .filter(|node| node.label.as_deref() == Some(label))
            .collect()
    }

    /// Return all nodes whose accessible `label` contains `needle`.
    pub(in crate::ui) fn by_label_contains(&self, needle: &str) -> Vec<&A11yNodeSnapshot> {
        self.0
            .nodes
            .iter()
            .filter(|node| node.label.as_deref().is_some_and(|l| l.contains(needle)))
            .collect()
    }

    /// Return all nodes tagged with `tag` via `InteractiveElement::a11y_tag`.
    pub(in crate::ui) fn by_tag(&self, tag: &str) -> Vec<&A11yNodeSnapshot> {
        self.0
            .nodes
            .iter()
            .filter(|node| node.tag.as_deref() == Some(tag))
            .collect()
    }

    /// Return the first node matching `author_id` (`accessibility_id`).
    pub(in crate::ui) fn by_author_id(&self, author_id: &str) -> Option<&A11yNodeSnapshot> {
        self.0
            .nodes
            .iter()
            .find(|node| node.author_id.as_deref() == Some(author_id))
    }

    /// Return all nodes marked with live-region politeness `politeness`.
    pub(in crate::ui) fn live_nodes(&self, politeness: Live) -> Vec<&A11yNodeSnapshot> {
        self.0
            .nodes
            .iter()
            .filter(|node| node.live == Some(politeness))
            .collect()
    }

    /// Return all non-hidden interactive nodes lacking a non-empty accessible name.
    pub(in crate::ui) fn unnamed_interactive_nodes(&self) -> Vec<&A11yNodeSnapshot> {
        self.0
            .nodes
            .iter()
            .filter(|node| {
                !node.hidden
                    && is_interactive_role(node.role)
                    && node.label.as_deref().is_none_or(|l| l.trim().is_empty())
            })
            .collect()
    }

    /// Panic with diagnostic details if any visible interactive node lacks a name.
    pub(in crate::ui) fn assert_no_unnamed_interactive(&self) {
        let unnamed = self.unnamed_interactive_nodes();
        assert!(
            unnamed.is_empty(),
            "expected every interactive node to have a non-empty accessible label, found {}: {:#?}",
            unnamed.len(),
            unnamed
        );
    }

    /// Assert that a modal `Dialog` or `AlertDialog` with `expected_label` exists
    /// and return its snapshot.
    pub(in crate::ui) fn assert_modal_dialog(&self, expected_label: &str) -> &A11yNodeSnapshot {
        self.0
            .nodes
            .iter()
            .find(|node| {
                matches!(node.role, Role::Dialog | Role::AlertDialog)
                    && node.modal
                    && node.label.as_deref() == Some(expected_label)
            })
            .unwrap_or_else(|| {
                let dialogs: Vec<_> = self
                    .0
                    .nodes
                    .iter()
                    .filter(|n| matches!(n.role, Role::Dialog | Role::AlertDialog))
                    .collect();
                panic!(
                    "expected modal dialog labeled {expected_label:?}, found dialogs: {dialogs:#?}"
                )
            })
    }
}
