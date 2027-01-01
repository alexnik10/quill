//! Stage 1 history accessibility behavioral tests against the demo `QuillApp`:
//! - Tab-stop isolation (`.skip_tab_stops` nesting, cached `AppSlice` replay,
//!   and `Tab` from a clicked control inside a suppressed subtree).
//! - Tab / Shift+Tab order in Floating (with `InfoPanel` open and zero phantom
//!   tab stops) and Classic (skipping neighbouring rows and `CornerActions`).
//! - Quiet LMB focus anchoring vs RMB invariance, mouse click on empty space
//!   leaving the focus ring hidden and arrows starting from visible rows.
//! - Keyboard navigation across messages, day separators, and unread bar,
//!   return from inner buttons, `End` scroll-to-end, day `Enter`/`Space` jump
//!   calendar, and inner button `Space` not leaking into `history_key_down`.
//! - Strict `Role::List -> Role::ListItem` AccessKit tree, 0-based snapshot
//!   `position_in_set` / `size_of_set`, `jump-to-latest` / `floating-date-pill`
//!   outside `Role::List`, and `active_descendant` cleared on `focus_out`.
//! - `Shift+F10` (`ShowContextMenu`) on message rows (plus AI summary row only
//!   when `offers_summary` is true) and clean no-op on dividers.
//! - AccessKit `Action::Focus` / `ScrollIntoView` / `Click` and blocking via
//!   overlays, passcode lock, and open context menus.
//! - Empty / loading / load-failed chats (`ArmedForFirst`, no stale rows,
//!   Retry button sibling outside empty `Role::List`) and secondary chat
//!   windows (`ChatWindowView` + `KeyboardHome`).
use crate::ui::actions::{
    HistoryToTop, SelectionFocusNewer, SelectionFocusOlder, ToggleMessageSelection,
};
use crate::ui::app::QuillApp;
use crate::ui::history_a11y::{
    A11yFocus, A11yItem, A11yKey, HistoryFocus, a11y_items, default_focus,
};
use crate::ui::history_row::HistoryRow;
use crate::ui::history_state::ScrollAim;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{NodeId, Role};
use gpui_kit::component::Root;
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AccessibleAction, AnyWindowHandle, AppContext, Context,
    Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyUpEvent, Keystroke,
    Modifiers, MouseButton, ParentElement, Render, Styled, TestAppContext, VisualTestContext,
    Window, div, px, size,
};
use quill::ids::{ChatId, MessageId};
use quill::layout_style::LayoutStyle;
use quill::state::{InfoPanelTarget, MessageSummary, OpenView, SummaryText, UnreadOpen};
use quill::telegram::envelope::{
    InlineKeyboard, InlineKeyboardButton, InlineKeyboardButtonStyle, InlineKeyboardButtonType,
    ReplyMarkup,
};

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.run_until_parked();
}

fn press_key(vcx: &mut VisualTestContext, key: &str) {
    vcx.simulate_keystrokes(key);
    vcx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse_with_os(key, crate::ui::host_os::HOST_OS).expect("valid key"),
    });
    frames(vcx);
}

fn draw_a11y_tree(vcx: &mut VisualTestContext) -> A11yTreeSnapshot {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window
            .a11y_tree_snapshot()
            .expect("a11y tree snapshot after forced draw")
    })
}

fn find_node(tree: &A11yTreeSnapshot, id: NodeId) -> Option<&A11yNodeSnapshot> {
    tree.nodes.iter().find(|n| n.id == id)
}

fn new_app_with_layout(
    cx: &mut TestAppContext,
    layout: LayoutStyle,
    force_sr: bool,
) -> (Entity<QuillApp>, VisualTestContext) {
    quill::lang::isolate_thread();
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1200.), px(760.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    app.update(&mut vcx, |app, cx| {
        app.frame.sidebar.pin();
        app.message_ui.a11y.force_screen_reader = force_sr;
        app.set_appearance(cx, |a| a.layout = layout);
    });
    frames(&mut vcx);
    (app, vcx)
}

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    new_app_with_layout(cx, LayoutStyle::Floating, true)
}

fn focus_history(app: &Entity<QuillApp>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.activate_window();
        let handle = app.read(cx).message_ui.history_focus.clone();
        window.focus(&handle, cx);
    });
    frames(cx);
}

fn focus_history_keyboard(app: &Entity<QuillApp>, cx: &mut VisualTestContext) {
    // Establish keyboard input modality, then move focus to history.
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| {
        window.activate_window();
        let handle = app.read(cx).message_ui.history_focus.clone();
        window.focus(&handle, cx);
    });
    frames(cx);
}

fn inline_button(label: &str) -> ReplyMarkup {
    ReplyMarkup::InlineKeyboard(InlineKeyboard {
        rows: vec![vec![InlineKeyboardButton {
            text: label.to_string(),
            style: InlineKeyboardButtonStyle::Default,
            kind: InlineKeyboardButtonType::Callback {
                data: format!("cb:{label}").into_bytes(),
            },
        }]],
        force_reply: false,
    })
}

fn find_history_list(tree: &A11yTreeSnapshot) -> &A11yNodeSnapshot {
    tree.nodes
        .iter()
        .find(|node| node.role == Role::List && node.size_of_set.is_some())
        .expect("history Role::List in accessibility tree")
}

fn subtree_ids(tree: &A11yTreeSnapshot, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        out.push(id);
        if let Some(node) = find_node(tree, id) {
            for &child in &node.children {
                stack.push(child);
            }
        }
    }
    out
}

/// Returns the oldest-to-newest message keys `(prev_key, last_key)` for `chat`.
fn last_two_keys(session: &quill::state::Session, chat: ChatId) -> (i64, i64) {
    let hist = session.histories.get(&chat.0).expect("chat history");
    let keys: Vec<i64> = hist.messages.keys().copied().collect();
    assert!(keys.len() >= 2, "need at least 2 messages in demo chat");
    (keys[keys.len() - 2], keys[keys.len() - 1])
}

/// The message id of every accessibility child (`None` for day separators and
/// the unread bar).
fn children(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> Vec<Option<MessageId>> {
    app.read_with(cx, |app, _| {
        a11y_items(&app.history.rows)
            .into_iter()
            .map(|item| match item {
                A11yItem::Row(ix) => app.history.rows.get(ix).and_then(HistoryRow::first_id),
                A11yItem::Day(_) | A11yItem::Bar(_) => None,
            })
            .collect()
    })
}

fn focused(app: &Entity<QuillApp>, cx: &mut VisualTestContext) -> Option<Option<MessageId>> {
    app.read_with(cx, |app, _| {
        let items = a11y_items(&app.history.rows);
        let at = app.history_a11y_current(&items)?;
        Some(match items.get(at)? {
            A11yItem::Row(ix) => app.history.rows.get(*ix).and_then(HistoryRow::first_id),
            A11yItem::Day(_) | A11yItem::Bar(_) => None,
        })
    })
}

#[gpui_kit::test]
fn focus_entering_the_history_picks_a_message_and_arrows_move_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let kids = children(&app, vcx);
    assert!(kids.len() >= 3, "the demo shows {} children", kids.len());
    assert_eq!(focused(&app, vcx), None);

    focus_history(&app, vcx);
    // After the unread bar, else the newest message.
    let at = app.read_with(vcx, |app, _| {
        default_focus(&a11y_items(&app.history.rows)).expect("children")
    });
    assert_eq!(focused(&app, vcx), kids.get(at).copied());

    // Up moves to the older child without starting a selection.
    vcx.dispatch_action(SelectionFocusOlder);
    vcx.run_until_parked();
    assert_eq!(focused(&app, vcx), kids.get(at - 1).copied());
    let chat = app
        .read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id()))
        .expect("the demo opens a chat");
    assert!(!app.read_with(vcx, |app, _| app.selecting_in(chat)));
    vcx.dispatch_action(SelectionFocusNewer);
    vcx.run_until_parked();
    assert_eq!(focused(&app, vcx), kids.get(at).copied());

    // Home goes to the first loaded child (the top day separator if present).
    vcx.dispatch_action(HistoryToTop);
    vcx.run_until_parked();
    assert_eq!(focused(&app, vcx), kids.first().copied());
    if app.read_with(vcx, |app, _| app.chat_ui.focus.row().is_none()) {
        // Step onto the first message row below the top day separator.
        vcx.dispatch_action(SelectionFocusNewer);
        vcx.run_until_parked();
    }

    // The focused message has a spoken name ending in its delivery state.
    let name = app.read_with(vcx, |app, _| {
        let focus = app.chat_ui.focus.row().expect("a focused message");
        let row = app
            .history
            .rows
            .iter()
            .find(|row| row.contains(focus))
            .expect("the focused row");
        app.history_row_a11y_name(row)
    });
    let status = name.lines().rev().find(|line| {
        line.starts_with("Received") || line.starts_with("Sent") || line.starts_with("Sending")
    });
    assert!(status.is_some(), "no delivery line in {name:?}");
}

#[gpui_kit::test]
fn mouse_focus_leaves_ring_hidden_and_arrows_start_from_visible_row(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let vcx = &mut vcx;

    // Simulate non-keyboard focus (mouse click on empty space inside history):
    // no item is anchored yet and no visual focus ring is shown.
    focus_history(&app, vcx);
    assert_eq!(focused(&app, vcx), None);
    let ring_visible = vcx.update(|window, cx| app.read(cx).history_focus_visible(window));
    assert!(
        !ring_visible,
        "mouse-focused history must not draw the keyboard focus ring"
    );

    // PageUp / PageDown with current == None keep ordinary viewport scrolling
    // without anchoring a message item.
    let handled_pgup = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.history_a11y_key(A11yKey::PageUp(5), false, window, cx)
        })
    });
    assert_eq!(
        handled_pgup, None,
        "PageUp must leave ordinary scrolling when no item is anchored"
    );
    assert_eq!(focused(&app, vcx), None);

    // Up starts from the visible range reported by `scroll_view_probe` rather
    // than jumping to the end of the loaded list.
    app.update(vcx, |app, _| {
        app.history.scroll_view_probe.set(Some((0, 1)));
    });
    vcx.dispatch_action(SelectionFocusOlder);
    frames(vcx);
    let picked = app.read_with(vcx, |app, _| app.chat_ui.focus.row());
    let expected = app.read_with(vcx, |app, _| {
        app.history.rows.get(1).and_then(HistoryRow::first_id)
    });
    assert_eq!(
        picked, expected,
        "Up after empty-space click must start from the visible range"
    );
}

#[gpui_kit::test]
fn the_first_messages_of_a_focused_empty_chat_take_focus(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    // Focus enters a history list that shows no messages yet (a thread,
    // topic or Saved view whose first page is still loading).
    let rows = app.update(vcx, |app, _| std::mem::take(&mut app.history.rows));
    focus_history(&app, vcx);
    let armed = app.read_with(vcx, |app, _| app.message_ui.a11y.focus.armed());
    assert!(armed.is_some());
    assert_eq!(focused(&app, vcx), None);
    // The first slice arrives: the newest message (or the one after the
    // unread bar) is focused and read out.
    app.update(vcx, |app, cx| {
        app.history.rows = rows;
        app.history_a11y_rows_changed(cx);
    });
    let expected = app.read_with(vcx, |app, _| default_focus(&a11y_items(&app.history.rows)));
    let kids = children(&app, vcx);
    assert_eq!(
        focused(&app, vcx),
        expected.and_then(|at| kids.get(at).copied())
    );
    assert!(app.read_with(vcx, |app, _| app.message_ui.a11y.focus.armed().is_none()));
}

/// The deferred focus-in runs a frame after the event: focus that left in
/// between must not leave an empty history armed for its first messages.
#[gpui_kit::test]
fn a_focus_in_that_ran_after_focus_left_arms_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, _| app.history.rows.clear());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| app.history_a11y_focus_in(window, cx));
    });
    app.read_with(vcx, |app, _| {
        assert_eq!(app.message_ui.a11y.focus, HistoryFocus::Away);
    });
}

#[gpui_kit::test]
fn new_messages_in_a_chat_that_shows_some_move_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    focus_history(&app, vcx);
    vcx.dispatch_action(HistoryToTop);
    vcx.run_until_parked();
    let before = focused(&app, vcx);
    assert!(before.is_some());
    // A rebuild (a new message arriving) leaves the focus where it was.
    app.update(vcx, |app, cx| app.history_a11y_rows_changed(cx));
    assert_eq!(focused(&app, vcx), before);
}

/// The unread bar's focus belongs to its chat: another chat opened next
/// does not start with its own bar read as focused, and Space is not
/// refused for it (sweep 10-100).
#[gpui_kit::test]
fn the_bar_focus_does_not_follow_into_another_chat(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.chat_ui.focus.set_focus(A11yFocus::Bar);
        let current = app.session().and_then(|s| s.open_chat_id());
        let other = app.session().and_then(|s| {
            s.chats
                .keys()
                .copied()
                .find(|id| Some(ChatId(*id)) != current)
        });
        if let (Some(other), Some(session)) = (other, app.demo_session.as_mut()) {
            session.open = OpenView::of(Some(ChatId(other)));
        }
        app.sync_chat_ui(cx);
        assert_eq!(
            app.chat_ui.focus.focus(),
            A11yFocus::None,
            "the new chat's own"
        );
        assert!(!app.chat_ui.focus.is_bar());
        cx.notify();
    });
}

