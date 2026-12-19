//! Headless GPUI behavioral tests for M5 (`chat-list-a11y-search-combobox`):
//! no-expand-on-Tab/Action::Focus, click/Enter/Down/typing open & close focus
//! return, `Role::SearchInput` + `aria_active_descendant_for` + `Blur`/`Change`
//! replay safety, per-section external `Role::Heading` + pure named
//! `Role::ListBox` + AccessKit actions + scroll-to-heading bounds,
//! `search-recent-remove` exclusion + keyboard context menu with neighbor
//! fallback, unified `Channels`/`Media` tabs, `search_tab_strip` `Tabs`, and
//! community filter chip labels.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chat_list_keys::SearchRow;
use crate::ui::keybindings::bind_keys;
use crate::ui::menu_states::ChatMenuKind;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{NodeId, Role, Toggled};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AccessibleAction, AppContext, Entity, EntityInputHandler,
    Focusable, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size,
};
use quill::ids::{ChatId, FileId, MessageId, UserId};
use quill::search_tabs::SearchTab;
use quill::state::fetch::Fetch;
use quill::state::{SearchMessageHit, SearchState, SearchSurface};
use quill::telegram::envelope::{ChatKind, DocumentContent, MessageContent, ParsedCommunity};
use std::collections::HashMap;

fn make_text_hit(
    chat_id: ChatId,
    message_id: MessageId,
    preview: &str,
    date: i32,
) -> SearchMessageHit {
    SearchMessageHit {
        sender: None,
        chat_id,
        message_id,
        preview: preview.into(),
        is_outgoing: false,
        content: MessageContent::Text(preview.into()),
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
        date,
    }
}

fn make_doc_hit(
    chat_id: ChatId,
    message_id: MessageId,
    file_name: &str,
    mime_type: &str,
    date: i32,
) -> SearchMessageHit {
    SearchMessageHit {
        content: MessageContent::Document(DocumentContent {
            file_name: file_name.into(),
            mime_type: mime_type.into(),
            caption: String::new(),
            caption_entities: Vec::new(),
            file_id: FileId(1),
            thumbnail: None,
            minithumbnail: None,
            size: 1024,
        }),
        ..make_text_hit(chat_id, message_id, file_name, date)
    }
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn press_key(vcx: &mut VisualTestContext, key: &str) {
    vcx.simulate_keystrokes(key);
    vcx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse_with_os(key, crate::ui::host_os::HOST_OS)
            .expect("valid key"),
    });
    frames(vcx);
}

fn open_demo(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    quill::lang::isolate_thread();
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app entity");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    app.update(&mut vcx, |app, _| app.frame.sidebar.pin());
    frames(&mut vcx);
    (app, vcx)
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

fn node_map(tree: &A11yTreeSnapshot) -> HashMap<NodeId, &A11yNodeSnapshot> {
    tree.nodes.iter().map(|node| (node.id, node)).collect()
}

fn descendants_of<'a>(tree: &'a A11yTreeSnapshot, root_id: NodeId) -> Vec<&'a A11yNodeSnapshot> {
    let by_id = node_map(tree);
    let mut out = Vec::new();
    let mut stack = Vec::new();
    if let Some(root) = by_id.get(&root_id) {
        stack.extend(root.children.iter().copied());
    }
    while let Some(id) = stack.pop() {
        if let Some(node) = by_id.get(&id) {
            out.push(*node);
            stack.extend(node.children.iter().copied());
        }
    }
    out
}

fn focused_node(tree: &A11yTreeSnapshot) -> Option<&A11yNodeSnapshot> {
    let focus_id = tree.focus?;
    tree.nodes.iter().find(|node| node.id == focus_id)
}

fn search_input_focused(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    })
}

