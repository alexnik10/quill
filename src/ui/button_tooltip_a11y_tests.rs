//! Integration AccessKit test verifying that `gpui_component::button::{Button, Toggle}`
//! wire `resolve_tooltip_a11y` into the GPUI accessibility tree (edge-case matrix
//! lives in unit tests inside `gpui_component::button`).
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

fn child_under_tag<'a>(tree: &'a A11yTreeSnapshot, tag: &str) -> &'a A11yNodeSnapshot {
    let container = tree
        .nodes
        .iter()
        .find(|node| node.tag.as_deref() == Some(tag))
        .unwrap_or_else(|| panic!("missing a11y node with tag `{tag}`"));
    let child_id: NodeId = *container
        .children
        .first()
        .unwrap_or_else(|| panic!("expected control child under `{tag}`"));
    tree.nodes
        .iter()
        .find(|node| node.id == child_id)
        .unwrap_or_else(|| panic!("missing a11y node with id {child_id:?}"))
}

struct TooltipA11yHarness;

impl Render for TooltipA11yHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let wrap = |tag: &'static str, child: gpui_kit::AnyElement| {
            div().id(tag).role(Role::Group).a11y_tag(tag).child(child)
        };
        div()
            .child(wrap(
                "btn-icon-tooltip",
                Button::new("b-icon-tooltip")
                    .icon(IconName::Search)
                    .tooltip("Search")
                    .into_any_element(),
            ))
            .child(wrap(
                "btn-icon-blank",
                Button::new("b-icon-blank")
                    .icon(IconName::Search)
                    .tooltip("   ")
                    .into_any_element(),
            ))
            .child(wrap(
                "btn-unicode-dedup",
                Button::new("b-unicode-dedup")
                    .label("Поиск")
                    .tooltip("  поиск ")
                    .into_any_element(),
            ))
            .child(wrap(
                "btn-action-dedup",
                Button::new("b-action-dedup")
                    .icon(IconName::PanelLeft)
                    .tooltip_with_action("Toggle sidebar", &TooltipTestAction, None)
                    .accessibility_label("Toggle sidebar")
                    .into_any_element(),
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
                    .tooltip("Extra hint")
                    .into_any_element(),
            ))
            .child(wrap(
                "toggle-icon-only",
                Toggle::new("t-icon")
                    .icon(IconName::Check)
                    .tooltip("Underline")
                    .into_any_element(),
            ))
            .child(wrap(
                "toggle-custom-named",
                Toggle::new("t-custom-named")
                    .accessibility_label("Views")
                    .tooltip("Show views series")
                    .child(div().child("Views"))
                    .into_any_element(),
            ))
    }
}

#[gpui_kit::test]
fn button_and_toggle_tooltip_a11y_flows_into_accesskit_tree(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(600.), px(200.)), |window, cx| {
        let view = cx.new(|_| TooltipA11yHarness);
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let tree = draw_a11y_tree(&mut vcx);

    let cases: [(&str, Option<&str>, Option<&str>); 7] = [
        ("btn-icon-tooltip", Some("Search"), None),
        ("btn-icon-blank", None, None),
        ("btn-unicode-dedup", Some("Поиск"), None),
        ("btn-action-dedup", Some("Toggle sidebar"), None),
        ("btn-custom-child", None, Some("Extra hint")),
        ("toggle-icon-only", Some("Underline"), None),
        (
            "toggle-custom-named",
            Some("Views"),
            Some("Show views series"),
        ),
    ];
    for (tag, expected_label, expected_description) in cases {
        let node = child_under_tag(&tree, tag);
        assert_eq!(node.label.as_deref(), expected_label, "label for `{tag}`");
        assert_eq!(
            node.description.as_deref(),
            expected_description,
            "description for `{tag}`"
        );
    }

    let custom_btn = child_under_tag(&tree, "btn-custom-child");
    let custom_child_id = *custom_btn
        .children
        .first()
        .expect("accessible child inside custom button");
    let custom_child = tree
        .nodes
        .iter()
        .find(|n| n.id == custom_child_id)
        .expect("custom child node");
    assert_eq!(custom_child.label.as_deref(), Some("Visible"));
}