/// Standalone view exercising `Div::skip_tab_stops` nesting and `Tab` from a
/// clicked control inside a suppressed subtree (`third_party/gpui`).
struct SkipTabStopsView {
    before: FocusHandle,
    skipped_outer: FocusHandle,
    skipped_inner: FocusHandle,
    after: FocusHandle,
}

impl Render for SkipTabStopsView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(div().id("before").track_focus(&self.before))
            .child(
                // Outer skip_tab_stops(true) must stay active even when a child
                // passes skip_tab_stops(false) or nested skip_tab_stops(true).
                div()
                    .skip_tab_stops(true)
                    .child(div().id("skipped-outer").track_focus(&self.skipped_outer))
                    .child(
                        div().skip_tab_stops(true).child(
                            div()
                                .skip_tab_stops(false)
                                .child(div().id("skipped-inner").track_focus(&self.skipped_inner)),
                        ),
                    ),
            )
            .child(div().id("after").track_focus(&self.after))
    }
}

#[gpui_kit::test]
fn skip_tab_stops_nesting_replay_and_clicked_control_inside_suppressed_subtree(
    cx: &mut TestAppContext,
) {
    // 1. Nesting & Tab from a clicked control inside a suppressed subtree.
    let handle = cx.open_window(size(px(400.), px(200.)), move |_, cx| SkipTabStopsView {
        before: cx.focus_handle().tab_stop(true),
        skipped_outer: cx.focus_handle().tab_stop(true),
        skipped_inner: cx.focus_handle().tab_stop(true),
        after: cx.focus_handle().tab_stop(true),
    });
    let view: Entity<SkipTabStopsView> = handle.entity(cx).expect("view entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, cx| {
        window.activate_window();
        window.render_frame(cx);
    });

    let (before, skipped_outer, skipped_inner, after) = view.read_with(&vcx, |v, _| {
        (
            v.before.clone(),
            v.skipped_outer.clone(),
            v.skipped_inner.clone(),
            v.after.clone(),
        )
    });

    // Forward Tab from `before` skips both suppressed descendants and lands on `after`.
    vcx.update(|window, cx| window.focus(&before, cx));
    vcx.update(|window, cx| window.focus_next(cx));
    assert!(vcx.update(|window, _| after.is_focused(window)));

    // Reverse Shift+Tab from `after` skips back to `before`.
    vcx.update(|window, cx| window.focus_prev(cx));
    assert!(vcx.update(|window, _| before.is_focused(window)));

    // Focusing a control inside the suppressed subtree (as by mouse click) still
    // lets `Tab` find its position via `by_id` and advance to `after`, and
    // `Shift+Tab` step back to `before`.
    vcx.update(|window, cx| window.focus(&skipped_inner, cx));
    assert!(vcx.update(|window, _| skipped_inner.is_focused(window)));
    vcx.update(|window, cx| window.focus_next(cx));
    assert!(vcx.update(|window, _| after.is_focused(window)));

    vcx.update(|window, cx| window.focus(&skipped_outer, cx));
    vcx.update(|window, cx| window.focus_prev(cx));
    assert!(vcx.update(|window, _| before.is_focused(window)));

    // 2. Cached `AppSlice::Conversation` replay preserves `SkipStart`/`SkipEnd`:
    // seed two rows with inline buttons; after a cached replay frame, Tab from
    // `history_focus` visits ONLY the focused row's button and never the other row's.
    let (app, mut app_vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let (msg_a, msg_b) = app.update(&mut app_vcx, |app, cx| {
        let chat = app
            .session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat");
        let session = app.demo_session.as_mut().expect("demo session");
        let (key_a, key_b) = last_two_keys(session, chat);
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        let a = hist.messages.get_mut(&key_a).expect("msg A");
        a.reply_markup = Some(inline_button("Row A Action"));
        let id_a = a.id;
        let b = hist.messages.get_mut(&key_b).expect("msg B");
        b.reply_markup = Some(inline_button("Row B Action"));
        let id_b = b.id;
        app.notify_conversation(cx);
        (id_a, id_b)
    });
    frames(&mut app_vcx);

    // Focus history via keyboard (lands on Row B), warm `set_a11y_forced(true)`,
    // then redraw only a sibling slice so `AppSlice::Conversation` replays its
    // cached TabStopMap operations (`SkipStart`/`SkipEnd`) without rebuilding.
    focus_history_keyboard(&app, &mut app_vcx);
    assert_eq!(
        app.read_with(&app_vcx, |app, _| app.chat_ui.focus.row()),
        Some(msg_b)
    );
    let _ = draw_a11y_tree(&mut app_vcx);
    frames(&mut app_vcx);
    let _ = crate::ui::frame_clock::take_slice_renders();
    app.update(&mut app_vcx, |app, cx| app.notify_composer(cx));
    app_vcx.update(|window, cx| window.draw(cx).clear(cx));
    let renders = crate::ui::frame_clock::take_slice_renders();
    assert!(
        !renders.contains_key("conversation"),
        "AppSlice::Conversation must replay from cache (exercising TabStopMap::replay): {renders:?}"
    );
    assert!(
        renders.contains_key("composer"),
        "expected sibling composer slice to redraw on the replay frame: {renders:?}"
    );

    // Tab forward from history_focus: visits Row B's inner button, then leaves
    // `history_focus` directly (never entering Row A's button).
    let mut visited_labels = Vec::new();
    for _ in 0..8 {
        app_vcx.update(|window, cx| window.focus_next(cx));
        let tree = draw_a11y_tree(&mut app_vcx);
        if let Some(label) = tree
            .focus
            .and_then(|id| find_node(&tree, id))
            .and_then(|n| n.label.clone())
        {
            visited_labels.push(label);
        }
        let still_in_history = app_vcx.update(|window, cx| {
            app.read(cx)
                .message_ui
                .history_focus
                .contains_focused(window, cx)
        });
        if !still_in_history {
            break;
        }
    }
    assert!(
        visited_labels.iter().any(|l| l.contains("Row B Action")),
        "expected active row B's button in Tab cycle, got {visited_labels:?}"
    );
    assert!(
        !visited_labels.iter().any(|l| l.contains("Row A Action")),
        "neighbour row A ({msg_a:?}) button must stay skipped on cached slice replay, got {visited_labels:?}"
    );
}

#[gpui_kit::test]
fn tab_order_floating_and_classic_walk_header_history_active_row_composer_info_panel(
    cx: &mut TestAppContext,
) {
    for layout in [LayoutStyle::Floating, LayoutStyle::Classic] {
        let (app, mut vcx) = new_app_with_layout(cx, layout, false);
        let (chat, msg_a, msg_b) = app.update(&mut vcx, |app, cx| {
            let chat = app
                .session()
                .and_then(|s| s.open_chat_id())
                .expect("open chat");
            let session = app.demo_session.as_mut().expect("demo session");
            let (key_a, key_b) = last_two_keys(session, chat);
            let hist = session.histories.get_mut(&chat.0).expect("chat history");
            let a = hist.messages.get_mut(&key_a).expect("msg A");
            a.reply_markup = Some(inline_button("Older Row Button"));
            a.extras.summary_language = Some("en".to_string());
            let id_a = a.id;
            let b = hist.messages.get_mut(&key_b).expect("msg B");
            b.reply_markup = Some(inline_button("Active Row Button"));
            b.extras.summary_language = Some("en".to_string());
            let id_b = b.id;
            app.notify_conversation(cx);
            (chat, id_a, id_b)
        });
        // Open InfoPanel so Floating's `Header -> History -> Composer -> InfoPanel`
        // order is verified end-to-end.
        vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let target = app
                    .session()
                    .and_then(|s| s.chats.get(&chat.0))
                    .and_then(|c| match c.kind {
                        quill::telegram::envelope::ChatKind::Private { user_id } => {
                            Some(InfoPanelTarget::User(user_id.0))
                        }
                        quill::telegram::envelope::ChatKind::Supergroup {
                            supergroup_id, ..
                        } => Some(InfoPanelTarget::Supergroup(supergroup_id)),
                        quill::telegram::envelope::ChatKind::BasicGroup { basic_group_id } => {
                            Some(InfoPanelTarget::BasicGroup(basic_group_id))
                        }
                        quill::telegram::envelope::ChatKind::Secret { user_id, .. } => {
                            Some(InfoPanelTarget::User(user_id.0))
                        }
                        quill::telegram::envelope::ChatKind::Unknown => None,
                    })
                    .unwrap_or(InfoPanelTarget::SavedMessages);
                app.open_info_panel_target(target, window, cx);
            });
        });
        frames(&mut vcx);

        focus_history_keyboard(&app, &mut vcx);
        assert_eq!(
            app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
            Some(msg_b)
        );

        // 1. Shift+Tab from `history_focus` lands in the Header (never on a
        //    phantom `tab_group` div without a role/label).
        vcx.update(|window, cx| window.focus_prev(cx));
        let prev_tree = draw_a11y_tree(&mut vcx);
        let header_node = prev_tree
            .focus
            .and_then(|id| find_node(&prev_tree, id))
            .expect("focused header control before history");
        assert!(
            header_node.role != Role::GenericContainer,
            "{layout:?}: Shift+Tab before history must not land on a phantom tab_group container: {header_node:?}"
        );
        let header_handle = vcx
            .update(|window, cx| window.focused(cx))
            .expect("header handle");

        // 2. Tab forward from Header -> History -> Active Row Button -> Composer -> InfoPanel.
        vcx.update(|window, cx| window.focus_next(cx));
        let history_handle = app.read_with(&vcx, |app, _| app.message_ui.history_focus.clone());
        assert!(
            vcx.update(|window, _| history_handle.is_focused(window)),
            "{layout:?}: Tab from last header control must land directly on history_focus"
        );
        frames(&mut vcx);

        let composer_handle = app.read_with(&vcx, |app, cx| app.composer.focus_handle(cx));
        let mut saw_active_btn = false;
        let mut saw_older_btn = false;
        let mut saw_corner_summary = false;
        let mut reached_composer = false;
        let mut saw_phantom = false;
        for _ in 0..20 {
            vcx.update(|window, cx| window.focus_next(cx));
            let tree = draw_a11y_tree(&mut vcx);
            if let Some(node) = tree.focus.and_then(|id| find_node(&tree, id)) {
                if node.role == Role::GenericContainer && node.label.is_none() {
                    saw_phantom = true;
                }
                if let Some(label) = node.label.as_deref() {
                    if label.contains("Active Row Button") {
                        saw_active_btn = true;
                    }
                    if label.contains("Older Row Button") {
                        saw_older_btn = true;
                    }
                    if label == quill::lang::tr(quill::lang::keys::Q_SUMMARIZE_POST) {
                        saw_corner_summary = true;
                    }
                }
            }
            if vcx.update(|window, _| composer_handle.is_focused(window)) {
                reached_composer = true;
                break;
            }
        }
        assert!(
            !saw_phantom,
            "{layout:?}: no phantom tab_group containers in Tab sequence"
        );
        assert!(
            saw_active_btn,
            "{layout:?}: Tab from history must visit the active row's button"
        );
        assert!(
            !saw_older_btn,
            "{layout:?}: Tab must skip neighbouring row ({msg_a:?}) controls"
        );
        assert!(
            !saw_corner_summary,
            "{layout:?}: hover CornerActions must stay excluded from Tab"
        );
        assert!(
            reached_composer,
            "{layout:?}: Tab after history must reach the composer"
        );

        // 3. Continuing Tab past Composer reaches InfoPanel (not jumping back to
        //    Header before InfoPanel in Floating mode).
        let mut reached_info_panel_before_header = false;
        for _ in 0..30 {
            vcx.update(|window, cx| window.focus_next(cx));
            let focused_now = vcx.update(|window, cx| window.focused(cx));
            if focused_now == Some(header_handle.clone())
                || vcx.update(|window, _| history_handle.is_focused(window))
            {
                break;
            }
            let tree = draw_a11y_tree(&mut vcx);
            if let Some(focus_id) = tree.focus {
                let in_panels = tree.nodes.iter().any(|n| {
                    n.role == Role::Group
                        && n.bounds.is_some_and(|b| b.origin.x > px(700.))
                        && subtree_ids(&tree, n.id).contains(&focus_id)
                });
                if in_panels {
                    reached_info_panel_before_header = true;
                    break;
                }
            }
        }
        assert!(
            reached_info_panel_before_header,
            "{layout:?}: Tab past Composer must visit InfoPanel before wrapping to Header/History"
        );

        // 4. Reverse Shift+Tab from Composer skips active row controls while
        //    focus is outside history and returns via any visible jump buttons
        //    directly to `history_focus`.
        vcx.update(|window, cx| window.focus(&composer_handle, cx));
        frames(&mut vcx);
        let mut returned_to_history = false;
        let mut saw_row_btn_reverse = false;
        for _ in 0..20 {
            vcx.update(|window, cx| window.focus_prev(cx));
            if vcx.update(|window, _| history_handle.is_focused(window)) {
                returned_to_history = true;
                break;
            }
            let tree = draw_a11y_tree(&mut vcx);
            if tree
                .focus
                .and_then(|id| find_node(&tree, id))
                .and_then(|n| n.label.as_deref())
                .is_some_and(|l| l.contains("Active Row Button"))
            {
                saw_row_btn_reverse = true;
            }
        }
        assert!(
            !saw_row_btn_reverse,
            "{layout:?}: Shift+Tab from Composer must land on history_focus rather than active row's inner button"
        );
        assert!(
            returned_to_history,
            "{layout:?}: Shift+Tab from Composer must return to history_focus"
        );
    }
}