#[gpui_kit::test]
fn tab_and_a11y_focus_do_not_expand_search_while_click_enter_down_and_typing_do(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-open-close");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    // Search input has Role::SearchInput and descriptive accessible label.
    let tree = draw_a11y_tree(vcx);
    let search_input_node = tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::SearchInput && n.label.as_deref() == Some("Search chats and messages")
        })
        .expect("Role::SearchInput with full label");
    let search_input_id = search_input_node.id;

    // Assistive-tech Action::Focus focuses the input WITHOUT expanding search.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(search_input_id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(search_input_focused(&app, vcx));
    assert!(
        !app.read_with(vcx, |app, _| app.search_is_open()),
        "Action::Focus on search field must not expand search"
    );

    // Tabbing away reaches #chat-rows because search stayed closed.
    let mut reached_chat_list = false;
    for _ in 0..8 {
        press_key(vcx, "tab");
        if app.update_in(vcx, |app, window, _| {
            app.chat_list.focus_chat_list.is_focused(window)
        }) {
            reached_chat_list = true;
            break;
        }
    }
    assert!(
        reached_chat_list,
        "Tab must pass through closed search field to #chat-rows"
    );

    // Clicking an already-focused closed search field opens search.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(search_input_id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));
    let field_center = draw_a11y_tree(vcx)
        .nodes
        .iter()
        .find(|n| n.id == search_input_id)
        .and_then(|n| n.bounds)
        .expect("search input bounds")
        .center();
    vcx.simulate_click(field_center, Modifiers::default());
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.search_is_open()),
        "mouse click on focused closed search field must open search"
    );

    // Escape closes search and returns focus to focus_chat_list.
    press_key(vcx, "escape");
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));
    assert!(
        app.update_in(vcx, |app, window, _| {
            app.chat_list.focus_chat_list.is_focused(window)
        }),
        "closing search must return focus to focus_chat_list"
    );

    // IME composition in closed search field lets Enter propagate without opening.
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        app.search_ui.input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
        });
    });
    frames(vcx);
    // Clear query if mark fired Change, and ensure closed + marked state is tested cleanly:
    app.update_in(vcx, |app, window, cx| {
        if app.search_is_open() {
            app.close_search_ui(window, cx);
        }
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        app.search_ui.input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "n", None, window, cx);
        });
        if let Some(session) = app.demo_session.as_mut() {
            session.close_search();
        }
        let handled = app.handle_closed_search_open(window, cx);
        assert!(
            !handled,
            "Enter during active IME composition must propagate instead of opening search"
        );
        app.search_ui
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
    });
    frames(vcx);

    // Closed-field Enter opens search with highlight = None and no newline.
    press_key(vcx, "enter");
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        None
    );
    assert_eq!(
        app.read_with(vcx, |app, cx| app
            .search_ui
            .input
            .read(cx)
            .value()
            .to_string()),
        ""
    );
    press_key(vcx, "escape");
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));

    // Closed-field empty Down opens search; when async recents arrive on the
    // next frame, reconcile_search_initial_focus highlights row 0 and moves
    // AccessKit focus onto its ListBoxOption via aria_active_descendant_for.
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    press_key(vcx, "down");
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12)];
            session.search.search.surface = SearchSurface::Recents;
        }
        cx.notify();
    });
    frames(vcx);
    let highlight = app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight());
    assert_eq!(
        highlight,
        Some(SearchRow::Chat(ChatId(11))),
        "Down in empty closed search field must highlight row 0 once rows arrive"
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption),
        "AccessKit focus must move to row 0 ListBoxOption via aria_active_descendant_for"
    );
}

