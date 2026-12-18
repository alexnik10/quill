//! Behavioral tests for the M1 vendored accessibility foundations:
//! - `gpui`: `StatefulInteractiveElement::aria_active_descendant_for`
//! - `gpui-component`: `Button` / `Toggle` tooltip AccName resolution
//! - `gpui-component`: `TabBar::aria_label` and LTR/RTL keyboard focus reveal
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use gpui_kit::accesskit::{NodeId, Role};
use gpui_kit::assets::IconName;
use gpui_kit::base::LayoutDirection;
use gpui_kit::component::Root;
use gpui_kit::component::button::{Button, Toggle};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AppContext, Context, Entity, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, StyleRefinement, Styled, TestAppContext, VisualTestContext, Window,
    actions, div, px, size,
};
use std::cell::Cell;
use std::rc::Rc;

actions!(a11y_kit_foundations_tests, [TooltipTestAction]);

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

// ---------------------------------------------------------------------------
// Feature #17: `StatefulInteractiveElement::aria_active_descendant_for`
// ---------------------------------------------------------------------------

struct SiblingCombobox {
    owner_focus: FocusHandle,
    other_focus: FocusHandle,
    option_first: bool,
    option_active: bool,
    no_role_active: bool,
}

impl Render for SiblingCombobox {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let input = div()
            .id("combo-input")
            .role(Role::SearchInput)
            .a11y_tag("combo-input")
            .track_focus(&self.owner_focus)
            .size(px(20.));
        let results = div()
            .id("combo-results")
            .role(Role::ListBox)
            .child(
                div()
                    .id("combo-option")
                    .role(Role::ListBoxOption)
                    .a11y_tag("combo-option")
                    .size(px(20.))
                    .when(self.option_active, |this| {
                        this.aria_active_descendant_for(&self.owner_focus)
                    }),
            )
            .child(
                div()
                    .id("combo-no-role")
                    .size(px(10.))
                    .when(self.no_role_active, |this| {
                        this.aria_active_descendant_for(&self.owner_focus)
                    }),
            );
        let other = div()
            .id("combo-other")
            .role(Role::Button)
            .a11y_tag("combo-other")
            .track_focus(&self.other_focus)
            .size(px(20.));

        if self.option_first {
            div().child(results).child(input).child(other)
        } else {
            div().child(input).child(results).child(other)
        }
    }
}

#[gpui_kit::test]
fn aria_active_descendant_for_tracks_focused_sibling_owner_and_clears_when_unfocused(
    cx: &mut TestAppContext,
) {
    let (view, vcx) = cx.add_window_view(|_, cx| SiblingCombobox {
        owner_focus: cx.focus_handle(),
        other_focus: cx.focus_handle(),
        option_first: false,
        option_active: true,
        no_role_active: false,
    });
    let (owner_focus, other_focus) = view.read_with(vcx, |this, _| {
        (this.owner_focus.clone(), this.other_focus.clone())
    });

    // Sibling owner focused -> active descendant overrides AccessKit focus.
    vcx.update(|window, cx| window.focus(&owner_focus, cx));
    let tree = draw_a11y_tree(vcx);
    let input_id = node_by_tag(&tree, "combo-input").id;
    let option_id = node_by_tag(&tree, "combo-option").id;
    let other_id = node_by_tag(&tree, "combo-other").id;
    assert_eq!(tree.gpui_focus, Some(input_id));
    assert_eq!(tree.active_descendant, Some(option_id));
    assert_eq!(tree.focus, Some(option_id));

    // Focus moves away -> claim is ignored and AccessKit focus follows other.
    vcx.update(|window, cx| window.focus(&other_focus, cx));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(tree.gpui_focus, Some(other_id));
    assert_eq!(tree.active_descendant, None);
    assert_eq!(tree.focus, Some(other_id));

    // Descendant prepainted BEFORE sibling owner still claims active descendant.
    vcx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.option_first = true;
            cx.notify();
        });
        window.focus(&owner_focus, cx);
    });
    let tree = draw_a11y_tree(vcx);
    let input_id = node_by_tag(&tree, "combo-input").id;
    let option_id = node_by_tag(&tree, "combo-option").id;
    assert_eq!(tree.gpui_focus, Some(input_id));
    assert_eq!(tree.active_descendant, Some(option_id));
    assert_eq!(tree.focus, Some(option_id));

    // Element without a role is silently ignored instead of failing finalize().
    vcx.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.option_active = false;
            this.no_role_active = true;
            cx.notify();
        });
    });
    let tree = draw_a11y_tree(vcx);
    assert_eq!(tree.gpui_focus, Some(input_id));
    assert_eq!(tree.active_descendant, None);
    assert_eq!(tree.focus, Some(input_id));
}