#[gpui_kit::test]
fn left_click_anchors_row_quietly_while_right_click_leaves_focus_unchanged(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let (msg_a, msg_b) = app.update(&mut vcx, |app, cx| {
        let chat = app
            .session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat");
        let session = app.demo_session.as_mut().expect("demo session");
        let (key_a, key_b) = last_two_keys(session, chat);
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        let a = hist.messages.get_mut(&key_a).expect("msg A");
        a.reply_markup = Some(inline_button("Click Target A"));
        let id_a = a.id;
        let b = hist.messages.get_mut(&key_b).expect("msg B");
        b.reply_markup = Some(inline_button("Click Target B"));
        let id_b = b.id;
        app.notify_conversation(cx);
        (id_a, id_b)
    });
    frames(&mut vcx);

    // Keyboard focus starts on msg_b.
    focus_history_keyboard(&app, &mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(msg_b)
    );

    // Find painted bounds of row A from `hit_rows`.
    let row_a_point = app.read_with(&vcx, |app, _| {
        let ix = app
            .history
            .rows
            .iter()
            .position(|r| r.contains(msg_a))
            .expect("row A index");
        app.history
            .hit_rows
            .try_borrow()
            .ok()
            .and_then(|hits| hits.iter().find(|(i, _)| *i == ix).map(|(_, b)| b.center()))
            .expect("row A painted bounds")
    });

    // Right-click on row A must NOT change `chat_ui.focus`.
    vcx.simulate_mouse_down(row_a_point, MouseButton::Right, Modifiers::default());
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(msg_b),
        "right-click must not anchor focus onto row A"
    );
    vcx.simulate_keystrokes("escape");
    frames(&mut vcx);

    // Left-click on row A quietly anchors `chat_ui.focus = Row(msg_a)` without
    // showing the keyboard focus ring (`last_input_was_keyboard() == false`).
    vcx.simulate_mouse_down(row_a_point, MouseButton::Left, Modifiers::default());
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(msg_a),
        "left-click must quietly anchor focus onto row A"
    );
    let ring_visible = vcx.update(|window, cx| app.read(cx).history_focus_visible(window));
    assert!(
        !ring_visible,
        "left-click must not show the keyboard focus ring"
    );

    // Subsequent Tab from history_focus walks row A's control (not row B's).
    let history_handle = app.read_with(&vcx, |app, _| app.message_ui.history_focus.clone());
    vcx.update(|window, cx| window.focus(&history_handle, cx));
    frames(&mut vcx);
    vcx.update(|window, cx| window.focus_next(cx));
    let tree = draw_a11y_tree(&mut vcx);
    let label = tree
        .focus
        .and_then(|id| find_node(&tree, id))
        .and_then(|n| n.label.clone())
        .unwrap_or_default();
    assert!(
        label.contains("Click Target A"),
        "Tab after left-clicking row A must visit row A's button, got {label:?}"
    );

    // Down from row A steps directly to row B (and returns focus to history_focus).
    vcx.dispatch_action(SelectionFocusNewer);
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(msg_b)
    );
    assert!(vcx.update(|window, _| history_handle.is_focused(window)));
}

#[gpui_kit::test]
fn arrows_walk_messages_days_unread_bar_inner_return_day_jump_and_inner_space(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let chat = app.update(&mut vcx, |app, cx| {
        let chat = app
            .session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat");
        let session = app.demo_session.as_mut().expect("demo session");
        let keys: Vec<i64> = session
            .histories
            .get(&chat.0)
            .expect("chat history")
            .messages
            .keys()
            .copied()
            .collect();
        assert!(keys.len() >= 3);
        let first_k = keys[0];
        let prev_k = keys[keys.len() - 2];
        let last_k = keys[keys.len() - 1];
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        // Separate dates across days and place an unread divider before the last message.
        if let Some(m) = hist.messages.get_mut(&first_k) {
            m.date = 1_700_000_000;
        }
        let prev_id = {
            let m = hist.messages.get_mut(&prev_k).expect("prev msg");
            m.date = 1_700_200_000;
            m.id
        };
        if let Some(m) = hist.messages.get_mut(&last_k) {
            m.date = 1_700_200_100;
            m.is_outgoing = false;
            m.reply_markup = Some(inline_button("Inner Action"));
        }
        hist.unread_open = UnreadOpen::Bar(prev_id);
        if let Some(chat_entry) = session.chats.get_mut(&chat.0) {
            chat_entry.last_read_inbox_message_id = prev_id;
            chat_entry.unread_count = 1;
        }
        app.notify_conversation(cx);
        chat
    });
    frames(&mut vcx);

    focus_history_keyboard(&app, &mut vcx);
    let items = app.read_with(&vcx, |app, _| a11y_items(&app.history.rows));
    assert!(
        items.iter().any(|i| matches!(i, A11yItem::Day(_)))
            && items.iter().any(|i| matches!(i, A11yItem::Bar(_))),
        "test setup must include both day separator and unread bar: {items:?}"
    );

    let history_handle = app.read_with(&vcx, |app, _| app.message_ui.history_focus.clone());

    // Tab into the newest message's inner button.
    vcx.update(|window, cx| window.focus_next(cx));
    assert!(
        vcx.update(|window, cx| {
            !history_handle.is_focused(window) && history_handle.contains_focused(window, cx)
        }),
        "Tab must enter the inner button inside the focused row"
    );

    // Space on the inner button must NOT trigger history_key_down (no selection
    // started, focus stays inside the row's button).
    press_key(&mut vcx, "space");
    assert!(
        !app.read_with(&vcx, |app, _| app.selecting_in(chat)),
        "Space on inner button must not toggle history selection"
    );

    // Up from the inner button returns focus to `history_focus` and steps onto
    // the unread bar above the newest message.
    vcx.dispatch_action(SelectionFocusOlder);
    frames(&mut vcx);
    assert!(
        vcx.update(|window, _| history_handle.is_focused(window)),
        "Up from inner button must return focus to history_focus"
    );
    assert!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.is_bar()),
        "Up from first unread message must land on the unread bar"
    );

    // Keep stepping Up until we land on a Day separator.
    let mut hit_day = false;
    for _ in 0..items.len() {
        vcx.dispatch_action(SelectionFocusOlder);
        frames(&mut vcx);
        if app.read_with(&vcx, |app, _| app.chat_ui.focus.day().is_some()) {
            hit_day = true;
            break;
        }
    }
    assert!(hit_day, "Up must walk onto a day separator");

    // Enter on a focused day separator opens the Jump to date calendar.
    press_key(&mut vcx, "enter");
    assert!(
        app.read_with(&vcx, |app, _| {
            app.session()
                .is_some_and(|s| s.search.history_calendar.is_some())
        }),
        "Enter on a focused day separator must open the jump-to-date calendar"
    );
    // Close calendar and verify End jumps back to the real last item.
    app.update(&mut vcx, |app, cx| app.close_jump_date_ui(cx));
    frames(&mut vcx);
    focus_history_keyboard(&app, &mut vcx);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let _ = app.history_a11y_key(A11yKey::End, false, window, cx);
        });
    });
    frames(&mut vcx);
    let last_msg = app.read_with(&vcx, |app, _| {
        app.history.rows.last().and_then(HistoryRow::first_id)
    });
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        last_msg,
        "End must focus the last message row"
    );
}

#[gpui_kit::test]
fn a11y_tree_has_strict_list_items_positions_and_clears_active_descendant_on_blur(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    // Make `session.history_has_newer(chat)` genuinely true so `jump-to-latest`
    // renders and we can strictly assert it sits outside `Role::List`.
    app.update(&mut vcx, |app, cx| {
        let chat = app
            .session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat");
        if let Some(session) = app.demo_session.as_mut() {
            session.history_pruning = Default::default();
            if let Some(entry) = session.chats.get_mut(&chat.0) {
                entry.unread_count = 0;
            }
            if let Some(hist) = session.histories.get_mut(&chat.0)
                && let Some(last_id) = hist.messages.keys().next_back().copied()
            {
                hist.messages.remove(&last_id);
            }
            assert!(
                session.history_has_newer(chat),
                "popping the newest message must leave chat.last_message ahead of history window"
            );
        }
        app.notify_conversation(cx);
    });
    frames(&mut vcx);
    vcx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    frames(&mut vcx);

    focus_history_keyboard(&app, &mut vcx);
    let tree = draw_a11y_tree(&mut vcx);
    let list = find_history_list(&tree);
    let expected_total = app.read_with(&vcx, |app, _| a11y_items(&app.history.rows).len());
    assert_eq!(list.size_of_set, Some(expected_total));

    let list_descendants = subtree_ids(&tree, list.id);
    let list_items: Vec<&A11yNodeSnapshot> = list_descendants
        .iter()
        .filter_map(|id| find_node(&tree, *id))
        .filter(|node| node.role == Role::ListItem)
        .collect();
    assert!(
        !list_items.is_empty(),
        "visible Role::ListItem nodes must exist inside the history Role::List"
    );
    for item in &list_items {
        assert!(
            item.label.as_deref().is_some_and(|l| !l.trim().is_empty()),
            "every ListItem must have a non-empty accessible name: {item:?}"
        );
        assert!(
            item.position_in_set.is_some_and(|p| p < expected_total),
            "ListItem position_in_set must be 0-based within 0..{expected_total}: {item:?}"
        );
    }

    // No nested Role::Log inside the history Role::List.
    let nested_logs = list_descendants
        .iter()
        .filter_map(|id| find_node(&tree, *id))
        .filter(|n| n.role == Role::Log)
        .count();
    assert_eq!(
        nested_logs, 0,
        "history Role::List must not contain a nested Role::Log"
    );

    // `jump-to-latest` button must be rendered and must NOT be a descendant of Role::List.
    let jump_label = quill::lang::tr(quill::lang::keys::Q_CHAT_JUMP_TO_BOTTOM_2);
    let jump_node = tree
        .nodes
        .iter()
        .find(|n| n.label.as_deref() == Some(jump_label))
        .expect("jump-to-latest button must be rendered when history_has_newer is true");
    assert!(
        !list_descendants.contains(&jump_node.id),
        "jump-to-latest must sit outside Role::List"
    );

    // Active descendant points to a ListItem while `history_focus` is directly focused.
    let active_id = tree
        .active_descendant
        .expect("focused history must publish active_descendant");
    let active_node = find_node(&tree, active_id).expect("active_descendant node");
    assert_eq!(active_node.role, Role::ListItem);
    assert!(list_descendants.contains(&active_id));

    // Moving focus away (e.g. to composer) clears `active_descendant`.
    let composer_handle = app.read_with(&vcx, |app, cx| app.composer.focus_handle(cx));
    vcx.update(|window, cx| window.focus(&composer_handle, cx));
    frames(&mut vcx);
    let blurred_tree = draw_a11y_tree(&mut vcx);
    assert!(
        blurred_tree
            .active_descendant
            .is_none_or(|id| !list_descendants.contains(&id)),
        "focus_out from history must clear the history active_descendant"
    );
}

#[gpui_kit::test]
fn shift_f10_opens_message_menu_with_summary_only_when_offered_and_noops_on_dividers(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let (chat, plain_id, summary_id) = app.update(&mut vcx, |app, cx| {
        let chat = app
            .session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat");
        let session = app.demo_session.as_mut().expect("demo session");
        let (key_a, key_b) = last_two_keys(session, chat);
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        let a = hist.messages.get_mut(&key_a).expect("plain msg");
        a.extras.summary_language = None;
        let plain = a.id;
        let b = hist.messages.get_mut(&key_b).expect("summary msg");
        b.extras.summary_language = Some("en".to_string());
        let summ = b.id;
        app.notify_conversation(cx);
        (chat, plain, summ)
    });
    frames(&mut vcx);

    let summarize_label = quill::lang::tr(quill::lang::keys::Q_SUMMARIZE_POST);
    let show_original_label = quill::lang::tr(quill::lang::keys::TRANSLATE_SHOW_ORIGINAL);

    // 1. Focused message WITH `offers_summary` -> ShowContextMenu opens menu with "Summarize Post".
    focus_history_keyboard(&app, &mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(summary_id)
    );
    vcx.dispatch_action(ShowContextMenu);
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.context_menu_open()));
    let tree = draw_a11y_tree(&mut vcx);
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.label.as_deref() == Some(summarize_label)),
        "message menu must include Summarize Post when offers_summary is true"
    );
    vcx.simulate_keystrokes("escape");
    frames(&mut vcx);
    assert!(!app.read_with(&vcx, |app, _| app.context_menu_open()));

    // 2. When summary is already shown, menu offers "Show Original".
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.messages.summaries.entries.insert(
                quill::ids::ChatMessage::new(chat, summary_id),
                MessageSummary::Shown(SummaryText {
                    text: "Short summary".to_string(),
                    entities: Vec::new(),
                    language: None,
                }),
            );
        }
        app.notify_conversation(cx);
    });
    frames(&mut vcx);
    focus_history_keyboard(&app, &mut vcx);
    vcx.dispatch_action(ShowContextMenu);
    frames(&mut vcx);
    let tree_shown = draw_a11y_tree(&mut vcx);
    assert!(
        tree_shown
            .nodes
            .iter()
            .any(|n| n.label.as_deref() == Some(show_original_label)),
        "message menu must offer Show Original when summary is shown"
    );
    vcx.simulate_keystrokes("escape");
    frames(&mut vcx);

    // 3. Focused message WITHOUT `offers_summary` -> menu opens WITHOUT Summarize Post.
    focus_history_keyboard(&app, &mut vcx);
    vcx.dispatch_action(SelectionFocusOlder);
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(plain_id)
    );
    vcx.dispatch_action(ShowContextMenu);
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.context_menu_open()));
    let tree_plain = draw_a11y_tree(&mut vcx);
    assert!(
        !tree_plain
            .nodes
            .iter()
            .any(|n| n.label.as_deref() == Some(summarize_label)),
        "message menu must NOT include Summarize Post when offers_summary is false"
    );
    vcx.simulate_keystrokes("escape");
    frames(&mut vcx);

    // 4. Focused day separator -> ShowContextMenu is a clean no-op.
    focus_history_keyboard(&app, &mut vcx);
    vcx.dispatch_action(HistoryToTop);
    frames(&mut vcx);
    assert!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.day().is_some()),
        "Home lands on the top day separator"
    );
    vcx.dispatch_action(ShowContextMenu);
    frames(&mut vcx);
    assert!(
        !app.read_with(&vcx, |app, _| app.context_menu_open()),
        "ShowContextMenu on a day separator must be a clean no-op"
    );
}