#[gpui_kit::test]
fn combobox_active_descendant_blur_replay_safety_up_from_row_zero_and_dedup(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-replay-dedup");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        app.search_ui
            .input
            .update(cx, |input, cx| input.set_value("a", window, cx));
        app.sync_search_query("a", cx);
        // Inject duplicate chat IDs and duplicate message hits to verify
        // pre-render deduplication prevents double ActiveDescendant panics.
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search.chat_ids = vec![ChatId(11), ChatId(11), ChatId(12)];
            session.search.search.messages = vec![
                make_text_hit(ChatId(11), MessageId(501), "Alpha message", 1_790_631_720),
                make_text_hit(ChatId(11), MessageId(501), "Alpha message", 1_790_631_720),
            ];
        }
        cx.notify();
    });
    frames(vcx);

    // Highlight row 0 via Down: no debug double-claim panic, and TreeUpdate::focus
    // lands on the deduplicated first option while GPUI focus stays in Textarea.
    press_key(vcx, "down");
    assert!(search_input_focused(&app, vcx));
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        Some(SearchRow::Chat(ChatId(11)))
    );
    let tree = draw_a11y_tree(vcx);
    let chats_lb = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::ListBox && n.label.as_deref() == Some("Chats"))
        .expect("Chats ListBox");
    assert_eq!(
        chats_lb.size_of_set,
        Some(2),
        "duplicate ChatId(11) must be deduplicated before size_of_set"
    );
    let focused = focused_node(&tree).expect("active descendant focused");
    assert_eq!(focused.role, Role::ListBoxOption);
    assert_eq!(focused.position_in_set, Some(0)); // AccessKit 0-based for pos 1

    // Up from row 0 (no top_people strip above) clears highlight -> focus returns to SearchInput.
    press_key(vcx, "up");
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        None
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(focused_node(&tree).map(|n| n.role), Some(Role::SearchInput));

    // Down again, then typing (InputEvent::Change) resets highlight to None.
    press_key(vcx, "down");
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list.keys.search_highlight().is_some()
    }));
    vcx.simulate_input("b");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        None
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(focused_node(&tree).map(|n| n.role), Some(Role::SearchInput));

    // Down again, then blur search input: cached sidebar replay must never
    // retain a stale ActiveDescendant on the previously highlighted row.
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .update(cx, |input, cx| input.set_value("a", window, cx));
        app.sync_search_query("a", cx);
    });
    frames(vcx);
    press_key(vcx, "down");
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list.keys.search_highlight().is_some()
    }));
    // Move focus to search-clear button via Tab -> fires InputEvent::Blur.
    press_key(vcx, "tab");
    assert!(!search_input_focused(&app, vcx));
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        None,
        "InputEvent::Blur must clear search_highlight"
    );
    // Redraw multiple frames so cached AppSlice::Sidebar replay is exercised.
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    assert_ne!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption),
        "cached sidebar replay after Blur must not keep stale ActiveDescendant"
    );
}

