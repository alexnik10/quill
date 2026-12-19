//! Behavioral AccessKit tests for `gpui_component::button::{Button, Toggle}`
//! tooltip AccName resolution (fallback, Unicode case-insensitive deduplication,
//! custom-child safety, and explicit `Button::aria_description`).
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use gpui_kit::accesskit::{NodeId, Role};
use gpui_kit::assets::IconName;
use gpui_kit::component::Root;
use gpui_kit::component::button::{Button, Toggle};
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AppContext, Context, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, TestAppContext, VisualTestContext, Window,
    actions, div, px, size,
};

actions!(button_tooltip_a11y_tests, [TooltipTestAction]);

fn draw_a11y_tree(vcx: &mut VisualTestContext) -> A11yTreeSnapshot {
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window
            .a11y_tree_snapshot()
            .expect("a11y tree snapshot after forced draw")
    })
}

fn node_by_tag<'a>(tree: &'a A11yTreeSnapshot, tag: &str) -> &'a A11yNodeSnapshot {
    tree.nodes
        .iter()
        .find(|node| node.tag.as_deref() == Some(tag))
        .unwrap_or_else(|| panic!("missing a11y node with tag `{tag}` in {:?}", tree.nodes))
}

fn node_by_id(tree: &A11yTreeSnapshot, id: NodeId) -> &A11yNodeSnapshot {
    tree.nodes
        .iter()
        .find(|node| node.id == id)
        .unwrap_or_else(|| panic!("missing a11y node with id {id:?}"))
}

struct ButtonTooltipHarness;

impl Render for ButtonTooltipHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let wrap = |tag: &'static str, button: Button| {
            div().id(tag).role(Role::Group).a11y_tag(tag).child(button)
        };
        div()
            .child(wrap(
                "btn-icon-tooltip",
                Button::new("b-icon-tooltip")
                    .icon(IconName::Search)
                    .tooltip("Search"),
            ))
            .child(wrap(
                "btn-icon-blank",
                Button::new("b-icon-blank")
                    .icon(IconName::Search)
                    .tooltip("   "),
            ))
            .child(wrap(
                "btn-icon-explicit-desc",
                Button::new("b-icon-explicit-desc")
                    .icon(IconName::Search)
                    .tooltip("Search")
                    .aria_description("Find chats"),
            ))
            .child(wrap(
                "btn-custom-child",
                Button::new("b-custom-child")
                    .child(
                        div()
                            .id("b-custom-text")
                            .role(Role::Label)
                            .aria_label("Visible")
                            .child("Visible"),
                    )
                    .tooltip("Extra hint"),
            ))
            .child(wrap(
                "btn-custom-named",
                Button::new("b-custom-named")
                    .accessibility_label("Previous")
                    .tooltip("Previous")
                    .child(div().child("Previous")),
            ))
            .child(wrap(
                "btn-ascii-dedup",
                Button::new("b-ascii-dedup")
                    .icon(IconName::Menu)
                    .accessibility_label("Main menu")
                    .tooltip("  main menu "),
            ))
            .child(wrap(
                "btn-unicode-dedup",
                Button::new("b-unicode-dedup")
                    .label("Поиск")
                    .tooltip("поиск"),
            ))
            .child(wrap(
                "btn-distinct-desc",
                Button::new("b-distinct-desc")
                    .label("Save")
                    .tooltip("Save the document"),
            ))
            .child(wrap(
                "btn-explicit-desc-override",
                Button::new("b-explicit-desc-override")
                    .label("Save")
                    .tooltip("Save the document")
                    .aria_description("Custom hint"),
            ))
            .child(wrap(
                "btn-explicit-blank-desc",
                Button::new("b-explicit-blank-desc")
                    .label("Save")
                    .tooltip("Save the document")
                    .aria_description("   "),
            ))
            .child(wrap(
                "btn-action-dedup",
                Button::new("b-action-dedup")
                    .icon(IconName::PanelLeft)
                    .tooltip_with_action("Toggle sidebar", &TooltipTestAction, None)
                    .accessibility_label("Toggle sidebar"),
            ))
    }
}