#[gpui_kit::test]
fn accesskit_actions_focus_scroll_click_and_respect_overlay_lock_and_menu_blocks(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let tree = draw_a11y_tree(&mut vcx);
    let list = find_history_list(&tree);
    let list_descendants = subtree_ids(&tree, list.id);
    let list_items: Vec<&A11yNodeSnapshot> = list_descendants
        .iter()
        .filter_map(|id| find_node(&tree, *id))
        .filter(|n| n.role == Role::ListItem)
        .collect();
    let day_node = list_items
        .iter()
        .find(|n| n.position_in_set == Some(0))
        .expect("top day separator ListItem (position 0)")
        .id;
    let msg_node = list_items
        .iter()
        .find(|n| n.position_in_set == Some(1))
        .expect("first message ListItem (position 1)")
        .id;

    // 1. Action::Focus on a message ListItem focuses `history_focus` and updates cursor.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(msg_node, AccessibleAction::Focus, None, cx);
    });
    frames(&mut vcx);
    let history_handle = app.read_with(&vcx, |app, _| app.message_ui.history_focus.clone());
    assert!(vcx.update(|window, _| history_handle.is_focused(window)));
    let msg_focus = app.read_with(&vcx, |app, _| app.chat_ui.focus.focus());
    assert!(matches!(msg_focus, A11yFocus::Row(_)));

    // 2. Action::ScrollIntoView succeeds cleanly without moving focus away.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(day_node, AccessibleAction::ScrollIntoView, None, cx);
    });
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.focus()),
        msg_focus
    );

    // 3. Action::Click on the day separator opens jump-to-date calendar.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(day_node, AccessibleAction::Click, None, cx);
    });
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| {
        app.session()
            .is_some_and(|s| s.search.history_calendar.is_some())
    }));

    // 4. While a blocking overlay (jump-to-date modal) is open, Action::Focus on
    //    the day separator is blocked.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(day_node, AccessibleAction::Focus, None, cx);
    });
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.focus()),
        msg_focus,
        "blocking overlay must block AccessKit Focus on history items"
    );
    app.update(&mut vcx, |app, cx| app.close_jump_date_ui(cx));
    frames(&mut vcx);

    // 5. While context menu is open, Action::Focus is blocked.
    focus_history_keyboard(&app, &mut vcx);
    vcx.dispatch_action(ShowContextMenu);
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.context_menu_open()));
    let before_menu = app.read_with(&vcx, |app, _| app.chat_ui.focus.focus());
    vcx.update(|window, cx| {
        window.simulate_a11y_action(day_node, AccessibleAction::Focus, None, cx);
    });
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.focus()),
        before_menu,
        "open context menu must block AccessKit Focus on history items"
    );
    vcx.simulate_keystrokes("escape");
    frames(&mut vcx);

    // 6. While passcode lock screen is active, Action::Focus is blocked.
    app.update(&mut vcx, |app, cx| {
        app.account.passcode.force_locked(true);
        cx.notify();
    });
    frames(&mut vcx);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(day_node, AccessibleAction::Focus, None, cx);
    });
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.focus()),
        before_menu,
        "passcode lock must block AccessKit Focus on history items"
    );
}

#[gpui_kit::test]
fn empty_loading_and_failed_chats_arm_without_stale_rows_and_keep_retry_outside_list(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let current = app
        .read_with(&vcx, |app, _| app.session().and_then(|s| s.open_chat_id()))
        .expect("open chat");
    let other = app
        .read_with(&vcx, |app, _| {
            app.session().and_then(|s| {
                s.chats
                    .keys()
                    .copied()
                    .find(|id| ChatId(*id) != current)
                    .map(ChatId)
            })
        })
        .expect("another chat");

    // Switch to `other` whose history is empty and failed to load (leaving old
    // `history.rows` populated in memory until the next render to test stale guard).
    let sample_msg = app.update(&mut vcx, |app, cx| {
        let mut msg = app
            .demo_session
            .as_ref()
            .and_then(|s| s.histories.get(&current.0))
            .and_then(|h| h.messages.values().next().cloned())
            .expect("sample message from current chat");
        msg.chat_id = other;
        msg.id = MessageId(9001);
        if let Some(session) = app.demo_session.as_mut() {
            let hist = session.histories.entry(other.0).or_default();
            hist.messages.clear();
            hist.fail_load();
            session.open = OpenView::of(Some(other));
        }
        app.sync_chat_ui(cx);
        cx.notify();
        msg
    });

    // Even before rendering the new chat, `current_history_rows()` must NOT
    // leak stale rows from `current`!
    assert!(
        app.read_with(&vcx, |app, _| app.current_history_rows().is_empty()),
        "current_history_rows must never return stale rows from the previous chat"
    );

    // Render the load-failed placeholder and focus history -> arms `ArmedForFirst(other)`.
    frames(&mut vcx);
    focus_history_keyboard(&app, &mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.message_ui.a11y.focus),
        HistoryFocus::ArmedForFirst(other)
    );

    // Inspect the AccessKit tree: empty `Role::List` with `size_of_set == Some(0)`
    // and non-empty `description`, and the Retry button sits OUTSIDE `Role::List`.
    let tree = draw_a11y_tree(&mut vcx);
    let list = find_history_list(&tree);
    assert_eq!(list.size_of_set, Some(0));
    assert!(
        list.description
            .as_deref()
            .is_some_and(|d| !d.trim().is_empty()),
        "empty/failed placeholder Role::List must carry aria_description"
    );
    let list_descendants = subtree_ids(&tree, list.id);
    let retry_label = quill::lang::tr(quill::lang::keys::Q_CHAT_RETRY);
    let retry_btn = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(retry_label))
        .expect("Retry button in load-failed pane");
    assert!(
        !list_descendants.contains(&retry_btn.id),
        "Retry button must be a sibling outside Role::List, never a child of Role::List"
    );

    // Now deliver `other`'s first message while `history_focus` is still armed
    // (with `rows_key` still referencing the previous chat until
    // `history_message_list` returns): `ArmedForFirst(other)` must disarm and
    // focus `other`'s default message.
    let delivered_id = sample_msg.id;
    app.update(&mut vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let hist = session.histories.entry(other.0).or_default();
            hist.clear_load_failed();
            hist.messages.insert(delivered_id.0, sample_msg);
        }
        app.notify_conversation(cx);
        cx.notify();
    });
    frames(&mut vcx);
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(delivered_id),
        "delivering first messages to an armed new chat must focus its default message"
    );
    assert_eq!(
        app.read_with(&vcx, |app, _| app.message_ui.a11y.focus),
        HistoryFocus::Focused,
        "ArmedForFirst must transition to Focused once messages arrive"
    );
}

#[gpui_kit::test]
fn secondary_chat_window_supports_history_focus_navigation_and_keyboard_home(
    cx: &mut TestAppContext,
) {
    quill::lang::isolate_thread();
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let main_handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let main: AnyWindowHandle = main_handle.into();
    cx.update_window(main, |_, window, cx| {
        window.activate_window();
        for _ in 0..2 {
            window.render_frame(cx);
        }
    })
    .unwrap();
    cx.run_until_parked();

    // Open another populated chat in a secondary window (`ChatWindowView`) so
    // main and secondary windows hold distinct chats simultaneously.
    let chat = app.read_with(cx, |app, _| {
        let main_open = app.session().and_then(|s| s.open_chat_id());
        app.session()
            .and_then(|s| {
                s.histories.iter().find_map(|(&id, hist)| {
                    (Some(ChatId(id)) != main_open && !hist.messages.is_empty())
                        .then_some(ChatId(id))
                })
            })
            .expect("another populated chat in demo")
    });
    cx.update_window(main, |_, window, cx| {
        app.update(cx, |app, cx| app.open_chat_in_new_window(chat, window, cx));
    })
    .unwrap();
    cx.run_until_parked();

    let secondary = cx
        .windows()
        .into_iter()
        .find(|w| *w != main)
        .expect("secondary chat window");

    cx.update_window(secondary, |_, window, cx| {
        window.activate_window();
        for _ in 0..3 {
            window.render_frame(cx);
        }
    })
    .unwrap();
    cx.run_until_parked();

    // Verify secondary window's own history_focus is distinct from main window's,
    // is a tab stop, and arrow navigation updates its own ChatUi::focus without
    // touching the main window's ChatUi::focus.
    app.update(cx, |app, _| app.set_window_scope(None));
    let main_history_focus = app.read_with(cx, |app, _| app.message_ui.history_focus.clone());
    let mut sec_vcx = VisualTestContext::from_window(secondary, cx);
    sec_vcx.simulate_keystrokes("tab");
    frames(&mut sec_vcx);

    let (secondary_history_focus, secondary_composer_focus) = app
        .update(&mut sec_vcx, |app, cx| {
            app.in_window_scope(Some(chat), cx, |app, cx| {
                (
                    app.message_ui.history_focus.clone(),
                    app.composer.focus_handle(cx),
                )
            })
        })
        .expect("secondary window scope");
    assert_ne!(
        secondary_history_focus, main_history_focus,
        "secondary chat window must have its own history_focus"
    );

    sec_vcx.update(|window, cx| {
        window.activate_window();
        window.focus(&secondary_history_focus, cx);
    });
    frames(&mut sec_vcx);

    sec_vcx.dispatch_action(SelectionFocusOlder);
    frames(&mut sec_vcx);

    let (sec_focus, main_focus) = app.update(&mut sec_vcx, |app, cx| {
        app.set_window_scope(None);
        let main_focus = app.chat_ui.focus.focus();
        let sec_focus = app
            .in_window_scope(Some(chat), cx, |app, _| app.chat_ui.focus.focus())
            .expect("secondary window scope");
        (sec_focus, main_focus)
    });
    assert_ne!(
        sec_focus,
        A11yFocus::None,
        "Up in secondary chat window must focus a history item in that window"
    );
    assert_eq!(
        main_focus,
        A11yFocus::None,
        "navigating in secondary chat window must not mutate the main window's focus"
    );

    // Dropping a focused ephemeral handle triggers `on_focus_lost` so
    // `KeyboardHome` restores focus to the secondary window's own composer or
    // history handle (not merely the fallback home anchor or main window's handle).
    sec_vcx.update(|window, cx| {
        let ephemeral = cx.focus_handle();
        window.focus(&ephemeral, cx);
        drop(ephemeral);
        window.render_frame(cx);
    });
    frames(&mut sec_vcx);
    let restored = sec_vcx.update(|window, cx| window.focused(cx));
    assert!(
        restored.as_ref() == Some(&secondary_composer_focus)
            || restored.as_ref() == Some(&secondary_history_focus),
        "KeyboardHome in secondary chat window must restore focus to secondary composer or history, got {restored:?}"
    );
}