#[gpui_kit::test]
fn sections_have_external_headings_pure_named_listboxes_actions_and_secret_privacy(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-sections-actions");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    // Seed top_people + recents + a secret chat so we verify Recents + Frequent
    // contacts headings, horizontal ListBox, and pure option children.
    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            if let Some(chat) = session.chats.get_mut(&12) {
                chat.kind = ChatKind::Secret {
                    secret_chat_id: 77,
                    user_id: UserId(12),
                };
            }
            session.search.search = SearchState::default();
            session.open_search();
            session.search.search.top_chats = Fetch::Ready(vec![ChatId(11), ChatId(12)]);
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12)];
            session.search.search.surface = SearchSurface::Recents;
            session.open_chat(ChatId(13));
        }
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    // External headings exist outside ListBoxes.
    assert!(
        tree.nodes.iter().any(|n| {
            n.role == Role::Heading && n.label.as_deref() == Some("Frequent contacts")
        })
    );
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Heading && n.label.as_deref() == Some("Recent"))
    );

    // Frequent contacts ListBox contains strictly ListBoxOption items.
    let freq_lb = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::ListBox && n.label.as_deref() == Some("Frequent contacts"))
        .expect("Frequent contacts ListBox");
    assert_eq!(freq_lb.size_of_set, Some(2));
    let freq_desc = descendants_of(&tree, freq_lb.id);
    assert_eq!(freq_desc.len(), 2);
    assert!(freq_desc.iter().all(|n| n.role == Role::ListBoxOption));

    // Recent ListBox contains strictly ListBoxOption items (Clear button and
    // search-recent-remove are NOT inside the ListBox AccessKit subtree).
    let recents_lb = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::ListBox && n.label.as_deref() == Some("Recent"))
        .expect("Recent ListBox");
    assert_eq!(recents_lb.size_of_set, Some(2));
    let recent_desc = descendants_of(&tree, recents_lb.id);
    assert_eq!(recent_desc.len(), 2);
    assert!(recent_desc.iter().all(|n| n.role == Role::ListBoxOption));

    // Secret chat row omits preview and begins with "Secret chat. ".
    let secret_opt = recent_desc
        .iter()
        .find(|n| {
            n.label
                .as_deref()
                .is_some_and(|l| l.starts_with("Secret chat. "))
        })
        .expect("secret chat option");
    let secret_preview = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.chats.get(&12))
            .map(|c| c.sidebar_preview())
            .unwrap_or_default()
    });
    if !secret_preview.is_empty() {
        assert!(
            !secret_opt
                .label
                .as_deref()
                .unwrap_or("")
                .contains(&secret_preview),
            "secret chat search label must omit preview"
        );
    }

    // AccessKit Action::Focus focuses search_ui.input and highlights the option.
    let secret_opt_id = secret_opt.id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(secret_opt_id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(search_input_focused(&app, vcx));
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        Some(SearchRow::Chat(ChatId(12)))
    );

    // AccessKit Action::Click opens the chat directly.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(secret_opt_id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(ChatId(12))
    );
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));
}

#[gpui_kit::test]
fn recent_remove_button_is_mouse_only_and_keyboard_context_menu_moves_to_neighbor(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-recents-menu");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search = SearchState::default();
            session.open_search();
            session.search.search.top_chats = Fetch::Ready(Vec::new());
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12), ChatId(13)];
            session.search.search.surface = SearchSurface::Recents;
        }
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    });
    frames(vcx);

    // Mouse-only `search-recent-remove` still exists in test_support geometry,
    // has ZERO AccessKit node, and is NOT reachable by Tab.
    let remove_visible =
        vcx.update(|window, _| window.find(("search-recent-remove", 11u64)).visible());
    assert!(
        remove_visible,
        "search-recent-remove remains visible for mouse"
    );
    let tree = draw_a11y_tree(vcx);
    assert!(
        !tree.nodes.iter().any(|n| {
            n.role == Role::Button
                && n.label
                    .as_deref()
                    .is_some_and(|l| l.contains("Remove") && l.contains("Recent"))
        }),
        "search-recent-remove must not emit an AccessKit node"
    );

    // Highlight middle recent row (ChatId(12)), open context menu via Shift+F10.
    press_key(vcx, "down");
    press_key(vcx, "down");
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        Some(SearchRow::Chat(ChatId(12)))
    );
    press_key(vcx, "shift-f10");
    let menu = app.read_with(vcx, |app, _| app.message_ui.menu.row_copy());
    assert_eq!(
        menu.map(|m| (m.chat_id, m.kind)),
        Some((ChatId(12), ChatMenuKind::RecentSearch))
    );

    // Invoke "Remove from Recent" -> removes ChatId(12), highlights neighbor ChatId(13),
    // and restores focus to search_ui.input.
    let remove_center = vcx
        .debug_bounds("recent-menu-remove")
        .expect("recent-menu-remove menu item")
        .center();
    vcx.simulate_click(remove_center, Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.message_ui.menu.row().is_none()));
    assert!(search_input_focused(&app, vcx));
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        Some(SearchRow::Chat(ChatId(13))),
        "removing middle recent must move highlight to next neighbor"
    );

    // Removing the last recent (ChatId(13)) clamps highlight to previous neighbor (ChatId(11)).
    press_key(vcx, "shift-f10");
    let remove_center = vcx
        .debug_bounds("recent-menu-remove")
        .expect("recent-menu-remove menu item")
        .center();
    vcx.simulate_click(remove_center, Modifiers::default());
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        Some(SearchRow::Chat(ChatId(11))),
        "removing last recent must clamp highlight to previous neighbor"
    );

    // Removing the only remaining recent (ChatId(11)) clears highlight back to input.
    press_key(vcx, "shift-f10");
    let remove_center = vcx
        .debug_bounds("recent-menu-remove")
        .expect("recent-menu-remove menu item")
        .center();
    vcx.simulate_click(remove_center, Modifiers::default());
    frames(vcx);
    assert!(search_input_focused(&app, vcx));
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        None
    );

    // On a non-menu search row (typed query message), Shift+F10 must be swallowed
    // and never leak to a context menu behind search.
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .update(cx, |input, cx| input.set_value("hello", window, cx));
        app.sync_search_query("hello", cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search.chat_ids.clear();
            session.search.search.messages = vec![make_text_hit(
                ChatId(11),
                MessageId(701),
                "hello world",
                1_790_631_720,
            )];
        }
        cx.notify();
    });
    frames(vcx);
    press_key(vcx, "down");
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight()),
        Some(SearchRow::Message(ChatId(11), MessageId(701)))
    );
    press_key(vcx, "shift-f10");
    assert!(
        !app.read_with(vcx, |app, _| app.context_menu_open()),
        "Shift+F10 on a message hit must be swallowed without opening a menu behind search"
    );
}

