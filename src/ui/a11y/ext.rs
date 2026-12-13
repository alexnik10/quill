//! Fluent accessibility builders for Quill `StatefulInteractiveElement` nodes.
#![deny(clippy::indexing_slicing)]

use gpui_kit::accesskit::{Invalid, Live, Toggled};
use gpui_kit::{Role, SharedString, StatefulInteractiveElement};

/// Fluent accessibility builders for Quill `StatefulInteractiveElement` nodes.
///
/// # Precondition for `a11y_synthetic_children`-backed setters
///
/// Methods that mutate the AccessKit node via `a11y_synthetic_children`
/// ([`Self::a11y_live`], [`Self::a11y_modal`], [`Self::a11y_disabled`],
/// [`Self::a11y_busy`], [`Self::a11y_invalid`], [`Self::a11y_read_only`],
/// [`Self::a11y_role_description`]) take effect **only when the element has
/// both an `.id(...)` and a non-`GenericContainer` `.role(...)`**
/// (`third_party/gpui-pre/src/element.rs:451, 506–530`). Calling them on an
/// element without `.role(...)` is a silent no-op.
///
/// # Import rule for [`Self::a11y_disabled`]
///
/// `gpui_kit::*` does NOT re-export `gpui_base::A11yDisabledExt`. Do not
/// glob-import `gpui_base::*` or import `gpui_base::A11yDisabledExt` in a
/// module that also imports `A11yExt`, or `.a11y_disabled(...)` will be
/// ambiguous (`E0034`).
#[allow(dead_code)]
pub(in crate::ui) trait A11yExt: StatefulInteractiveElement + Sized {
    /// Mark this node as an AccessKit live region (`Live::Polite` / `Live::Assertive`).
    /// Requires `.role(...)` on the same element.
    fn a11y_live(self, live: Live) -> Self;

    /// Mark this dialog node as modal (`node.set_modal()`).
    /// Requires `.role(Role::Dialog)` or `.role(Role::AlertDialog)` on the same element.
    fn a11y_modal(self) -> Self;

    /// Mark this node disabled when `disabled` is true (`node.set_disabled()`).
    /// Requires `.role(...)` on the same element.
    fn a11y_disabled(self, disabled: bool) -> Self;

    /// Mark this node/region busy when `busy` is true (`node.set_busy()`).
    /// Requires `.role(...)` on the same element.
    fn a11y_busy(self, busy: bool) -> Self;

    /// Mark this input/control invalid when `invalid` is true (`node.set_invalid(Invalid::True)`).
    /// Requires `.role(...)` on the same element.
    fn a11y_invalid(self, invalid: bool) -> Self;

    /// Mark this text/control read-only when `read_only` is true (`node.set_read_only()`).
    /// Requires `.role(...)` on the same element.
    fn a11y_read_only(self, read_only: bool) -> Self;

    /// Set a localized custom role description (`aria-roledescription`).
    /// Requires `.role(...)` on the same element.
    fn a11y_role_description(self, description: impl Into<SharedString>) -> Self;

    /// Set `Role::Heading` with 1-based ARIA heading level (`1..=6`, clamped defensively).
    fn a11y_heading(self, level: usize) -> Self;

    /// Set a landmark role (`Navigation`, `Search`, `Region`, `Main`, `Complementary`, etc.)
    /// with its localized accessible name.
    fn a11y_landmark(self, role: Role, label: impl Into<SharedString>) -> Self;

    /// Set `Role::Button`, localized label, and `aria_toggled(True/False)` for custom toggles.
    fn a11y_toggle(self, label: impl Into<SharedString>, pressed: bool) -> Self;
}

impl<E: StatefulInteractiveElement + Sized> A11yExt for E {
    fn a11y_live(self, live: Live) -> Self {
        self.a11y_synthetic_children(move |builder| {
            builder.parent_node().set_live(live);
        })
    }

    fn a11y_modal(self) -> Self {
        self.a11y_synthetic_children(|builder| {
            builder.parent_node().set_modal();
        })
    }

    fn a11y_disabled(self, disabled: bool) -> Self {
        if !disabled {
            return self;
        }
        self.a11y_synthetic_children(|builder| {
            builder.parent_node().set_disabled();
        })
    }

    fn a11y_busy(self, busy: bool) -> Self {
        if !busy {
            return self;
        }
        self.a11y_synthetic_children(|builder| {
            builder.parent_node().set_busy();
        })
    }

    fn a11y_invalid(self, invalid: bool) -> Self {
        if !invalid {
            return self;
        }
        self.a11y_synthetic_children(|builder| {
            builder.parent_node().set_invalid(Invalid::True);
        })
    }

    fn a11y_read_only(self, read_only: bool) -> Self {
        if !read_only {
            return self;
        }
        self.a11y_synthetic_children(|builder| {
            builder.parent_node().set_read_only();
        })
    }

    fn a11y_role_description(self, description: impl Into<SharedString>) -> Self {
        let description: SharedString = description.into();
        if description.is_empty() {
            return self;
        }
        self.a11y_synthetic_children(move |builder| {
            builder
                .parent_node()
                .set_role_description(description.to_string());
        })
    }

    fn a11y_heading(self, level: usize) -> Self {
        self.role(Role::Heading).aria_level(level.clamp(1, 6))
    }

    fn a11y_landmark(self, role: Role, label: impl Into<SharedString>) -> Self {
        self.role(role).aria_label(label)
    }

    fn a11y_toggle(self, label: impl Into<SharedString>, pressed: bool) -> Self {
        self.role(Role::Button)
            .aria_label(label)
            .aria_toggled(if pressed {
                Toggled::True
            } else {
                Toggled::False
            })
    }
}