#[gpui_kit::test]
fn multi_select_arrows_stay_on_selectable_rows_and_space_never_opens_jump_date(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let chat = app.update(&mut vcx, |app, cx| {
        let chat = app
            .session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat");
        let session = app.demo_session.as_mut().expect("demo session");
        let keys: Vec<i64> = session
            .histories
            .get(&chat.0)
            .expect("chat history")
            .messages
            .keys()
            .copied()
            .collect();
        assert!(keys.len() >= 3);
        let first_k = keys[0];
        let prev_k = keys[keys.len() - 2];
        let last_k = keys[keys.len() - 1];
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        if let Some(m) = hist.messages.get_mut(&first_k) {
            m.date = 1_700_000_000;
        }
        let prev_id = {
            let m = hist.messages.get_mut(&prev_k).expect("prev msg");
            m.date = 1_700_200_000;
            m.id
        };
        if let Some(m) = hist.messages.get_mut(&last_k) {
            m.date = 1_700_200_100;
            m.is_outgoing = false;
        }
        hist.unread_open = UnreadOpen::Bar(prev_id);
        app.notify_conversation(cx);
        chat
    });
    frames(&mut vcx);

    focus_history_keyboard(&app, &mut vcx);
    let items = app.read_with(&vcx, |app, _| a11y_items(&app.history.rows));
    assert!(
        items.iter().any(|i| matches!(i, A11yItem::Day(_)))
            && items.iter().any(|i| matches!(i, A11yItem::Bar(_))),
        "chat must contain both day separator and unread bar"
    );

    // Enter multi-select mode on the focused message.
    vcx.dispatch_action(ToggleMessageSelection);
    frames(&mut vcx);
    assert!(app.read_with(&vcx, |app, _| app.selecting_in(chat)));

    // Plain Up across the entire history must skip day separators and the
    // unread bar, staying strictly on selectable message rows.
    for _ in 0..items.len() {
        vcx.dispatch_action(SelectionFocusOlder);
        frames(&mut vcx);
        let focus = app.read_with(&vcx, |app, _| app.chat_ui.focus.focus());
        assert!(
            matches!(focus, A11yFocus::Row(_)),
            "plain Up during multi-select must stay on selectable rows, got {focus:?}"
        );
    }

    // Pressing Space toggles selection and never opens Jump to date.
    let target_row = app
        .read_with(&vcx, |app, _| app.chat_ui.focus.row())
        .expect("focused row");
    let selected_before = app.read_with(&vcx, |app, _| app.selection_shown(chat, target_row));
    press_key(&mut vcx, "space");
    assert_ne!(
        app.read_with(&vcx, |app, _| app.selection_shown(chat, target_row)),
        selected_before,
        "Space during multi-select must toggle the focused row's selection"
    );
    assert!(
        app.read_with(&vcx, |app, _| {
            app.session()
                .is_none_or(|s| s.search.history_calendar.is_none())
        }),
        "Space during multi-select must never open Jump to date"
    );

    // Defense in depth: even if focus somehow rests on a Day separator while
    // multi-selecting, Space/Enter must not open Jump to date.
    app.update(&mut vcx, |app, _| {
        let day = app
            .history
            .rows
            .iter()
            .find_map(HistoryRow::day_number)
            .expect("a day number");
        app.chat_ui.focus.set_focus(A11yFocus::Day(day));
    });
    press_key(&mut vcx, "enter");
    assert!(
        app.read_with(&vcx, |app, _| {
            app.session()
                .is_none_or(|s| s.search.history_calendar.is_none())
        }),
        "Enter during multi-select must never open Jump to date"
    );
}

#[gpui_kit::test]
fn floating_unread_landing_and_row_top_keep_focused_row_below_header_pill(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-a11y-floating-unread");
    quill::lang::isolate_thread();
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1200.), px(760.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-unread-landing")),
            )
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    app.update(&mut vcx, |app, cx| {
        app.frame.sidebar.pin();
        app.set_appearance(cx, |a| a.layout = LayoutStyle::Floating);
    });
    // Render first so Floating header/composer pill heights are measured, then
    // reopen chat 11 so `LandingGoal::Bar` lands with Floating insets active.
    frames(&mut vcx);
    for chat in [ChatId(12), ChatId(11)] {
        app.update_in(&mut vcx, |app, window, cx| {
            app.select_listed_chat(chat, window, cx);
        });
        for _ in 0..6 {
            vcx.run_until_parked();
            vcx.update(|window, cx| window.render_frame(cx));
        }
        vcx.run_until_parked();
    }

    let (aim_before, readable_before, bar_before) = app.read_with(&vcx, |app, _| {
        (
            app.history.aim,
            app.history
                .viewport
                .get()
                .expect("painted viewport")
                .readable,
            app.history.hit_bar.get(),
        )
    });
    assert_eq!(
        aim_before,
        ScrollAim::Free,
        "initial unread landing should have settled before keyboard focus"
    );
    let bar_before = bar_before.expect("unread bar must be painted after landing");
    assert!(
        (bar_before.top() - readable_before.top()).abs() <= px(1.),
        "unread bar ({bar_before:?}) should land at Floating readable top ({readable_before:?})"
    );

    // Focus history via keyboard: lands on the first unread message right after
    // the unread bar without triggering a spurious scroll or dragging it behind
    // the floating header pill.
    focus_history_keyboard(&app, &mut vcx);
    let aim_right_after_focus = app.read_with(&vcx, |app, _| app.history.aim);
    assert_eq!(
        aim_right_after_focus,
        ScrollAim::Free,
        "focusing an on-screen unread-landing row must not trigger a scroll"
    );
    for _ in 0..6 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.run_until_parked();

    let (readable, focused_ix, focused_bounds, bar_after_focus) = app.read_with(&vcx, |app, _| {
        let readable = app
            .history
            .viewport
            .get()
            .expect("painted viewport")
            .readable;
        let row_id = app.chat_ui.focus.row().expect("focused unread row");
        let ix = app
            .history
            .rows
            .iter()
            .position(|r| r.contains(row_id))
            .expect("focused row index");
        let bounds = app
            .history
            .hit_rows
            .try_borrow()
            .ok()
            .and_then(|hits| hits.iter().find(|(i, _)| *i == ix).map(|(_, b)| *b));
        (readable, ix, bounds, app.history.hit_bar.get())
    });
    assert!(
        focused_ix > 0,
        "unread landing row should have older rows above it"
    );
    let bounds = focused_bounds.expect("focused unread row must be painted on screen");
    let bar_after_focus = bar_after_focus.expect("unread bar still painted after focus");
    assert!(
        bar_after_focus.top() >= readable.top() - px(1.)
            && bar_after_focus.bottom() >= readable.top() - px(1.)
            && bounds.bottom() <= readable.bottom() + px(1.),
        "focused unread row ({bounds:?}) and bar ({bar_after_focus:?}) must sit inside readable viewport ({readable:?}), not behind the floating header pill"
    );
    assert!(
        (f32::from(bar_after_focus.top()) - f32::from(bar_before.top())).abs() <= 1.,
        "focusing the unread-landing row must not shift scroll position: before={bar_before:?}, after={bar_after_focus:?}"
    );

    // Stepping Up onto the unread bar itself must also leave the scroll position
    // untouched (using `hit_bar` bounds instead of the whole combined row).
    vcx.dispatch_action(SelectionFocusOlder);
    let (focus_is_bar, aim_after_bar) =
        app.read_with(&vcx, |app, _| (app.chat_ui.focus.is_bar(), app.history.aim));
    assert!(
        focus_is_bar,
        "Up from first unread row must focus the unread bar"
    );
    assert_eq!(
        aim_after_bar,
        ScrollAim::Free,
        "focusing an on-screen unread bar must not trigger a scroll"
    );
    frames(&mut vcx);
    let bar_after_up = app
        .read_with(&vcx, |app, _| app.history.hit_bar.get())
        .expect("unread bar still painted after Up");
    assert!(
        (f32::from(bar_after_up.top()) - f32::from(bar_before.top())).abs() <= 1.,
        "stepping Up onto the unread bar must not shift scroll position: before={bar_before:?}, after={bar_after_up:?}"
    );

    // Explicitly landing on an older row (`RowTop(target_ix)` where `target_ix > 0`)
    // in Floating mode must also position that row at/below `readable.top()`,
    // backing up across `history_insets().top` so it is never trapped behind the pill.
    let target_ix = focused_ix.saturating_sub(2).max(1);
    app.update(&mut vcx, |app, cx| {
        app.scroll_row_to_view_top(target_ix, cx);
    });
    for _ in 0..8 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.run_until_parked();

    let (readable_after, target_bounds) = app.read_with(&vcx, |app, _| {
        let readable = app
            .history
            .viewport
            .get()
            .expect("painted viewport")
            .readable;
        let bounds = app
            .history
            .hit_rows
            .try_borrow()
            .ok()
            .and_then(|hits| hits.iter().find(|(i, _)| *i == target_ix).map(|(_, b)| *b));
        (readable, bounds)
    });
    let target_bounds = target_bounds.expect("RowTop target row must be painted");
    assert!(
        target_bounds.top() >= readable_after.top() - px(1.),
        "RowTop({target_ix}) in Floating mode must land below the header pill: target={target_bounds:?}, readable={readable_after:?}"
    );
}

/// The first frame that shows the history focused already holds the row's tab
/// stops: a second `Tab` arriving before the deferred focus handler ran must
/// reach the row's control, not leave the history.
#[gpui_kit::test]
fn tab_right_after_entering_the_history_reaches_the_row_s_control(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
    let last = app.update(&mut vcx, |app, cx| {
        let chat = app
            .session()
            .and_then(|s| s.open_chat_id())
            .expect("open chat");
        let session = app.demo_session.as_mut().expect("demo session");
        let (_, key) = last_two_keys(session, chat);
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        let message = hist.messages.get_mut(&key).expect("last message");
        message.reply_markup = Some(inline_button("Entry Action"));
        let id = message.id;
        app.notify_conversation(cx);
        id
    });
    frames(&mut vcx);
    // The keyboard was the last input, and focus is outside the history.
    vcx.simulate_keystrokes("tab");
    frames(&mut vcx);
    let history = app.read_with(&vcx, |app, _| app.message_ui.history_focus.clone());

    // One update: nothing deferred by the focus handlers can run inside it.
    vcx.update(|window, cx| {
        window.focus(&history, cx);
        window.draw(cx).clear(cx);
        window.focus_next(cx);
        assert!(!history.is_focused(window), "Tab moved on");
        assert!(
            history.contains_focused(window, cx),
            "to a control inside the row, not out of the history"
        );
    });
    assert_eq!(
        app.read_with(&vcx, |app, _| app.chat_ui.focus.row()),
        Some(last)
    );
}