#[gpui_kit::test]
fn button_tooltip_a11y_resolves_fallback_dedup_children_and_explicit_description(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(600.), px(200.)), |window, cx| {
        let view = cx.new(|_| ButtonTooltipHarness);
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let tree = draw_a11y_tree(&mut vcx);

    let cases: [(&str, Option<&str>, Option<&str>); 11] = [
        ("btn-icon-tooltip", Some("Search"), None),
        ("btn-icon-blank", None, None),
        ("btn-icon-explicit-desc", Some("Search"), Some("Find chats")),
        ("btn-custom-child", None, Some("Extra hint")),
        ("btn-custom-named", Some("Previous"), None),
        ("btn-ascii-dedup", Some("Main menu"), None),
        ("btn-unicode-dedup", Some("Поиск"), None),
        ("btn-distinct-desc", Some("Save"), Some("Save the document")),
        (
            "btn-explicit-desc-override",
            Some("Save"),
            Some("Custom hint"),
        ),
        ("btn-explicit-blank-desc", Some("Save"), None),
        ("btn-action-dedup", Some("Toggle sidebar"), None),
    ];

    for (tag, expected_label, expected_description) in cases {
        let container = node_by_tag(&tree, tag);
        let child_id = *container
            .children
            .first()
            .unwrap_or_else(|| panic!("expected button child under `{tag}`"));
        let node = node_by_id(&tree, child_id);
        assert_eq!(node.label.as_deref(), expected_label, "label for `{tag}`");
        assert_eq!(
            node.description.as_deref(),
            expected_description,
            "description for `{tag}`"
        );
    }

    let custom_btn_id = *node_by_tag(&tree, "btn-custom-child")
        .children
        .first()
        .expect("custom button node");
    let custom_btn = node_by_id(&tree, custom_btn_id);
    let custom_text_id = *custom_btn
        .children
        .first()
        .expect("accessible label child inside custom button");
    assert_eq!(
        node_by_id(&tree, custom_text_id).label.as_deref(),
        Some("Visible"),
        "custom button preserves its accessible child label"
    );
}

struct ToggleTooltipHarness;

impl Render for ToggleTooltipHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let wrap = |tag: &'static str, toggle: Toggle| {
            div().id(tag).role(Role::Group).a11y_tag(tag).child(toggle)
        };
        div()
            .child(wrap(
                "toggle-icon-only",
                Toggle::new("t-icon")
                    .icon(IconName::Check)
                    .tooltip("Underline"),
            ))
            .child(wrap(
                "toggle-unicode-dedup",
                Toggle::new("t-dup").label("Жирный").tooltip(" жирный "),
            ))
            .child(wrap(
                "toggle-distinct-desc",
                Toggle::new("t-desc")
                    .label("Italic")
                    .tooltip("Italic (Ctrl+I)"),
            ))
            .child(wrap(
                "toggle-custom-child",
                Toggle::new("t-custom")
                    .child(
                        div()
                            .id("t-custom-text")
                            .role(Role::Label)
                            .aria_label("Custom")
                            .child("Custom"),
                    )
                    .tooltip("Extra"),
            ))
            .child(wrap(
                "toggle-custom-named-dedup",
                Toggle::new("t-custom-named-dedup")
                    .accessibility_label("Views")
                    .tooltip("Views")
                    .child(div().child("Views")),
            ))
            .child(wrap(
                "toggle-custom-named-desc",
                Toggle::new("t-custom-named-desc")
                    .accessibility_label("Views")
                    .tooltip("Show views series")
                    .child(div().child("Views")),
            ))
            .child(wrap(
                "toggle-blank-tooltip",
                Toggle::new("t-blank").icon(IconName::Check).tooltip("   "),
            ))
    }
}

#[gpui_kit::test]
fn toggle_tooltip_a11y_resolves_fallback_dedup_icon_and_custom_children(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(600.), px(200.)), |window, cx| {
        let view = cx.new(|_| ToggleTooltipHarness);
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let tree = draw_a11y_tree(&mut vcx);

    let cases: [(&str, Option<&str>, Option<&str>); 7] = [
        ("toggle-icon-only", Some("Underline"), None),
        ("toggle-unicode-dedup", Some("Жирный"), None),
        (
            "toggle-distinct-desc",
            Some("Italic"),
            Some("Italic (Ctrl+I)"),
        ),
        ("toggle-custom-child", None, Some("Extra")),
        ("toggle-custom-named-dedup", Some("Views"), None),
        (
            "toggle-custom-named-desc",
            Some("Views"),
            Some("Show views series"),
        ),
        ("toggle-blank-tooltip", None, None),
    ];

    for (tag, expected_label, expected_description) in cases {
        let container = node_by_tag(&tree, tag);
        let child_id = *container
            .children
            .first()
            .unwrap_or_else(|| panic!("expected toggle child under `{tag}`"));
        let node = node_by_id(&tree, child_id);
        assert_eq!(node.label.as_deref(), expected_label, "label for `{tag}`");
        assert_eq!(
            node.description.as_deref(),
            expected_description,
            "description for `{tag}`"
        );
    }

    let custom_toggle_id = *node_by_tag(&tree, "toggle-custom-child")
        .children
        .first()
        .expect("custom toggle node");
    let custom_toggle = node_by_id(&tree, custom_toggle_id);
    let custom_text_id = *custom_toggle
        .children
        .first()
        .expect("accessible label child inside custom toggle");
    assert_eq!(
        node_by_id(&tree, custom_text_id).label.as_deref(),
        Some("Custom"),
        "custom toggle preserves its accessible child label"
    );
}