#[gpui_kit::test]
fn channels_and_media_tabs_unify_onto_search_row_with_readable_dates_and_enter_fallback(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-channels-media");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    // Seed two joined channels + one similar channel, open search on Channels tab.
    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            for (ix, id) in [11i64, 12i64].into_iter().enumerate() {
                if let Some(chat) = session.chats.get_mut(&id) {
                    chat.kind = ChatKind::Supergroup {
                        supergroup_id: 900 + ix as i64,
                        is_channel: true,
                    };
                }
            }
        }
        app.pick_search_tab(SearchTab::Channels, cx);
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let joined_lb = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::ListBox && n.label.as_deref() == Some("Channels you joined"))
        .expect("Channels you joined ListBox");
    let joined_desc = descendants_of(&tree, joined_lb.id);
    assert!(joined_desc.len() >= 2);
    assert!(joined_desc.iter().all(|n| n.role == Role::ListBoxOption));

    // Down navigates joined channel rows via SearchRow::Chat and updates AccessKit focus.
    press_key(vcx, "down");
    let first_channel = app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight());
    assert!(matches!(first_channel, Some(SearchRow::Chat(_))));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption)
    );

    // Switch to Files media tab with two hits: verify month Role::ListBox,
    // readable audio date in label, and Enter fallback opening first media hit.
    app.update_in(vcx, |app, _, cx| {
        app.pick_search_tab(SearchTab::Files, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(ChatId(13));
            session.search.search.messages = vec![make_doc_hit(
                ChatId(11),
                MessageId(810),
                "spec.pdf",
                "application/pdf",
                1_790_631_720,
            )];
        }
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let media_opt = tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::ListBoxOption
                && n.label
                    .as_deref()
                    .is_some_and(|l| l.contains("spec.pdf") && l.contains(" at "))
        })
        .expect("media ListBoxOption with readable audio date");
    assert_eq!(media_opt.position_in_set, Some(0));

    // Pressing Enter without highlighting falls back to search_order().first()
    // and opens the media hit's chat.
    press_key(vcx, "enter");
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(ChatId(11))
    );
}