#[gpui_kit::test]
fn clicking_spoilers_and_collapsed_quote_invalidates_conversation_and_updates_a11y_labels(
    cx: &mut TestAppContext,
) {
    use crate::ui::frame_clock::take_slice_renders;
    use quill::ids::FileId;
    use quill::lang::{keys, tr};
    use quill::state::{HistoryMessage, SendState};
    use quill::telegram::envelope::{MessageContent, PhotoContent, PhotoSizeView, TextContent};
    use quill::text::{TextEntity, TextEntityKind};

    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;

    let chat = app
        .read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id()))
        .expect("open chat");

    let make_msg = |id: i64, content: MessageContent| HistoryMessage {
        sender: None,
        id: MessageId(id),
        chat_id: chat,
        is_outgoing: false,
        date: 1_790_633_000,
        content,
        send: SendState::Delivered,
        reply_to: None,
        forward_info: None,
        extras: Default::default(),
        interaction_info: None,
        is_pinned: false,
        media_album_id: 0,
        reply_markup: None,
        self_destruct: None,
        auto_delete: None,
        author_signature: None,
        ephemeral: None,
    };

    let spoiler_id = 99_001;
    let photo_id = 99_002;
    let quote_id = 99_003;

    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        hist.messages.insert(
            spoiler_id,
            make_msg(
                spoiler_id,
                MessageContent::Text(TextContent {
                    text: "SecretWord".into(),
                    entities: vec![TextEntity {
                        utf8_start: 0,
                        utf8_end: "SecretWord".len(),
                        kind: TextEntityKind::Spoiler,
                    }],
                    animated: None,
                    link_preview: None,
                    link_preview_options: None,
                }),
            ),
        );
        hist.messages.insert(
            photo_id,
            make_msg(
                photo_id,
                MessageContent::Photo(PhotoContent {
                    caption: "PicCaption".into(),
                    caption_entities: Vec::new(),
                    show_caption_above_media: false,
                    sizes: vec![PhotoSizeView {
                        type_name: "m".into(),
                        width: 240,
                        height: 160,
                        file_id: FileId(71),
                    }],
                    is_secret: false,
                    has_spoiler: true,
                    has_stickers: false,
                    minithumbnail: None,
                }),
            ),
        );
        let quote_text = "qline1\nqline2\nqline3\nqline4";
        hist.messages.insert(
            quote_id,
            make_msg(
                quote_id,
                MessageContent::Text(TextContent {
                    text: quote_text.into(),
                    entities: vec![TextEntity {
                        utf8_start: 0,
                        utf8_end: quote_text.len(),
                        kind: TextEntityKind::ExpandableBlockQuote,
                    }],
                    animated: None,
                    link_preview: None,
                    link_preview_options: None,
                }),
            ),
        );
        app.notify_conversation(cx);
    });
    frames(vcx);

    let find_item_label = |tree: &A11yTreeSnapshot, needle: &str| -> Option<String> {
        tree.nodes
            .iter()
            .filter(|n| n.role == Role::ListItem)
            .filter_map(|n| n.label.clone())
            .find(|label| label.contains(needle))
    };

    let tree = draw_a11y_tree(vcx);
    let spoiler_item =
        find_item_label(&tree, tr(keys::MENU_FORMATTING_SPOILER)).expect("text spoiler ListItem");
    assert!(!spoiler_item.contains("SecretWord"), "{spoiler_item:?}");
    assert!(
        tree.nodes.iter().any(|n| {
            n.role == Role::Label && n.label.as_deref() == Some(tr(keys::MENU_FORMATTING_SPOILER))
        }),
        "msg-par-wrap Role::Label must mask hidden text spoiler"
    );
    assert!(
        !tree.nodes.iter().any(|n| n.role == Role::Label
            && n.label.as_deref().is_some_and(|l| l.contains("SecretWord"))),
        "hidden spoiler text must not leak into any Role::Label"
    );

    let photo_item = find_item_label(&tree, "PicCaption").expect("spoiler photo ListItem");
    assert!(
        photo_item.contains(tr(keys::SR_MESSAGE_SPOILER)),
        "{photo_item:?}"
    );

    let quote_item = find_item_label(&tree, "qline1").expect("collapsed quote ListItem");
    assert!(
        quote_item.contains(tr(keys::Q_MEDIA_A11Y_COLLAPSED)),
        "{quote_item:?}"
    );
    assert!(!quote_item.contains("qline4"), "{quote_item:?}");
    assert!(
        tree.nodes.iter().any(|n| {
            n.role == Role::Label
                && n.label
                    .as_deref()
                    .is_some_and(|l| l.contains("qline1") && !l.contains("qline4"))
        }),
        "collapsed quote msg-par-wrap must truncate at 3 lines"
    );

    // 1. Click text spoiler -> invalidates SliceKind::Conversation and updates ListItem + Role::Label.
    let spoiler_bounds = vcx
        .debug_bounds("msg-par-99001-0-0")
        .expect("text spoiler paragraph bounds");
    let _ = take_slice_renders();
    vcx.simulate_click(spoiler_bounds.center(), Modifiers::none());
    frames(vcx);
    let renders = take_slice_renders();
    assert!(
        renders.contains_key("conversation"),
        "clicking text spoiler must invalidate Conversation slice: {renders:?}"
    );
    let tree = draw_a11y_tree(vcx);
    let revealed_item =
        find_item_label(&tree, "SecretWord").expect("revealed text spoiler ListItem");
    assert!(
        !revealed_item.contains(tr(keys::MENU_FORMATTING_SPOILER)),
        "{revealed_item:?}"
    );
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Label && n.label.as_deref() == Some("SecretWord")),
        "revealed text spoiler must update msg-par-wrap Role::Label"
    );

    // 2. Click media spoiler -> invalidates SliceKind::Conversation and removes "Hidden media".
    let expected_spoiler_label = format!(
        "{}, {}",
        tr(keys::Q_MISC_REVEAL_SPOILER),
        tr(keys::IN_DLG_PHOTO)
    );
    let media_spoiler_btn = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(&expected_spoiler_label))
        .and_then(|n| n.bounds)
        .expect("media spoiler reveal button bounds");
    let _ = take_slice_renders();
    vcx.simulate_click(media_spoiler_btn.center(), Modifiers::none());
    frames(vcx);
    let renders = take_slice_renders();
    assert!(
        renders.contains_key("conversation"),
        "clicking media spoiler must invalidate Conversation slice: {renders:?}"
    );
    let tree = draw_a11y_tree(vcx);
    let revealed_photo = find_item_label(&tree, "PicCaption").expect("revealed photo ListItem");
    assert!(
        !revealed_photo.contains(tr(keys::SR_MESSAGE_SPOILER)),
        "{revealed_photo:?}"
    );

    // 3. Click "Show more" on collapsed quote -> invalidates SliceKind::Conversation and expands ListItem + Role::Label.
    let show_more_btn = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(tr(keys::Q_MISC_SHOW_MORE)))
        .and_then(|n| n.bounds)
        .expect("Show more button bounds");
    let _ = take_slice_renders();
    vcx.simulate_click(show_more_btn.center(), Modifiers::none());
    frames(vcx);
    let renders = take_slice_renders();
    assert!(
        renders.contains_key("conversation"),
        "clicking Show more must invalidate Conversation slice: {renders:?}"
    );
    let tree = draw_a11y_tree(vcx);
    let expanded_quote = find_item_label(&tree, "qline4").expect("expanded quote ListItem");
    assert!(
        !expanded_quote.contains(tr(keys::Q_MEDIA_A11Y_COLLAPSED)),
        "{expanded_quote:?}"
    );
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Label
                && n.label.as_deref().is_some_and(|l| l.contains("qline4"))),
        "expanded quote must update msg-par-wrap Role::Label"
    );
}

#[gpui_kit::test]
fn history_row_a11y_name_handles_channel_own_post_saved_messages_and_album_translation(
    cx: &mut TestAppContext,
) {
    use quill::ids::FileId;
    use quill::state::{HistoryMessage, SendState, Translation};
    use quill::telegram::envelope::{
        ChatKind, MessageContent, MessageForwardInfo, MessageOrigin, PhotoContent, PhotoSizeView,
        TextContent,
    };

    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;

    let chat = app
        .read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id()))
        .expect("open chat");

    let photo_msg = |id: i64, caption: &str| HistoryMessage {
        sender: None,
        id: MessageId(id),
        chat_id: chat,
        is_outgoing: false,
        date: 1_790_633_000,
        content: MessageContent::Photo(PhotoContent {
            caption: caption.into(),
            caption_entities: Vec::new(),
            show_caption_above_media: false,
            sizes: vec![PhotoSizeView {
                type_name: "m".into(),
                width: 240,
                height: 160,
                file_id: FileId(71),
            }],
            is_secret: false,
            has_spoiler: false,
            has_stickers: false,
            minithumbnail: None,
        }),
        send: SendState::Delivered,
        reply_to: None,
        forward_info: None,
        extras: Default::default(),
        interaction_info: None,
        is_pinned: false,
        media_album_id: 55_001,
        reply_markup: None,
        self_destruct: None,
        auto_delete: None,
        author_signature: None,
        ephemeral: None,
    };

    // 1. 2-photo album with strictly 1 caption on the second item + chat translation.
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        hist.messages.insert(901, photo_msg(901, ""));
        hist.messages.insert(902, photo_msg(902, "Bonjour"));
        session.set_chat_translated_to(chat, Some("en"));
        session.messages.translate.messages.insert(
            (chat.0, 902, "en".to_string()),
            Translation::Done {
                text: "Hello".into(),
                entities: Vec::new(),
            },
        );
        session.messages.translate.revision = session.messages.translate.revision.wrapping_add(1);
        app.notify_conversation(cx);
    });
    frames(vcx);

    let album_translated = app.read_with(vcx, |app, _| {
        let row = app
            .history
            .rows
            .iter()
            .find(|r| r.contains(MessageId(901)))
            .expect("album row");
        app.history_row_a11y_name(row)
    });
    assert!(
        album_translated.contains("Translated\n2 photos, Hello"),
        "expected Translated + translated single caption on album: {album_translated:?}"
    );

    // 2. Simultaneous AI summary + translation on that single captioned item -> AI summary wins.
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.messages.summaries.entries.insert(
            quill::ids::ChatMessage::new(chat, MessageId(902)),
            MessageSummary::Shown(SummaryText {
                text: "Short summary".into(),
                entities: Vec::new(),
                language: Some("en".into()),
            }),
        );
        session.messages.summaries.revision = session.messages.summaries.revision.wrapping_add(1);
        app.notify_conversation(cx);
    });
    frames(vcx);

    let album_summary = app.read_with(vcx, |app, _| {
        let row = app
            .history
            .rows
            .iter()
            .find(|r| r.contains(MessageId(901)))
            .expect("album row");
        app.history_row_a11y_name(row)
    });
    assert!(
        album_summary.contains("AI summary\n2 photos, Short summary"),
        "AI summary must take precedence over Translated: {album_summary:?}"
    );
    assert!(!album_summary.contains("Translated"), "{album_summary:?}");

    // 3. Saved Messages: lift forward origin without duplicate "Forwarded from" and omit "Me"/"Not seen".
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.my_user_id = Some(chat.0);
        session.users.insert(
            chat.0,
            quill::telegram::envelope::ParsedUser {
                id: chat.0,
                first_name: "Self".into(),
                ..Default::default()
            },
        );
        if let Some(c) = session.chats.get_mut(&chat.0) {
            c.kind = ChatKind::Private {
                user_id: quill::ids::UserId(chat.0),
            };
        }
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        let make_saved = |id: i64, origin: MessageOrigin, text: &str| HistoryMessage {
            sender: None,
            id: MessageId(id),
            chat_id: chat,
            is_outgoing: true,
            date: 1_790_633_000,
            content: MessageContent::Text(TextContent::plain(text)),
            send: SendState::Delivered,
            reply_to: None,
            forward_info: Some(MessageForwardInfo {
                origin,
                date: 1_790_600_000,
                source: None,
                psa_type: String::new(),
            }),
            extras: Default::default(),
            interaction_info: None,
            is_pinned: false,
            media_album_id: 0,
            reply_markup: None,
            self_destruct: None,
            auto_delete: None,
            author_signature: None,
            ephemeral: None,
        };
        hist.messages.insert(
            910,
            make_saved(
                910,
                MessageOrigin::HiddenUser {
                    sender_name: "Grace".into(),
                },
                "Saved note",
            ),
        );
        hist.messages.insert(
            911,
            make_saved(
                911,
                MessageOrigin::User {
                    user_id: quill::ids::UserId(chat.0),
                },
                "Self forward",
            ),
        );
        app.notify_conversation(cx);
    });
    frames(vcx);

    let (saved_name, self_fwd_name) = app.read_with(vcx, |app, _| {
        let find = |id| {
            let row = app
                .history
                .rows
                .iter()
                .find(|r| r.contains(MessageId(id)))
                .expect("saved row");
            app.history_row_a11y_name(row)
        };
        (find(910), find(911))
    });
    assert!(
        saved_name.starts_with("Grace\nSaved note\nSent"),
        "Saved Messages should lift forward author without duplicate: {saved_name:?}"
    );
    assert!(!saved_name.contains("Forwarded from"), "{saved_name:?}");
    assert!(!saved_name.contains("Not seen"), "{saved_name:?}");
    assert!(
        self_fwd_name.starts_with("Forwarded from Self\nSelf forward\nSent"),
        "Saved Messages self-forward must not lift as sender: {self_fwd_name:?}"
    );
    assert!(!self_fwd_name.contains("Not seen"), "{self_fwd_name:?}");

    // Inside a Saved Messages sublist, forward is not lifted and Not seen/Seen stays suppressed.
    let sublist_name = app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.threads.saved.sublist = Some(quill::state::SavedSublistView {
            topic_id: 5,
            history: Default::default(),
        });
        let row = app
            .history
            .rows
            .iter()
            .find(|r| r.contains(MessageId(910)))
            .expect("saved row");
        let name = app.history_row_a11y_name(row);
        app.demo_session
            .as_mut()
            .expect("demo session")
            .threads
            .saved
            .sublist = None;
        name
    });
    assert!(
        sublist_name.starts_with("Forwarded from Grace\nSaved note\nSent"),
        "Saved sublist must keep Forwarded from and suppress Not seen: {sublist_name:?}"
    );
    assert!(!sublist_name.contains("Not seen"), "{sublist_name:?}");
    assert!(!sublist_name.contains("Seen"), "{sublist_name:?}");

    // 4. Channel OwnPost::Incoming: chrome.outgoing == false, message.is_outgoing == true -> Sending at start, no channel title.
    app.update(vcx, |app, cx| {
        let style =
            quill::style::Style::parse(b"format: 1;\nbase: floating;\nchannel_post.own: incoming;")
                .expect("valid OwnPost::Incoming style")
                .style;
        app.appearance.style = Some(style);
        let session = app.demo_session.as_mut().expect("demo session");
        session.my_user_id = Some(1);
        if let Some(c) = session.chats.get_mut(&chat.0) {
            c.title = "News Channel".into();
            c.kind = ChatKind::Supergroup {
                supergroup_id: 42,
                is_channel: true,
            };
        }
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        hist.messages.insert(
            920,
            HistoryMessage {
                sender: Some(quill::telegram::envelope::MessageSender::Chat { chat_id: chat.0 }),
                id: MessageId(920),
                chat_id: chat,
                is_outgoing: true,
                date: 1_790_633_000,
                content: MessageContent::Text(TextContent::plain("Breaking news")),
                send: SendState::Unconfirmed,
                reply_to: None,
                forward_info: None,
                extras: Default::default(),
                interaction_info: None,
                is_pinned: false,
                media_album_id: 0,
                reply_markup: None,
                self_destruct: None,
                auto_delete: None,
                author_signature: None,
                ephemeral: None,
            },
        );
        app.notify_conversation(cx);
    });
    frames(vcx);

    let (chrome_outgoing, channel_name) = app.read_with(vcx, |app, _| {
        let row = app
            .history
            .rows
            .iter()
            .find(|r| r.contains(MessageId(920)))
            .expect("channel row");
        (row.chrome().outgoing, app.history_row_a11y_name(row))
    });
    assert!(
        !chrome_outgoing,
        "OwnPost::Incoming style must render admin channel post with chrome.outgoing == false"
    );
    assert!(
        channel_name.starts_with("Sending\nBreaking news"),
        "channel OwnPost::Incoming must still read Sending at start: {channel_name:?}"
    );
    assert!(
        !channel_name.contains("News Channel"),
        "channel posts must omit channel title: {channel_name:?}"
    );
}

/// Assert that no `Role::Button` inside `root` has a descendant with `Role::Button`.
fn assert_no_nested_buttons(tree: &A11yTreeSnapshot, root: NodeId) {
    let mut stack = vec![(root, None::<String>)];
    while let Some((id, button_ancestor)) = stack.pop() {
        let Some(node) = find_node(tree, id) else {
            continue;
        };
        let next_ancestor = if node.role == Role::Button {
            if let Some(parent_label) = &button_ancestor {
                panic!(
                    "nested Role::Button detected: {:?} inside {:?}",
                    node.label, parent_label
                );
            }
            Some(node.label.clone().unwrap_or_default())
        } else {
            button_ancestor
        };
        for &child in &node.children {
            stack.push((child, next_ancestor.clone()));
        }
    }
}