struct CachedCombobox {
    owner_focus: FocusHandle,
    renders: Rc<Cell<usize>>,
}

impl Render for CachedCombobox {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
            .child(
                div()
                    .id("cached-input")
                    .role(Role::SearchInput)
                    .a11y_tag("cached-input")
                    .track_focus(&self.owner_focus)
                    .size(px(20.)),
            )
            .child(
                div()
                    .id("cached-option")
                    .role(Role::ListBoxOption)
                    .a11y_tag("cached-option")
                    .aria_active_descendant_for(&self.owner_focus)
                    .size(px(20.)),
            )
    }
}

struct SiblingCounter {
    ticks: usize,
}

impl Render for SiblingCounter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("counter")
            .role(Role::Label)
            .a11y_tag("counter")
            .aria_label(format!("tick {}", self.ticks))
            .size(px(20.))
    }
}

struct ReplayShell {
    combobox: Entity<CachedCombobox>,
    counter: Entity<SiblingCounter>,
    other_focus: FocusHandle,
}

impl Render for ReplayShell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .child(self.combobox.clone().cached(StyleRefinement::default()))
            .child(self.counter.clone())
            .child(
                div()
                    .id("shell-other")
                    .role(Role::Button)
                    .a11y_tag("shell-other")
                    .track_focus(&self.other_focus)
                    .size(px(20.)),
            )
    }
}

#[gpui_kit::test]
fn aria_active_descendant_for_survives_cached_view_replay_and_clears_on_focus_move(
    cx: &mut TestAppContext,
) {
    let renders = Rc::new(Cell::new(0));
    let (shell, vcx) = cx.add_window_view({
        let renders = renders.clone();
        move |_, cx| {
            let combobox = cx.new(|cx| CachedCombobox {
                owner_focus: cx.focus_handle(),
                renders,
            });
            let counter = cx.new(|_| SiblingCounter { ticks: 0 });
            ReplayShell {
                combobox,
                counter,
                other_focus: cx.focus_handle(),
            }
        }
    });
    let (owner_focus, other_focus, counter) = shell.read_with(vcx, |this, cx| {
        (
            this.combobox.read(cx).owner_focus.clone(),
            this.other_focus.clone(),
            this.counter.clone(),
        )
    });

    vcx.update(|window, cx| window.focus(&owner_focus, cx));
    let tree = draw_a11y_tree(vcx);
    let option_id = node_by_tag(&tree, "cached-option").id;
    let other_id = node_by_tag(&tree, "shell-other").id;
    assert_eq!(tree.active_descendant, Some(option_id));
    assert_eq!(tree.focus, Some(option_id));

    // Redraw ONLY the sibling counter view so `CachedCombobox` replays.
    let renders_before = renders.get();
    vcx.update(|_, cx| {
        counter.update(cx, |this, cx| {
            this.ticks += 1;
            cx.notify();
        });
    });
    let replayed = vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.a11y_tree_snapshot().expect("replayed snapshot")
    });
    assert_eq!(
        renders.get(),
        renders_before,
        "CachedCombobox must replay instead of re-rendering"
    );
    assert_eq!(replayed.active_descendant, Some(option_id));
    assert_eq!(replayed.focus, Some(option_id));

    // Moving focus out of owner invalidates the replayed claim.
    vcx.update(|window, cx| window.focus(&other_focus, cx));
    let after_blur = vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.a11y_tree_snapshot().expect("after blur snapshot")
    });
    assert_eq!(after_blur.active_descendant, None);
    assert_eq!(after_blur.focus, Some(other_id));
}

#[cfg(debug_assertions)]
struct DoubleClaimView {
    owner_focus: FocusHandle,
}