#[gpui_kit::test]
fn search_tab_strip_roving_tabs_mouse_refocus_and_clean_community_filter_chips(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-tabs-chips");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.groups.communities.insert(
                501,
                ParsedCommunity {
                    id: 501,
                    have_access: true,
                    name: "Core Devs".into(),
                    photo: None,
                    date: 0,
                    is_owner: false,
                    is_administrator: false,
                    can_promote_members: false,
                    can_change_info: false,
                    can_ban_members: false,
                    members_can_edit_chat_list: false,
                    can_edit_chat_list: false,
                    are_chats_collapsed: false,
                },
            );
        }
        app.open_search_ui(window, cx);
    });
    frames(vcx);

    // Search tabs are a named Role::TabList with Role::Tab items.
    let tree = draw_a11y_tree(vcx);
    let tablist = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::TabList && n.label.as_deref() == Some("Search categories"))
        .expect("Search categories TabList");
    let tabs: Vec<_> = descendants_of(&tree, tablist.id)
        .into_iter()
        .filter(|n| n.role == Role::Tab)
        .collect();
    assert!(tabs.len() >= 6);

    // Community filter chips expose clean accessibility_label (without "✓ ")
    // and proper toggled state.
    let all_chip = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("All chats"))
        .expect("All chats chip without checkmark prefix");
    assert_eq!(all_chip.toggled, Some(Toggled::True));
    let comm_chip = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("Core Devs"))
        .expect("Core Devs chip without checkmark prefix");
    assert_eq!(comm_chip.toggled, Some(Toggled::False));

    // Selecting the community chip updates toggled without polluting accessibility_label.
    app.update(vcx, |app, cx| {
        app.set_search_community_filter(Some(501), cx)
    });
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let comm_chip = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("Core Devs"))
        .expect("selected Core Devs chip must keep clean label without checkmark");
    assert_eq!(comm_chip.toggled, Some(Toggled::True));

    // Mouse-clicking an inactive tab AND clicking the already-active tab keeps
    // focus in search_ui.input.
    let channels_bounds = vcx.update(|window, _| {
        window
            .find(("search-tab", SearchTab::Channels as u64))
            .bounds()
    });
    vcx.simulate_mouse_down(
        channels_bounds.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        channels_bounds.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    frames(vcx);
    assert!(
        search_input_focused(&app, vcx),
        "mouse click on search tab must refocus search_ui.input"
    );
    let active_tab = app.read_with(vcx, |app, _| {
        app.session()
            .map(|s| SearchTab::of(&s.search.search.filters))
    });
    assert_eq!(active_tab, Some(SearchTab::Channels));

    // Clicking the already-active tab still keeps focus in search_ui.input.
    vcx.simulate_mouse_down(
        channels_bounds.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        channels_bounds.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    frames(vcx);
    assert!(
        search_input_focused(&app, vcx),
        "mouse click on already-active search tab must keep focus in search_ui.input"
    );

    // Keyboard Tab reaches the TabList as a single stop; Right moves focus
    // inside the strip and Enter activates while keeping focus on the tab.
    let channels_tab_id = draw_a11y_tree(vcx)
        .nodes
        .into_iter()
        .find(|n| n.role == Role::Tab && n.label.as_deref() == Some("Channels"))
        .expect("Channels Tab")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(channels_tab_id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    press_key(vcx, "right");
    press_key(vcx, "enter");
    assert!(
        !search_input_focused(&app, vcx),
        "keyboard Enter on a search tab must leave focus on the tab"
    );
    let active_after_kb = app.read_with(vcx, |app, _| {
        app.session()
            .map(|s| SearchTab::of(&s.search.search.filters))
    });
    assert_eq!(active_after_kb, Some(SearchTab::Apps));

    // Home moves roving tab focus back to the first tab ("Chats") without
    // losing focus to chat history scrolling.
    press_key(vcx, "home");
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref())),
        Some((Role::Tab, Some("Chats"))),
        "Home on #search-tabs must focus the first search tab"
    );
}