#[gpui_kit::test]
fn history_media_controls_have_contextual_labels_and_clean_roles(cx: &mut TestAppContext) {
    use quill::ids::FileId;
    use quill::state::{HistoryMessage, SendState};
    use quill::telegram::envelope::{
        AlbumCoverThumb, AudioContent, DocumentContent, LinkPreview, LinkPreviewKind,
        LocalFileState, MessageContent, ParsedFile, PhotoContent, PhotoSizeView, TextContent,
        VideoNoteContent, VoiceNoteContent,
    };
    use quill::text::{TextEntity, TextEntityKind};

    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat = app
        .read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id()))
        .expect("open chat");

    let make_msg =
        |id: i64, outgoing: bool, album_id: i64, content: MessageContent| HistoryMessage {
            sender: None,
            id: MessageId(id),
            chat_id: chat,
            is_outgoing: outgoing,
            date: 1_790_633_000 + id as i32,
            content,
            send: SendState::Delivered,
            reply_to: None,
            forward_info: None,
            extras: Default::default(),
            interaction_info: None,
            is_pinned: false,
            media_album_id: album_id,
            reply_markup: None,
            self_destruct: None,
            auto_delete: None,
            author_signature: None,
            ephemeral: None,
        };

    // Phase 1a: non-downloaded document, ready thumbed document, and rich link preview.
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.media.files.insert(ParsedFile {
            id: FileId(5101),
            size: 450 * 1024,
            expected_size: 450 * 1024,
            remote_unique_id: String::new(),
            local: LocalFileState::Absent { can_download: true },
        });
        session.media.files.insert(ParsedFile {
            id: FileId(5102),
            size: 200 * 1024,
            expected_size: 200 * 1024,
            remote_unique_id: String::new(),
            local: LocalFileState::Complete {
                path: "/tmp/cover.pdf".into(),
                can_download: true,
                downloaded_size: 200 * 1024,
            },
        });
        session.media.files.insert(ParsedFile {
            id: FileId(5104),
            size: 1024 * 1024,
            expected_size: 1024 * 1024,
            remote_unique_id: String::new(),
            local: LocalFileState::Downloading {
                path: String::new(),
                can_download: true,
                downloaded_size: 256 * 1024,
                download_offset: 0,
                downloaded_prefix_size: 256 * 1024,
            },
        });
        session
            .media
            .downloads
            .begin(5104, quill::state::DownloadOrigin::User);

        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        hist.messages.insert(
            96_001,
            make_msg(
                96_001,
                false,
                0,
                MessageContent::Document(DocumentContent {
                    file_name: "report.pdf".into(),
                    mime_type: "application/pdf".into(),
                    caption: String::new(),
                    caption_entities: Vec::new(),
                    file_id: FileId(5101),
                    thumbnail: None,
                    minithumbnail: None,
                    size: 450 * 1024,
                }),
            ),
        );
        hist.messages.insert(
            96_002,
            make_msg(
                96_002,
                false,
                0,
                MessageContent::Document(DocumentContent {
                    file_name: "cover.pdf".into(),
                    mime_type: "application/pdf".into(),
                    caption: String::new(),
                    caption_entities: Vec::new(),
                    file_id: FileId(5102),
                    thumbnail: Some(AlbumCoverThumb {
                        width: 72,
                        height: 72,
                        file_id: FileId(0),
                    }),
                    minithumbnail: None,
                    size: 200 * 1024,
                }),
            ),
        );
        hist.messages.insert(
            96_006,
            make_msg(
                96_006,
                false,
                0,
                MessageContent::Text(TextContent {
                    text: "https://t.me/quill".into(),
                    entities: Vec::new(),
                    animated: None,
                    link_preview: Some(LinkPreview {
                        url: "https://t.me/quill".into(),
                        display_url: "t.me/quill".into(),
                        site_name: "Telegram".into(),
                        title: "Quill News".into(),
                        description: "Fast native client".into(),
                        show_large_media: false,
                        has_large_media: false,
                        show_media_above_description: false,
                        show_above_text: false,
                        instant_view_version: 0,
                        photo: None,
                        kind: LinkPreviewKind::Plain,
                        view_button: Some("View channel"),
                    }),
                    link_preview_options: None,
                }),
            ),
        );
        app.notify_conversation(cx);
    });
    frames(vcx);

    let can_preview = vcx.update(|window, _| window.can_preview_files());
    let collect_roles = |tree: &A11yTreeSnapshot, role: Role| -> Vec<String> {
        let list_id = find_history_list(tree).id;
        subtree_ids(tree, list_id)
            .into_iter()
            .filter_map(|id| find_node(tree, id))
            .filter(|n| n.role == role)
            .filter_map(|n| n.label.clone())
            .collect()
    };

    let tree = draw_a11y_tree(vcx);
    let buttons = collect_roles(&tree, Role::Button);
    let links = collect_roles(&tree, Role::Link);
    assert!(
        buttons.iter().any(|l| l == "Download report.pdf, 450 KB"),
        "non-downloaded document disc must carry name + size: {buttons:?}"
    );
    assert!(
        !buttons.iter().any(|l| l.contains("Open document")),
        "doc-chip-name must not be a second tab-stop button: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Open cover.pdf, 200 KB"),
        "thumbed document primary button must carry name + size: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Open With, cover.pdf"),
        "thumbed document secondary action must include file name: {buttons:?}"
    );
    if can_preview {
        assert!(
            buttons.iter().any(|l| l == "Quick Look, cover.pdf"),
            "thumbed document Quick Look must include file name: {buttons:?}"
        );
    }
    assert!(
        links.iter().any(|l| {
            l == "Link preview: Telegram, Quill News, Fast native client, View channel"
        }),
        "link preview Role::Link must carry rich label: {links:?}"
    );

    // Phase 1b: outgoing unplayed voice note (idle + playing), downloading audio track, view-once video note.
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let voice_path = crate::ui::demo::demo_media_allowlist()
            .join("demo-voice.ogg")
            .to_string_lossy()
            .into_owned();
        session.media.files.insert(ParsedFile {
            id: FileId(5103),
            size: 16 * 1024,
            expected_size: 16 * 1024,
            remote_unique_id: String::new(),
            local: LocalFileState::Complete {
                path: voice_path,
                can_download: true,
                downloaded_size: 16 * 1024,
            },
        });
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        hist.messages.insert(
            96_003,
            make_msg(
                96_003,
                true,
                0,
                MessageContent::VoiceNote(VoiceNoteContent {
                    duration: 12,
                    waveform: Vec::new(),
                    mime_type: "audio/ogg".into(),
                    caption: String::new(),
                    caption_entities: Vec::new(),
                    is_listened: false,
                    file_id: FileId(5103),
                    transcription: None,
                }),
            ),
        );
        hist.messages.insert(
            96_004,
            make_msg(
                96_004,
                false,
                0,
                MessageContent::Audio(AudioContent {
                    duration: 180,
                    title: "Nocturne".into(),
                    performer: "Chopin".into(),
                    file_name: "nocturne.mp3".into(),
                    mime_type: "audio/mpeg".into(),
                    caption: String::new(),
                    caption_entities: Vec::new(),
                    album_cover_minithumbnail: None,
                    album_cover_thumbnail: None,
                    external_album_covers: Vec::new(),
                    file_id: FileId(5104),
                    size: 1024 * 1024,
                }),
            ),
        );
        hist.messages.insert(
            96_005,
            make_msg(
                96_005,
                false,
                0,
                MessageContent::VideoNote(VideoNoteContent {
                    duration: 9,
                    transcription: None,
                    waveform: Vec::new(),
                    length: 240,
                    is_viewed: false,
                    is_secret: true,
                    file_id: FileId(5105),
                    thumb_file_id: None,
                    thumb_width: 0,
                    thumb_height: 0,
                }),
            ),
        );
        app.notify_conversation(cx);
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let buttons = collect_roles(&tree, Role::Button);
    assert!(
        buttons
            .iter()
            .any(|l| l == "Play voice message, 00:12, Not played"),
        "outgoing unplayed voice-play must include duration and Not played: {buttons:?}"
    );
    assert!(
        buttons
            .iter()
            .any(|l| l == "Cancel download, Nocturne, Chopin"),
        "downloading audio-play must use Cancel download with title & performer: {buttons:?}"
    );
    assert!(
        !buttons.iter().any(|l| l.contains("Play video message")),
        "view-once video note must not expose a Play button: {buttons:?}"
    );

    // Playing an unplayed voice note must say Pause + duration and NEVER "Not played".
    app.update(vcx, |app, cx| {
        app.toggle_voice_playback(chat, MessageId(96_003), FileId(5103), false, 12.0, cx);
        app.notify_conversation(cx);
    });
    frames(vcx);
    let playing_tree = draw_a11y_tree(vcx);
    let playing_buttons = collect_roles(&playing_tree, Role::Button);
    assert!(
        playing_buttons.iter().any(|l| l == "Pause, 00:12"),
        "playing voice note must expose Pause + duration without Not played: {playing_buttons:?}"
    );
    assert!(
        !playing_buttons.iter().any(|l| l.contains("Not played")),
        "playing voice note must not say Not played: {playing_buttons:?}"
    );
    app.update(vcx, |app, cx| {
        app.stop_voice_playback();
        app.notify_conversation(cx);
    });
    frames(vcx);

    // Phase 2: 2-photo album with a covered spoiler on tile 1 and spoiler-tagged sole caption on tile 2.
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        hist.messages.insert(
            96_101,
            make_msg(
                96_101,
                false,
                88_001,
                MessageContent::Photo(PhotoContent {
                    caption: String::new(),
                    caption_entities: Vec::new(),
                    show_caption_above_media: false,
                    sizes: vec![PhotoSizeView {
                        type_name: "m".into(),
                        width: 240,
                        height: 200,
                        file_id: FileId(71),
                    }],
                    is_secret: false,
                    has_spoiler: true,
                    has_stickers: false,
                    minithumbnail: None,
                }),
            ),
        );
        let caption_text = "Check secret";
        hist.messages.insert(
            96_102,
            make_msg(
                96_102,
                false,
                88_001,
                MessageContent::Photo(PhotoContent {
                    caption: caption_text.into(),
                    caption_entities: vec![TextEntity {
                        utf8_start: 6,
                        utf8_end: caption_text.len(),
                        kind: TextEntityKind::Spoiler,
                    }],
                    show_caption_above_media: false,
                    sizes: vec![PhotoSizeView {
                        type_name: "m".into(),
                        width: 240,
                        height: 200,
                        file_id: FileId(71),
                    }],
                    is_secret: false,
                    has_spoiler: false,
                    has_stickers: false,
                    minithumbnail: None,
                }),
            ),
        );
        app.notify_conversation(cx);
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let list_id = find_history_list(&tree).id;
    assert_no_nested_buttons(&tree, list_id);
    let spoiler_bounds = tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::Button && n.label.as_deref() == Some("Reveal spoiler, Photo 1 of 2")
        })
        .and_then(|n| n.bounds)
        .expect("covered album tile spoiler button");
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Button
                && n.label.as_deref() == Some("Photo 2 of 2, Check Spoiler")),
        "album tile must carry N of M and spoiler-safe sole caption"
    );

    // Clicking tile 1's spoiler starts fade: fading cover must not create nested buttons.
    vcx.simulate_click(spoiler_bounds.center(), Modifiers::none());
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let list_id = find_history_list(&tree).id;
    assert_no_nested_buttons(&tree, list_id);
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Button && n.label.as_deref() == Some("Photo 1 of 2")),
        "revealed album tile must expose Photo 1 of 2 button"
    );

    // Phase 3: non-uploading Video and Animation must have zero nested buttons while keeping both GIF actions accessible.
    app.update(vcx, |app, cx| {
        use quill::telegram::envelope::{AnimationContent, Thumb, VideoContent};

        let session = app.demo_session.as_mut().expect("demo session");
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.clear();
        hist.messages.insert(
            96_201,
            make_msg(
                96_201,
                false,
                0,
                MessageContent::Video(VideoContent {
                    duration: 14,
                    width: 320,
                    height: 180,
                    file_name: "clip.mp4".into(),
                    mime_type: "video/mp4".into(),
                    caption: String::new(),
                    caption_entities: Vec::new(),
                    show_caption_above_media: false,
                    has_spoiler: false,
                    is_secret: false,
                    start_timestamp: 0,
                    supports_streaming: true,
                    has_stickers: false,
                    file_id: FileId(5201),
                    thumb: Thumb::None,
                    minithumbnail: None,
                    alternatives: Vec::new(),
                }),
            ),
        );
        hist.messages.insert(
            96_202,
            make_msg(
                96_202,
                false,
                0,
                MessageContent::Animation(AnimationContent {
                    caption: String::new(),
                    caption_entities: Vec::new(),
                    show_caption_above_media: false,
                    file_id: FileId(5202),
                    file_name: "loop.mp4".into(),
                    mime_type: "video/mp4".into(),
                    duration: 3,
                    width: 240,
                    height: 180,
                    minithumbnail: None,
                    thumb: Thumb::None,
                    has_spoiler: false,
                    is_secret: false,
                }),
            ),
        );
        let photo_path = crate::ui::demo::demo_media_allowlist()
            .join("demo-gif-still-wide.jpg")
            .to_string_lossy()
            .into_owned();
        session.media.files.insert(ParsedFile {
            id: FileId(5203),
            size: 32 * 1024,
            expected_size: 32 * 1024,
            remote_unique_id: String::new(),
            local: LocalFileState::Complete {
                path: photo_path,
                can_download: true,
                downloaded_size: 32 * 1024,
            },
        });
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        let mut photo_msg = make_msg(
            96_203,
            false,
            0,
            MessageContent::Photo(PhotoContent {
                caption: "Channel caption".into(),
                caption_entities: Vec::new(),
                show_caption_above_media: false,
                sizes: vec![PhotoSizeView {
                    type_name: "m".into(),
                    width: 320,
                    height: 180,
                    file_id: FileId(5203),
                }],
                is_secret: false,
                has_spoiler: false,
                has_stickers: false,
                minithumbnail: None,
            }),
        );
        photo_msg.forward_info = Some(quill::telegram::envelope::MessageForwardInfo {
            origin: quill::telegram::envelope::MessageOrigin::Channel {
                chat_id: chat,
                message_id: MessageId(1),
                author_signature: String::new(),
            },
            date: 1_790_600_000,
            source: None,
            psa_type: String::new(),
        });
        hist.messages.insert(96_203, photo_msg);
        app.notify_conversation(cx);
    });
    frames(vcx);

    let chat_title = app
        .read_with(vcx, |app, _| {
            app.session()
                .and_then(|s| s.chats.get(&chat.0))
                .map(|c| c.title.clone())
        })
        .expect("chat title");
    let expected_forward = format!("Forwarded from {chat_title}");

    let tree = draw_a11y_tree(vcx);
    let list_id = find_history_list(&tree).id;
    assert_no_nested_buttons(&tree, list_id);
    let buttons = collect_roles(&tree, Role::Button);
    assert!(
        buttons.iter().any(|l| l == "Open video"),
        "non-uploading video must expose Open video button: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Open GIF"),
        "non-uploading GIF visual must expose Open GIF button: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Play"),
        "non-uploading GIF sibling disc must expose Play button: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Open photo"),
        "downloaded single photo must expose Open photo button in AccessKit: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == &expected_forward),
        "clickable forward header must expose named Button: {buttons:?}"
    );
    let groups = collect_roles(&tree, Role::Group);
    assert!(
        !groups.iter().any(|l| l == &expected_forward),
        "clickable forward header must not wrap its button in a duplicate Role::Group: {groups:?}"
    );
    focus_history_keyboard(&app, vcx);
    vcx.simulate_keystrokes("end");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_ui.focus.row()),
        Some(MessageId(96_203))
    );
    vcx.simulate_keystrokes("tab");
    frames(vcx);
    let tabbed_fwd = draw_a11y_tree(vcx);
    let focused_fwd = tabbed_fwd
        .focus
        .and_then(|id| find_node(&tabbed_fwd, id))
        .expect("focused forward button");
    assert_eq!(focused_fwd.role, Role::Button);
    assert_eq!(
        focused_fwd.label.as_deref(),
        Some(expected_forward.as_str())
    );

    vcx.simulate_keystrokes("tab");
    frames(vcx);
    let tabbed = draw_a11y_tree(vcx);
    let focused = tabbed
        .focus
        .and_then(|id| find_node(&tabbed, id))
        .expect("focused photo button");
    assert_eq!(focused.role, Role::Button);
    assert_eq!(focused.label.as_deref(), Some("Open photo"));

    // User-initiated downloads on a GIF and a VideoNote must announce Cancel download.
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        for fid in [5202_i32, 5204_i32] {
            session.media.files.insert(ParsedFile {
                id: FileId(fid),
                size: 128 * 1024,
                expected_size: 128 * 1024,
                remote_unique_id: String::new(),
                local: LocalFileState::Downloading {
                    path: String::new(),
                    can_download: true,
                    downloaded_size: 32 * 1024,
                    download_offset: 0,
                    downloaded_prefix_size: 32 * 1024,
                },
            });
            session
                .media
                .downloads
                .begin(fid, quill::state::DownloadOrigin::User);
        }
        let hist = session.histories.get_mut(&chat.0).expect("chat history");
        hist.messages.insert(
            96_204,
            make_msg(
                96_204,
                false,
                0,
                MessageContent::VideoNote(VideoNoteContent {
                    duration: 8,
                    transcription: None,
                    waveform: Vec::new(),
                    length: 240,
                    is_viewed: true,
                    is_secret: false,
                    file_id: FileId(5204),
                    thumb_file_id: None,
                    thumb_width: 0,
                    thumb_height: 0,
                }),
            ),
        );
        app.notify_conversation(cx);
    });
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let buttons = collect_roles(&tree, Role::Button);
    assert_eq!(
        buttons
            .iter()
            .filter(|l| l.as_str() == "Cancel download")
            .count(),
        2,
        "user-downloading GIF disc and VideoNote must both announce Cancel download: {buttons:?}"
    );
    assert!(
        !buttons
            .iter()
            .any(|l| l == "Play video message" || l == "Play"),
        "user-downloading GIF and VideoNote must not keep stale Play labels: {buttons:?}"
    );
}

