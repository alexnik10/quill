mod button;
mod button_group;
mod button_icon;
mod dropdown_button;
mod toggle;

pub use button::*;
pub use button_group::*;
pub(crate) use button_icon::*;
pub use dropdown_button::*;
pub use toggle::*;

/// Reads the start/end corners and edges a group assigns to its children as
/// physical ones for the global layout direction: in RTL the group's first
/// child sits on the right, so its "left" corners become the right ones.
pub(crate) fn logical_corners_edges(
    corners: gpui::Corners<bool>,
    edges: gpui::Edges<bool>,
    cx: &gpui::App,
) -> (gpui::Corners<bool>, gpui::Edges<bool>) {
    if !gpui_base::LayoutDirection::global(cx).is_rtl() {
        return (corners, edges);
    }
    (
        gpui::Corners {
            top_left: corners.top_right,
            top_right: corners.top_left,
            bottom_left: corners.bottom_right,
            bottom_right: corners.bottom_left,
        },
        gpui::Edges {
            left: edges.right,
            right: edges.left,
            top: edges.top,
            bottom: edges.bottom,
        },
    )
}

/// Case-insensitive comparison of trimmed text (Unicode-aware, allocation-free
/// on the common exact-match path).
pub(super) fn same_text_ignore_case(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Resolves `(accessibility_label, aria_description)` following W3C AccName
/// and Chromium Views rules:
/// - Explicit `accessibility_label` wins, then visible `label`.
/// - When neither is set and the control has no custom children (e.g. an
///   icon-only control), a non-empty tooltip becomes the accessible name
///   rather than a description.
/// - Otherwise a non-empty tooltip becomes the accessible description only
///   when no explicit `aria_description` was supplied and the tooltip differs
///   from the resolved name (trimmed, Unicode case-insensitive).
pub(super) fn resolve_tooltip_a11y(
    explicit_label: Option<gpui::SharedString>,
    visible_label: Option<gpui::SharedString>,
    has_custom_children: bool,
    tooltip: Option<gpui::SharedString>,
    explicit_description: Option<gpui::SharedString>,
) -> (Option<gpui::SharedString>, Option<gpui::SharedString>) {
    let tooltip = tooltip.filter(|text| !text.trim().is_empty());
    let resolved_label = explicit_label
        .filter(|text| !text.trim().is_empty())
        .or_else(|| visible_label.filter(|text| !text.trim().is_empty()));

    let (label, description) = match resolved_label {
        Some(label) => {
            let description = explicit_description
                .or_else(|| tooltip.filter(|text| !same_text_ignore_case(text, &label)));
            (Some(label), description)
        }
        None if !has_custom_children => (tooltip, explicit_description),
        None => (None, explicit_description.or(tooltip)),
    };

    let description = description.filter(|text| !text.trim().is_empty());
    (label, description)
}