#[cfg(debug_assertions)]
impl Render for DoubleClaimView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .child(
                div()
                    .id("dc-owner")
                    .role(Role::SearchInput)
                    .track_focus(&self.owner_focus)
                    .size(px(20.)),
            )
            .child(
                div()
                    .id("dc-opt-a")
                    .role(Role::ListBoxOption)
                    .aria_active_descendant_for(&self.owner_focus)
                    .size(px(20.)),
            )
            .child(
                div()
                    .id("dc-opt-b")
                    .role(Role::ListBoxOption)
                    .aria_active_descendant_for(&self.owner_focus)
                    .size(px(20.)),
            )
    }
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
#[should_panic(expected = "active descendant claimed by multiple nodes")]
fn aria_active_descendant_for_panics_in_debug_on_double_claim(cx: &mut TestAppContext) {
    let (view, vcx) = cx.add_window_view(|_, cx| DoubleClaimView {
        owner_focus: cx.focus_handle(),
    });
    let owner_focus = view.read_with(vcx, |this, _| this.owner_focus.clone());
    vcx.update(|window, cx| window.focus(&owner_focus, cx));
    let _ = draw_a11y_tree(vcx);
}

#[cfg(debug_assertions)]
struct FocusedSelfClaimView {
    owner_focus: FocusHandle,
}

#[cfg(debug_assertions)]
impl Render for FocusedSelfClaimView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("self-claim")
            .role(Role::ListBoxOption)
            .track_focus(&self.owner_focus)
            .aria_active_descendant_for(&self.owner_focus)
            .size(px(20.))
    }
}

#[cfg(debug_assertions)]
#[gpui_kit::test]
#[should_panic(expected = "on the focused node")]
fn aria_active_descendant_for_panics_in_debug_on_focused_self(cx: &mut TestAppContext) {
    let (view, vcx) = cx.add_window_view(|_, cx| FocusedSelfClaimView {
        owner_focus: cx.focus_handle(),
    });
    let owner_focus = view.read_with(vcx, |this, _| this.owner_focus.clone());
    vcx.update(|window, cx| window.focus(&owner_focus, cx));
    let _ = draw_a11y_tree(vcx);
}

// ---------------------------------------------------------------------------
// Feature #19: `Button` and `Toggle` tooltip AccName resolution
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Feature #20: `TabBar::aria_label` and LTR/RTL keyboard focus reveal
// ---------------------------------------------------------------------------

struct OverflowTabBarHarness {
    before: FocusHandle,
    scroll_handle: ScrollHandle,
}

impl Render for OverflowTabBarHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tabs = (0..5).map(|ix| {
            Tab::new()
                .label(format!("Tab {ix}"))
                .w(px(60.))
                .disabled(ix == 2)
        });
        div()
            .w(px(120.))
            .child(
                div()
                    .id("tb-before")
                    .size(px(10.))
                    .track_focus(&self.before),
            )
            .child(
                TabBar::new("overflow-tabs")
                    .aria_label("Chat Folders")
                    .track_scroll(&self.scroll_handle)
                    .selected_index(0)
                    .suffix(div().w(px(20.)).h(px(20.)))
                    .children(tabs),
            )
    }
}

fn settle_frames(vcx: &mut VisualTestContext) {
    for _ in 0..4 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
    }
}

fn assert_item_horizontally_visible(scroll_handle: &ScrollHandle, child_ix: usize, context: &str) {
    let viewport = scroll_handle.bounds();
    let item = scroll_handle
        .bounds_for_item(child_ix)
        .unwrap_or_else(|| panic!("missing scroll item {child_ix} ({context})"));
    // `bounds_for_item` returns unscrolled content coordinates; add `offset.x`
    // to obtain on-screen viewport coordinates.
    let offset_x = scroll_handle.offset().x;
    let on_screen_left = item.left() + offset_x;
    let on_screen_right = item.right() + offset_x;
    let eps = px(1.);
    assert!(
        on_screen_left >= viewport.left() - eps && on_screen_right <= viewport.right() + eps,
        "{context}: item {child_ix} on-screen [{:?}, {:?}] (content {:?}, offset {:?}) must be inside viewport [{:?}, {:?}]",
        on_screen_left,
        on_screen_right,
        item,
        scroll_handle.offset(),
        viewport.left(),
        viewport.right(),
    );
}