#[gpui_kit::test]
fn uploading_media_has_no_nested_buttons_and_contextual_row_disc(cx: &mut TestAppContext) {
    use crate::ui::history::upload_demo::{
        UPLOAD_SIZE, pending_document, pending_video, pending_voice, uploading_file,
    };

    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat = app
        .read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id()))
        .expect("open chat");

    let apply_batch =
        |app: &Entity<QuillApp>, vcx: &mut VisualTestContext, updates: Vec<String>| {
            app.update(vcx, |app, cx| {
                if let Some(session) = app.demo_session.as_mut()
                    && let Some(hist) = session.histories.get_mut(&chat.0)
                {
                    hist.messages.clear();
                }
                app.apply_demo_uploads(updates, cx);
            });
            frames(vcx);
            app.update(vcx, |app, cx| app.jump_to_latest_messages(cx));
            frames(vcx);
        };

    // Batch 1: uploading video album + uploading file album + uploading voice note.
    apply_batch(
        &app,
        vcx,
        vec![
            pending_video(9711, 97_500, 9711, UPLOAD_SIZE / 2, false, ""),
            pending_video(9712, 97_500, 9712, UPLOAD_SIZE / 4, false, ""),
            pending_document(9713, 97_600, 9713, UPLOAD_SIZE / 8),
            pending_document(9714, 97_600, 9714, 0),
            pending_voice(9715, 9715, UPLOAD_SIZE / 5),
        ],
    );
    let tree = draw_a11y_tree(vcx);
    let list_id = find_history_list(&tree).id;
    assert_no_nested_buttons(&tree, list_id);
    let buttons: Vec<String> = subtree_ids(&tree, list_id)
        .into_iter()
        .filter_map(|id| find_node(&tree, id))
        .filter(|n| n.role == Role::Button)
        .filter_map(|n| n.label.clone())
        .collect();
    assert!(
        buttons
            .iter()
            .any(|l| l == "Cancel Upload, Video, 03:07, 1 of 2"),
        "uploading 2-video album tile 1 must carry contextual Cancel Upload: {buttons:?}"
    );
    assert!(
        buttons
            .iter()
            .any(|l| l == "Cancel Upload, Video, 03:07, 2 of 2"),
        "uploading 2-video album tile 2 must carry contextual Cancel Upload: {buttons:?}"
    );
    assert!(
        buttons
            .iter()
            .any(|l| l == "Cancel Upload, Quarterly report.pdf, 12.0 MB, 1 of 2"),
        "uploading file-album row_disc must carry name, size, and position: {buttons:?}"
    );
    assert!(
        buttons
            .iter()
            .any(|l| l == "Cancel Upload, Voice message, 00:14"),
        "uploading voice row_disc must carry voice message and duration: {buttons:?}"
    );

    // Batch 2: uploading single video, uploading thumbed document, and uploading video note.
    let thumb_file = uploading_file(9721, UPLOAD_SIZE / 3);
    let pending_thumbed_doc = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":9721,"chat_id":11,"is_outgoing":true,"date":1790640000,"sending_state":{{"@type":"messageSendingStatePending","sending_id":1}},"content":{{"@type":"messageDocument","document":{{"@type":"document","file_name":"cover.pdf","mime_type":"application/pdf","minithumbnail":null,"thumbnail":{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":72,"height":72,"file":{{"@type":"file","id":0,"size":0,"expected_size":0,"local":{{"@type":"localFile","path":"","can_be_downloaded":false,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"","unique_id":"","is_uploading_active":false,"is_uploading_completed":false,"uploaded_size":0}}}}}},"document":{thumb_file}}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}}}}}"#
    );
    let vn_file = uploading_file(9722, UPLOAD_SIZE / 4);
    let pending_video_note = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":9722,"chat_id":11,"is_outgoing":true,"date":1790640000,"sending_state":{{"@type":"messageSendingStatePending","sending_id":1}},"content":{{"@type":"messageVideoNote","video_note":{{"@type":"videoNote","duration":6,"waveform":"","length":240,"minithumbnail":null,"thumbnail":null,"speech_recognition_result":null,"video":{vn_file}}},"is_viewed":false,"is_secret":false}}}}}}"#
    );
    apply_batch(
        &app,
        vcx,
        vec![
            pending_video(9720, 0, 9720, UPLOAD_SIZE / 2, false, ""),
            pending_thumbed_doc,
            pending_video_note,
        ],
    );
    let tree = draw_a11y_tree(vcx);
    let list_id = find_history_list(&tree).id;
    assert_no_nested_buttons(&tree, list_id);
    let buttons: Vec<String> = subtree_ids(&tree, list_id)
        .into_iter()
        .filter_map(|id| find_node(&tree, id))
        .filter(|n| n.role == Role::Button)
        .filter_map(|n| n.label.clone())
        .collect();
    assert!(
        buttons.iter().any(|l| l == "Cancel Upload, Video"),
        "uploading single video must carry contextual Cancel Upload: {buttons:?}"
    );
    assert!(
        !buttons.iter().any(|l| l == "Open video"),
        "uploading single video must not expose Open video button: {buttons:?}"
    );
    assert!(
        buttons
            .iter()
            .any(|l| l == "Cancel Upload, cover.pdf, 12.0 MB"),
        "uploading thumbed document row_disc must carry name and size: {buttons:?}"
    );
    assert!(
        !buttons.iter().any(|l| l == "Download, cover.pdf"),
        "uploading thumbed document must not expose Download button: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Cancel Upload, Video message"),
        "uploading video note must carry contextual Cancel Upload: {buttons:?}"
    );
    assert!(
        !buttons.iter().any(|l| l.contains("Play video message")),
        "uploading video note must not expose Play video message button: {buttons:?}"
    );

    // Batch 3: uploading photo and uploading picture_file suppress Open buttons and label Cancel Upload.
    let photo_file = uploading_file(9730, UPLOAD_SIZE / 2);
    let pending_photo = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":9730,"chat_id":11,"is_outgoing":true,"date":1790640000,"sending_state":{{"@type":"messageSendingStatePending","sending_id":1}},"content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"m","photo":{photo_file},"width":320,"height":240,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}}}}}"#
    );
    let pic_file = uploading_file(9731, UPLOAD_SIZE / 3);
    let pic_thumb = crate::ui::demo::demo_file_json(
        9732,
        &crate::ui::demo::demo_media_allowlist()
            .join("demo-gif-still-wide.jpg")
            .to_string_lossy(),
        true,
    );
    let pending_picture_file = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":9731,"chat_id":11,"is_outgoing":true,"date":1790640000,"sending_state":{{"@type":"messageSendingStatePending","sending_id":1}},"content":{{"@type":"messageDocument","document":{{"@type":"document","file_name":"diagram.png","mime_type":"image/png","minithumbnail":null,"thumbnail":{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":320,"height":180,"file":{pic_thumb}}},"document":{pic_file}}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}}}}}"#
    );
    apply_batch(&app, vcx, vec![pending_photo, pending_picture_file]);
    let tree = draw_a11y_tree(vcx);
    let list_id = find_history_list(&tree).id;
    assert_no_nested_buttons(&tree, list_id);
    let buttons: Vec<String> = subtree_ids(&tree, list_id)
        .into_iter()
        .filter_map(|id| find_node(&tree, id))
        .filter(|n| n.role == Role::Button)
        .filter_map(|n| n.label.clone())
        .collect();
    assert!(
        buttons.iter().any(|l| l == "Cancel Upload, Photo"),
        "uploading photo must carry contextual Cancel Upload: {buttons:?}"
    );
    assert!(
        !buttons.iter().any(|l| l == "Open photo"),
        "uploading photo must not expose Open photo button: {buttons:?}"
    );
    assert!(
        buttons.iter().any(|l| l == "Cancel Upload, diagram.png"),
        "uploading picture_file must carry file name on Cancel Upload: {buttons:?}"
    );
    assert!(
        !buttons.iter().any(|l| l.starts_with("Open ")),
        "uploading photo/picture_file must not expose Open buttons: {buttons:?}"
    );
}

#[path = "history_a11y_upload_tests.rs"]
mod upload_mouse;