#[gpui_kit::test]
fn tab_bar_aria_label_and_keyboard_focus_reveal_in_ltr_and_rtl(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });

    // --- LTR ---
    cx.update(|cx| LayoutDirection::Ltr.set_global(cx));
    let mut scroll_handle = None;
    let handle = cx.open_window(size(px(300.), px(120.)), |window, cx| {
        let before = cx.focus_handle().tab_stop(true);
        before.focus(window, cx);
        let sh = ScrollHandle::new();
        scroll_handle = Some(sh.clone());
        let view = cx.new(|_| OverflowTabBarHarness {
            before,
            scroll_handle: sh,
        });
        Root::new(view, window, cx)
    });
    let sh = scroll_handle.expect("LTR scroll handle");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    settle_frames(&mut vcx);

    let tree = draw_a11y_tree(&mut vcx);
    let tab_list = tree
        .nodes
        .iter()
        .find(|node| node.role == Role::TabList)
        .expect("Role::TabList node");
    assert_eq!(tab_list.label.as_deref(), Some("Chat Folders"));
    assert_eq!(tab_list.size_of_set, Some(5));
    assert!(
        sh.max_offset().x > px(0.),
        "LTR tab bar must overflow for reveal test"
    );

    // Enter tab list on logical tab 0, move Right -> 1 -> Right (skips disabled 2) -> 3.
    vcx.update(|window, cx| window.focus_next(cx));
    vcx.simulate_keystrokes("right");
    vcx.simulate_keystrokes("right");
    settle_frames(&mut vcx);
    assert_item_horizontally_visible(&sh, 3, "LTR after Right past disabled tab 2");

    // End reveals last tab (4).
    vcx.simulate_keystrokes("end");
    settle_frames(&mut vcx);
    assert_item_horizontally_visible(&sh, 4, "LTR after End");
    assert!(sh.offset().x < px(0.));

    // Home returns to first tab (0).
    vcx.simulate_keystrokes("home");
    settle_frames(&mut vcx);
    assert_item_horizontally_visible(&sh, 0, "LTR after Home");
    assert_eq!(sh.offset().x, px(0.));

    // --- RTL ---
    cx.update(|cx| LayoutDirection::Rtl.set_global(cx));
    let mut rtl_scroll_handle = None;
    let rtl_handle = cx.open_window(size(px(300.), px(120.)), |window, cx| {
        let before = cx.focus_handle().tab_stop(true);
        before.focus(window, cx);
        let sh = ScrollHandle::new();
        rtl_scroll_handle = Some(sh.clone());
        let view = cx.new(|_| OverflowTabBarHarness {
            before,
            scroll_handle: sh,
        });
        Root::new(view, window, cx)
    });
    let rtl_sh = rtl_scroll_handle.expect("RTL scroll handle");
    let mut rtl_vcx = VisualTestContext::from_window(rtl_handle.into(), cx);
    settle_frames(&mut rtl_vcx);
    assert!(
        rtl_sh.max_offset().x > px(0.),
        "RTL tab bar must overflow for reveal test"
    );
    // In RTL with a suffix, child 0 is `last_empty_space` (`leading == 1`), so
    // logical tab `ix` sits at `#tabs-inner` child index `1 + (5 - 1 - ix) = 5 - ix`.
    let rtl_child_ix = |logical_ix: usize| 5 - logical_ix;
    assert_item_horizontally_visible(&rtl_sh, rtl_child_ix(0), "RTL initial tab 0");

    // Enter tab list on logical tab 0, move Left -> 1 -> Left (skips disabled 2) -> 3.
    rtl_vcx.update(|window, cx| window.focus_next(cx));
    rtl_vcx.simulate_keystrokes("left");
    rtl_vcx.simulate_keystrokes("left");
    settle_frames(&mut rtl_vcx);
    assert_item_horizontally_visible(&rtl_sh, rtl_child_ix(3), "RTL after Left past disabled 2");

    // End reveals last logical tab (4, physically leftmost).
    rtl_vcx.simulate_keystrokes("end");
    settle_frames(&mut rtl_vcx);
    assert_item_horizontally_visible(&rtl_sh, rtl_child_ix(4), "RTL after End");

    // Home returns to first logical tab (0, physically rightmost).
    rtl_vcx.simulate_keystrokes("home");
    settle_frames(&mut rtl_vcx);
    assert_item_horizontally_visible(&rtl_sh, rtl_child_ix(0), "RTL after Home");
    assert_eq!(rtl_sh.offset().x, -rtl_sh.max_offset().x);
}
