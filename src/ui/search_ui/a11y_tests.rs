//! Headless GPUI behavioral tests for global search combobox accessibility:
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
use crate::ui::frame_clock::take_slice_renders;
use crate::ui::keybindings::bind_keys;
use crate::ui::menu_states::{ChatMenuKind, ChatMenuState};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{HasPopup, NodeId, Role, Toggled};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AccessibleAction, AppContext, Entity, EntityInputHandler,
    Focusable, Modifiers, MouseButton, TestAppContext, VisualTestContext, px, size,
};
use quill::ids::{ChatId, FileId, MessageId, UserId};
use quill::search_tabs::SearchTab;
use quill::state::fetch::Fetch;
use quill::state::{
    PageFetch, PublicPostLimits, SearchMessageHit, SearchState, SearchSurface, StorySearchQuery,
    StorySearchState,
};
use quill::telegram::envelope::{
    AttachmentMenuBot, ChatKind, DocumentContent, MessageContent, ParsedCommunity, ParsedUser,
};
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
    open_demo_named(cx, "ready-chats", width, height)
}

fn open_demo_named(
    cx: &mut TestAppContext,
    name: &'static str,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    quill::lang::isolate_thread();
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named(name);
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

fn descendants_of(tree: &A11yTreeSnapshot, root_id: NodeId) -> Vec<&A11yNodeSnapshot> {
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

fn direct_children_of(tree: &A11yTreeSnapshot, root_id: NodeId) -> Vec<&A11yNodeSnapshot> {
    let by_id = node_map(tree);
    by_id
        .get(&root_id)
        .map(|root| {
            root.children
                .iter()
                .filter_map(|id| by_id.get(id).copied())
                .collect()
        })
        .unwrap_or_default()
}

fn focused_node(tree: &A11yTreeSnapshot) -> Option<&A11yNodeSnapshot> {
    let focus_id = tree.focus?;
    tree.nodes.iter().find(|node| node.id == focus_id)
}

fn find_node<'a>(tree: &'a A11yTreeSnapshot, role: Role, label: &str) -> &'a A11yNodeSnapshot {
    tree.nodes
        .iter()
        .find(|n| n.role == role && n.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing {role:?} node labeled {label:?}"))
}

fn search_tab_id(tree: &A11yTreeSnapshot, label: &str) -> NodeId {
    let tablist = find_node(tree, Role::TabList, "Search categories");
    descendants_of(tree, tablist.id)
        .into_iter()
        .find(|n| n.role == Role::Tab && n.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing search tab {label:?}"))
        .id
}

fn highlight(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<SearchRow> {
    app.read_with(vcx, |app, _| app.chat_list.keys.search_highlight())
}

fn active_search_tab(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<SearchTab> {
    app.read_with(vcx, |app, _| {
        app.session()
            .map(|s| SearchTab::of(&s.search.search.filters))
    })
}

fn a11y_action(vcx: &mut VisualTestContext, id: NodeId, action: AccessibleAction) {
    vcx.update(|window, cx| window.simulate_a11y_action(id, action, None, cx));
    frames(vcx);
}

fn click_button(
    vcx: &mut VisualTestContext,
    pos: gpui_kit::Point<gpui_kit::Pixels>,
    btn: MouseButton,
) {
    vcx.simulate_mouse_down(pos, btn, Modifiers::default());
    vcx.simulate_mouse_up(pos, btn, Modifiers::default());
    frames(vcx);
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

fn focus_search_input(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
}

fn seed_joined_channels(
    session: &mut quill::state::Session,
    base_id: i64,
    count: i64,
    prefix: &str,
    clear_existing: bool,
) {
    if clear_existing {
        for chat in session.chats.values_mut() {
            if chat.is_channel() {
                chat.main = None;
            }
        }
    }
    if let Some(template) = session.chats.values().next().cloned() {
        for ix in 0..count {
            let mut ch = template.clone();
            let id = base_id + ix;
            ch.id = ChatId(id);
            ch.title = format!("{prefix} {}", ix + 1);
            ch.main = Some(quill::state::ListPosition {
                order: 2_000_000 - ix,
                is_pinned: false,
            });
            ch.kind = ChatKind::Supergroup {
                supergroup_id: id,
                is_channel: true,
            };
            session.chats.insert(id, ch);
        }
    }
}

/// Tab inside an open `SearchConfirm` modal dialog to its confirm button (either
/// matching `exact_label` or the first non-"Cancel"/"Close" button) and press Enter.
fn confirm_search_dialog(vcx: &mut VisualTestContext, exact_label: Option<&str>) {
    let mut reached = false;
    for _ in 0..4 {
        let tree = draw_a11y_tree(vcx);
        let matches = focused_node(&tree).is_some_and(|n| {
            n.role == Role::Button
                && match exact_label {
                    Some(label) => n.label.as_deref() == Some(label),
                    None => !matches!(n.label.as_deref(), Some("Cancel" | "Close")),
                }
        });
        if matches {
            reached = true;
            break;
        }
        press_key(vcx, "tab");
    }
    assert!(
        reached,
        "Tab inside SearchConfirm dialog must reach confirm button ({exact_label:?})"
    );
    press_key(vcx, "enter");
}

#[gpui_kit::test]
fn tab_and_a11y_focus_do_not_expand_search_while_click_enter_down_and_typing_do(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-open-close");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    // Search input has Role::SearchInput and concise "Search" label matching its placeholder
    // (like Unigram's SearchField, without an extra "chats and messages" hint).
    let tree = draw_a11y_tree(vcx);
    let search_input_node = find_node(&tree, Role::SearchInput, "Search");
    assert_eq!(search_input_node.placeholder.as_deref(), Some("Search"));
    assert_eq!(search_input_node.description, None);
    let search_input_id = search_input_node.id;

    // Assistive-tech Action::Focus focuses the input WITHOUT expanding search.
    a11y_action(vcx, search_input_id, AccessibleAction::Focus);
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
    a11y_action(vcx, search_input_id, AccessibleAction::Focus);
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

    // Active IME composition in the closed search field lets Enter propagate to
    // the platform IME instead of opening search.
    focus_search_input(&app, vcx);
    app.update_in(vcx, |app, window, cx| {
        app.search_ui.input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "n", None, window, cx);
        });
    });
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));
    let enter_result = vcx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::KeyDown(gpui_kit::KeyDownEvent {
                keystroke: gpui_kit::Keystroke::parse_with_os("enter", crate::ui::host_os::HOST_OS)
                    .expect("valid key"),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        )
    });
    frames(vcx);
    assert!(
        enter_result.propagate && !app.read_with(vcx, |app, _| app.search_is_open()),
        "Enter during active IME composition must propagate without opening search"
    );
    app.update_in(vcx, |app, window, cx| {
        app.search_ui
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
    });
    frames(vcx);

    // Closed-field Enter opens search with highlight = None and no newline.
    press_key(vcx, "enter");
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    assert_eq!(highlight(&app, vcx), None);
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

    // Typing any character — including a leading space — into the closed search
    // field opens search instead of silently staying collapsed.
    focus_search_input(&app, vcx);
    vcx.simulate_input(" ");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.search_is_open()),
        "typing a space in the closed search field must open search"
    );
    press_key(vcx, "escape");
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));

    // Closed-field empty Down with cached recents already present selects row 0
    // immediately without waiting for draw to mutate selection.
    app.update(vcx, |app, _| {
        if let Some(session) = app.demo_session.as_mut() {
            session
                .search
                .search
                .top_chats
                .replace_data(vec![ChatId(12)]);
        }
    });
    focus_search_input(&app, vcx);
    press_key(vcx, "down");
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    assert_eq!(
        highlight(&app, vcx),
        Some(SearchRow::Top(ChatId(12))),
        "Down in empty closed search field must select existing row 0 immediately"
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption),
        "AccessKit focus must move to row 0 ListBoxOption via aria_active_descendant_for"
    );
    press_key(vcx, "escape");
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));

    // Cold open (no rows yet, `searchRecentlyFoundChats` in flight): drawing
    // never mutates selection; row 0 is chosen when the awaited RequestId lands
    // and `drain_search_initial_selection` runs.
    let recents_req = app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search.top_chats = Default::default();
            session.search.search.chat_ids.clear();
        }
        app.open_search_ui(window, cx);
        let req = app
            .demo_session
            .as_mut()
            .expect("demo session")
            .request_search(quill::state::RequestPurpose::SearchRecentlyFoundChats);
        app.chat_list.keys.wait_search_initial_first_row(vec![req]);
        cx.notify();
        req
    });
    frames(vcx);
    assert_eq!(
        highlight(&app, vcx),
        None,
        "drawing while recents are still in flight must not invent a selection"
    );
    // Apply the real TDLib response for `recents_req` and run the arrival drain.
    app.update(vcx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            std::sync::Arc::new(quill::diagnostics::MemorySink::new());
        let next_seq = app
            .demo_session
            .as_ref()
            .expect("demo session")
            .last_seq
            .saturating_add(1);
        let seq = std::sync::atomic::AtomicU64::new(next_seq);
        let json = format!(
            r#"{{"@type":"chats","@extra":"{}","total_count":2,"chat_ids":[11,12]}}"#,
            recents_req.0
        );
        let parsed = quill::telegram::client::copy_and_parse(&json, &seq, &sink)
            .expect("valid recents json");
        app.demo_session
            .as_mut()
            .expect("demo session")
            .apply(parsed);
        assert!(
            app.drain_search_initial_selection(cx),
            "arrival drain must select row 0 when awaited recents land"
        );
    });
    assert_eq!(
        highlight(&app, vcx),
        Some(SearchRow::Chat(ChatId(11))),
        "recents arrival must highlight row 0 before the next draw"
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption),
        "AccessKit focus must move to row 0 ListBoxOption once recents arrive"
    );

    // Late-answer safety: if the user blurs the search field while a slow
    // request is in flight, its later arrival must not hijack selection.
    let late_req = app.update_in(vcx, |app, window, cx| {
        app.close_search_ui(window, cx);
        app.open_search_ui(window, cx);
        let req = app
            .demo_session
            .as_mut()
            .expect("demo session")
            .request_search(quill::state::RequestPurpose::SearchRecentlyFoundChats);
        app.chat_list.keys.wait_search_initial_first_row(vec![req]);
        window.blur(cx);
        cx.notify();
        req
    });
    frames(vcx);
    app.update(vcx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            std::sync::Arc::new(quill::diagnostics::MemorySink::new());
        let next_seq = app
            .demo_session
            .as_ref()
            .expect("demo session")
            .last_seq
            .saturating_add(1);
        let seq = std::sync::atomic::AtomicU64::new(next_seq);
        let json = format!(
            r#"{{"@type":"chats","@extra":"{}","total_count":1,"chat_ids":[11]}}"#,
            late_req.0
        );
        let parsed = quill::telegram::client::copy_and_parse(&json, &seq, &sink)
            .expect("valid late recents json");
        app.demo_session
            .as_mut()
            .expect("demo session")
            .apply(parsed);
        assert!(
            !app.drain_search_initial_selection(cx),
            "late recents arrival after blur must not select a row"
        );
    });
    assert_eq!(highlight(&app, vcx), None);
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
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Chat(ChatId(11))));
    let tree = draw_a11y_tree(vcx);
    let chats_lb = find_node(&tree, Role::ListBox, "Chats");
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
    assert_eq!(highlight(&app, vcx), None);
    let tree = draw_a11y_tree(vcx);
    assert_eq!(focused_node(&tree).map(|n| n.role), Some(Role::SearchInput));

    // Another Up with nothing selected must stay a no-op (never jump back to row 0).
    press_key(vcx, "up");
    assert_eq!(
        highlight(&app, vcx),
        None,
        "Up with no search result selected must do nothing"
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(focused_node(&tree).map(|n| n.role), Some(Role::SearchInput));

    // Down again, then typing (InputEvent::Change) resets highlight to None.
    press_key(vcx, "down");
    assert!(highlight(&app, vcx).is_some());
    vcx.simulate_input("b");
    frames(vcx);
    assert_eq!(highlight(&app, vcx), None);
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
    assert!(highlight(&app, vcx).is_some());
    // Conversation-only redraw keeps AppSlice::Sidebar cached, exercising
    // real cached A11y::replay while a search row holds ActiveDescendant.
    let (conversation_slice, _) = app
        .read_with(vcx, |app, _| app.slices.conversation_ids())
        .expect("conversation slice");
    let _ = take_slice_renders();
    vcx.update(|_, cx| cx.notify(conversation_slice));
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
    });
    let renders = take_slice_renders();
    assert!(
        renders.contains_key("conversation"),
        "expected conversation redraw to exercise cached sidebar replay: {renders:?}"
    );
    assert!(
        !renders.contains_key("sidebar"),
        "sidebar must stay cached during conversation-only redraw: {renders:?}"
    );
    let tree = vcx.update(|window, _| window.a11y_tree_snapshot().expect("snapshot"));
    assert_eq!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption),
        "cached sidebar replay while highlighted must preserve ActiveDescendant"
    );

    // Move focus to search-clear button via Tab -> fires InputEvent::Blur.
    press_key(vcx, "tab");
    assert!(!search_input_focused(&app, vcx));
    assert_eq!(
        highlight(&app, vcx),
        None,
        "InputEvent::Blur must clear search_highlight"
    );
    // Exercise cached AppSlice::Sidebar replay after Blur via another
    // conversation-only redraw so stale ActiveDescendant cannot leak back.
    frames(vcx);
    let _ = take_slice_renders();
    vcx.update(|_, cx| cx.notify(conversation_slice));
    vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
    });
    let renders = take_slice_renders();
    assert!(
        renders.contains_key("conversation"),
        "expected conversation redraw after Blur: {renders:?}"
    );
    assert!(
        !renders.contains_key("sidebar"),
        "sidebar must stay cached during post-Blur conversation redraw: {renders:?}"
    );
    let tree = vcx.update(|window, _| window.a11y_tree_snapshot().expect("snapshot"));
    assert_ne!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption),
        "cached sidebar replay after Blur must not keep stale ActiveDescendant"
    );
}

#[gpui_kit::test]
fn sections_have_external_headings_pure_named_listboxes_actions_and_secret_preview(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-sections-actions");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    // Seed top_people + recents + a reply draft + a secret chat so we verify
    // Recents + Frequent contacts headings, horizontal ListBox, draft a11y
    // formatting, and secret-chat preview parity with visual rows.
    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            if let Some(chat) = session.chats.get_mut(&11) {
                chat.title = "Ada Lovelace".into();
                chat.unread_count = 0;
                chat.draft = Some(quill::telegram::envelope::ChatDraft {
                    body: quill::telegram::envelope::DraftBody::Text("see you soon".into()),
                    reply: Some(quill::telegram::envelope::DraftReply {
                        message_id: quill::ids::MessageId(1),
                        quote: None,
                        item: quill::composer::ReplyItem::Message,
                    }),
                    suggested_post: None,
                    date: 1,
                });
                chat.notification_settings =
                    quill::telegram::envelope::ChatNotificationSettings::default()
                        .with_mute_for(quill::telegram::envelope::MUTE_FOREVER);
            }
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
    let _ = find_node(&tree, Role::Heading, "Frequent contacts");
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Heading && n.label.as_deref() == Some("Recent"))
    );

    // Frequent contacts ListBox contains strictly ListBoxOption items; tiles
    // announce the full chat title and muted state (visual tiles stay short).
    let freq_lb = find_node(&tree, Role::ListBox, "Frequent contacts");
    assert_eq!(freq_lb.size_of_set, Some(2));
    let freq_desc = descendants_of(&tree, freq_lb.id);
    assert_eq!(freq_desc.len(), 2);
    assert!(freq_desc.iter().all(|n| n.role == Role::ListBoxOption));
    let chat_11_tag = quill::agent::ui_driver::redact::chat_tag(11);
    let top_tile_label = freq_desc
        .iter()
        .find(|n| n.tag.as_deref() == Some(chat_11_tag.as_str()))
        .and_then(|n| n.label.as_deref())
        .expect("ChatId(11) Frequent contacts option");
    assert!(
        top_tile_label.contains("Ada Lovelace") && top_tile_label.contains("Muted"),
        "Frequent contacts option must announce full title and Muted, got {top_tile_label:?}"
    );

    // Recent ListBox contains strictly ListBoxOption items (Clear button and
    // search-recent-remove are NOT inside the ListBox AccessKit subtree).
    let recents_lb = find_node(&tree, Role::ListBox, "Recent");
    assert_eq!(recents_lb.size_of_set, Some(2));
    let recent_desc = descendants_of(&tree, recents_lb.id);
    assert_eq!(recent_desc.len(), 2);
    assert!(recent_desc.iter().all(|n| n.role == Role::ListBoxOption));

    // Recent row with a reply draft formats it using the regular chat-list helper.
    let draft_recent_label = recent_desc
        .iter()
        .find(|n| n.tag.as_deref() == Some(chat_11_tag.as_str()))
        .and_then(|n| n.label.as_deref())
        .expect("ChatId(11) Recent option");
    assert!(
        draft_recent_label.contains("Ada Lovelace")
            && draft_recent_label.contains("Draft reply: see you soon"),
        "Recent draft row must use chat-list draft formatting, got {draft_recent_label:?}"
    );

    // Secret chat row begins with "Secret chat. " and includes its visual preview.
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
    assert!(
        !secret_preview.is_empty() && !secret_preview.eq_ignore_ascii_case("Secret chat"),
        "demo chat 12 should carry a non-fallback preview, got {secret_preview:?}"
    );
    assert!(
        secret_opt
            .label
            .as_deref()
            .unwrap_or("")
            .contains(&secret_preview),
        "secret chat search label must include visual preview {secret_preview:?}, got {:?}",
        secret_opt.label
    );

    // AccessKit Action::Focus focuses search_ui.input and highlights the option.
    let secret_opt_id = secret_opt.id;
    a11y_action(vcx, secret_opt_id, AccessibleAction::Focus);
    assert!(search_input_focused(&app, vcx));
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Chat(ChatId(12))));

    // AccessKit Action::Click opens the chat directly.
    a11y_action(vcx, secret_opt_id, AccessibleAction::Click);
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
    // While the menu is open, no stale ActiveDescendant points at the row;
    // Escape closes the menu, restores focus, preserves highlight, and reclaims ActiveDescendant.
    press_key(vcx, "down");
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Chat(ChatId(12))));
    let label_before_menu = focused_node(&draw_a11y_tree(vcx)).and_then(|n| n.label.clone());
    press_key(vcx, "shift-f10");
    let menu = app.read_with(vcx, |app, _| app.message_ui.menu.row_copy());
    assert_eq!(
        menu.map(|m| (m.chat_id, m.kind)),
        Some((ChatId(12), ChatMenuKind::RecentSearch))
    );
    assert_ne!(
        focused_node(&draw_a11y_tree(vcx)).map(|n| n.role),
        Some(Role::ListBoxOption),
        "open context menu must not leave stale ActiveDescendant on the search row"
    );
    press_key(vcx, "escape");
    assert!(!app.read_with(vcx, |app, _| app.context_menu_open()));
    assert!(search_input_focused(&app, vcx));
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Chat(ChatId(12))));
    assert_eq!(
        focused_node(&draw_a11y_tree(vcx)).and_then(|n| n.label.clone()),
        label_before_menu
    );

    // Invoke "Remove from Recent" -> removes ChatId(12), highlights neighbor ChatId(13),
    // and restores focus to search_ui.input.
    press_key(vcx, "shift-f10");
    let remove_center = vcx
        .debug_bounds("recent-menu-remove")
        .expect("recent-menu-remove menu item")
        .center();
    vcx.simulate_click(remove_center, Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.message_ui.menu.row().is_none()));
    assert!(search_input_focused(&app, vcx));
    assert_eq!(
        highlight(&app, vcx),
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
        highlight(&app, vcx),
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
    assert_eq!(highlight(&app, vcx), None);

    // Uncreated Saved Messages RecentSearch menu survives gone-target cleanup;
    // mouse-only Recent remove introduces no keyboard highlight; mouse-clicking
    // top-menu-remove on a keyboard-highlighted Top tile advances to its neighbor.
    let saved_id = ChatId(777);
    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.my_user_id = Some(saved_id.0);
            session.chats.remove(&saved_id.0);
            session.search.search.top_chats = Fetch::Ready(vec![ChatId(11), ChatId(12)]);
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12)];
        }
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        app.message_ui.menu.open_row(ChatMenuState::recent_search(
            saved_id,
            gpui_kit::point(px(100.), px(100.)),
        ));
        cx.notify();
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| {
            app.message_ui.menu.row().map(|m| (m.chat_id, m.kind))
        }),
        Some((saved_id, ChatMenuKind::RecentSearch))
    );
    press_key(vcx, "escape");

    app.update(vcx, |app, cx| {
        app.chat_list.keys.set_search_keyboard(None);
        app.message_ui.menu.open_row(ChatMenuState::recent_search(
            ChatId(11),
            gpui_kit::point(px(100.), px(100.)),
        ));
        cx.notify();
    });
    frames(vcx);
    let remove_bounds = vcx
        .debug_bounds("recent-menu-remove")
        .expect("recent-menu-remove bounds");
    vcx.simulate_click(remove_bounds.center(), Modifiers::default());
    frames(vcx);
    assert_eq!(
        highlight(&app, vcx),
        None,
        "mouse-only remove from Recent must not introduce keyboard highlight"
    );

    focus_search_input(&app, vcx);
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Top(ChatId(11))));
    press_key(vcx, "shift-f10");
    let top_remove = vcx
        .debug_bounds("top-menu-remove")
        .expect("top-menu-remove bounds");
    vcx.simulate_click(top_remove.center(), Modifiers::default());
    frames(vcx);
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Top(ChatId(12))));
    assert!(search_input_focused(&app, vcx));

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
        highlight(&app, vcx),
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

    // Seed 6 joined channels + 1 similar channel; leave ChatId(901) in
    // `chat_ids` on the Chats tab first so switching to Channels verifies both:
    // (1) Enter before redraw never activates a stale row from Chats;
    // (2) ChatId(901) in `chat_ids` is not poisoned out of idle Channels by `seen`.
    let (sixth_channel_id, similar_channel_id) = app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        let mut sixth = None;
        let mut similar = None;
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(ChatId(13));
            seed_joined_channels(session, 901, 6, "Joined Channel", true);
            sixth = Some(ChatId(906));
            if let Some(mut rec) = session.chats.values().next().cloned() {
                rec.id = ChatId(999);
                rec.title = "Recommended Digest".into();
                rec.main = None;
                rec.kind = ChatKind::Supergroup {
                    supergroup_id: 999,
                    is_channel: true,
                };
                session.chats.insert(999, rec);
                session.search.search.tabs.recommended = Fetch::Ready(vec![ChatId(999)]);
                session.search.search.chat_ids = vec![ChatId(901)];
                similar = Some(ChatId(999));
            }
        }
        (sixth, similar)
    });
    frames(vcx);
    // Switching tabs clears stale order immediately: Enter before the next
    // frame renders on an empty tab (Posts) must NOT activate stale ChatId(901).
    app.update_in(vcx, |app, window, cx| {
        app.pick_search_tab(SearchTab::Posts, cx);
        app.chat_list_open(window, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.search_is_open()),
        "Enter before redraw after switching tab must not activate a stale row from Chats"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(ChatId(13))
    );
    app.update(vcx, |app, cx| app.pick_search_tab(SearchTab::Channels, cx));
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let joined_lb = find_node(&tree, Role::ListBox, "Channels you joined");
    let joined_desc = descendants_of(&tree, joined_lb.id);
    assert_eq!(joined_desc.len(), 5);
    assert!(
        joined_desc.iter().any(|n| n
            .label
            .as_deref()
            .is_some_and(|l| l.contains("Joined Channel 1"))),
        "channel present in chat_ids must not be dropped from idle Channels tab by seen set"
    );
    assert!(joined_desc.iter().all(|n| n.role == Role::ListBoxOption));
    // Channels tab omits the redundant `"Channel, "` prefix on every channel row.
    assert!(
        joined_desc
            .iter()
            .all(|n| { !n.label.as_deref().unwrap_or("").starts_with("Channel, ") }),
        "Channels tab rows must omit redundant 'Channel, ' prefix"
    );

    // Down walks the 5 collapsed joined channels, then highlights the
    // "Show more" Role::Button outside the ListBox without redundant
    // aria_expanded state.
    press_key(vcx, "down");
    let first_channel = highlight(&app, vcx);
    assert!(matches!(first_channel, Some(SearchRow::Chat(_))));
    press_key(vcx, "shift-f10");
    assert!(
        !app.read_with(vcx, |app, _| app.context_menu_open()),
        "Shift+F10 on a Channels row with an empty query must not open a Recent context menu"
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption)
    );
    for _ in 0..5 {
        press_key(vcx, "down");
    }
    assert_eq!(highlight(&app, vcx), Some(SearchRow::ChannelsToggle));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref(), n.expanded)),
        Some((Role::Button, Some("Show more"), None)),
        "Down after 5th joined channel must focus the Show more button without aria_expanded"
    );

    // Enter on Show more expands Channels you joined and moves highlight onto
    // the newly revealed 6th channel while keeping focus in search_ui.input.
    press_key(vcx, "enter");
    frames(vcx);
    assert!(search_input_focused(&app, vcx));
    assert_eq!(
        highlight(&app, vcx),
        sixth_channel_id.map(SearchRow::Chat),
        "expanding Show more must highlight the 6th joined channel"
    );

    // Down from the 6th channel reaches "Show less" (also without aria_expanded);
    // Enter collapses back and keeps highlight on "Show more", then Down enters
    // Similar channels.
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::ChannelsToggle));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref(), n.expanded)),
        Some((Role::Button, Some("Show less"), None))
    );
    press_key(vcx, "enter");
    frames(vcx);
    assert_eq!(highlight(&app, vcx), Some(SearchRow::ChannelsToggle));
    press_key(vcx, "down");
    assert_eq!(
        highlight(&app, vcx),
        similar_channel_id.map(SearchRow::Chat),
        "Down after Show more must enter Similar channels"
    );

    // Inline nav buttons (Show more / Show less, LoadMore, Retry,
    // Search public stories) are arrow-only and must not enter Tab order.
    for _ in 0..8 {
        press_key(vcx, "tab");
        let tree = draw_a11y_tree(vcx);
        assert_ne!(
            focused_node(&tree).and_then(|n| n.label.as_deref()),
            Some("Show more"),
            "Show more must not be a Tab stop"
        );
    }
    focus_search_input(&app, vcx);

    // Switch to Files media tab with one hit + failed paging: verify month
    // Role::ListBox, File kind prefix + readable audio date, LoadMore arrow
    // reachability, and Enter fallback opening first media hit.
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
            session.search.search.tabs.next_offset = "page-2".into();
            session.search.search.tabs.paging = quill::state::SearchPaging::Failed;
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
                    .is_some_and(|l| l.starts_with("File, spec.pdf") && l.contains(" at "))
        })
        .expect("media ListBoxOption with File kind prefix and readable audio date");
    assert_eq!(media_opt.position_in_set, Some(0));

    // Down past the last media row reaches the LoadMore retry button; Enter
    // invokes retry without closing search or opening a chat.
    press_key(vcx, "down");
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::LoadMore));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref())),
        Some((Role::Button, Some("Try loading more search results again")))
    );
    press_key(vcx, "enter");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    assert_eq!(highlight(&app, vcx), None);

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
    let tablist = find_node(&tree, Role::TabList, "Search categories");
    let tabs: Vec<_> = descendants_of(&tree, tablist.id)
        .into_iter()
        .filter(|n| n.role == Role::Tab)
        .collect();
    assert!(tabs.len() >= 6);

    // Community filter chips expose clean accessibility_label (without "✓ ")
    // and proper toggled state.
    let all_chip = find_node(&tree, Role::Button, "All chats");
    assert_eq!(all_chip.toggled, Some(Toggled::True));
    let comm_chip = find_node(&tree, Role::Button, "Core Devs");
    assert_eq!(comm_chip.toggled, Some(Toggled::False));

    // Clicking the real community chip updates toggled without polluting accessibility_label.
    vcx.simulate_click(
        comm_chip.bounds.expect("Core Devs chip bounds").center(),
        Modifiers::default(),
    );
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let comm_chip = find_node(&tree, Role::Button, "Core Devs");
    assert_eq!(comm_chip.toggled, Some(Toggled::True));

    // Mouse-clicking an inactive tab AND clicking the already-active tab keeps
    // focus in search_ui.input.
    let channels_bounds = vcx.update(|window, _| {
        window
            .find(("search-tab", SearchTab::Channels as u64))
            .bounds()
    });
    click_button(vcx, channels_bounds.center(), MouseButton::Left);
    assert!(
        search_input_focused(&app, vcx),
        "mouse click on search tab must refocus search_ui.input"
    );
    let active_tab = active_search_tab(&app, vcx);
    assert_eq!(active_tab, Some(SearchTab::Channels));

    // Clicking the already-active tab still keeps focus in search_ui.input.
    click_button(vcx, channels_bounds.center(), MouseButton::Left);
    assert!(
        search_input_focused(&app, vcx),
        "mouse click on already-active search tab must keep focus in search_ui.input"
    );

    // Keyboard Tab reaches the TabList as a single stop; Right moves focus
    // inside the strip and Enter activates while keeping focus on the tab.
    let channels_tab_id = search_tab_id(&draw_a11y_tree(vcx), "Channels");
    a11y_action(vcx, channels_tab_id, AccessibleAction::Focus);
    press_key(vcx, "right");
    press_key(vcx, "enter");
    assert!(
        !search_input_focused(&app, vcx),
        "keyboard Enter on a search tab must leave focus on the tab"
    );
    let active_after_kb = active_search_tab(&app, vcx);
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

    // RTL `#search-tabs`: tabs lay out right-to-left (decreasing x), active tab
    // is revealed in the viewport, Left moves forward, Right moves back, End
    // scrolls to the far end, and close/reopen re-reveals the active tab.
    // LayoutDirection is always restored to LTR before assertions.
    app.update(vcx, |app, cx| app.pick_search_tab(SearchTab::Chats, cx));
    vcx.update(|_, cx| gpui_kit::base::LayoutDirection::Rtl.set_global(cx));
    frames(vcx);
    let rtl_viewport = app.read_with(vcx, |app, _| app.search_ui.tabs_scroll.bounds());
    let rtl_max_offset = app.read_with(vcx, |app, _| app.search_ui.tabs_scroll.max_offset().x);
    let chats_rtl = vcx.update(|w, _| w.find(("search-tab", SearchTab::Chats as u64)).bounds());
    let channels_rtl =
        vcx.update(|w, _| w.find(("search-tab", SearchTab::Channels as u64)).bounds());
    let apps_rtl = vcx.update(|w, _| w.find(("search-tab", SearchTab::Apps as u64)).bounds());
    let rtl_chats_id = search_tab_id(&draw_a11y_tree(vcx), "Chats");
    a11y_action(vcx, rtl_chats_id, AccessibleAction::Focus);
    press_key(vcx, "left");
    let after_rtl_left = focused_node(&draw_a11y_tree(vcx)).and_then(|n| n.label.clone());
    press_key(vcx, "right");
    let after_rtl_right = focused_node(&draw_a11y_tree(vcx)).and_then(|n| n.label.clone());
    press_key(vcx, "end");
    let last_tab = SearchTab::strip(false).last().copied().expect("last tab");
    let end_rtl_bounds = vcx.update(|w, _| w.find(("search-tab", last_tab as u64)).bounds());
    app.update_in(vcx, |app, window, cx| app.close_search_ui(window, cx));
    frames(vcx);
    app.update_in(vcx, |app, window, cx| app.open_search_ui(window, cx));
    frames(vcx);
    let reopened_viewport = app.read_with(vcx, |app, _| app.search_ui.tabs_scroll.bounds());
    let reopened_chats_rtl =
        vcx.update(|w, _| w.find(("search-tab", SearchTab::Chats as u64)).bounds());
    vcx.update(|_, cx| gpui_kit::base::LayoutDirection::Ltr.set_global(cx));

    assert!(
        rtl_max_offset > px(0.),
        "RTL search tabs must overflow horizontally to exercise scrolling: max_offset={rtl_max_offset:?}"
    );
    assert!(
        chats_rtl.left() > channels_rtl.left() && channels_rtl.left() > apps_rtl.left(),
        "RTL search tabs must lay out right-to-left: chats={chats_rtl:?} channels={channels_rtl:?} apps={apps_rtl:?}"
    );
    assert!(
        chats_rtl.right() <= rtl_viewport.right() + px(1.)
            && chats_rtl.left() >= rtl_viewport.left() - px(1.),
        "RTL active tab (Chats) must be visible in viewport: tab={chats_rtl:?} viewport={rtl_viewport:?}"
    );
    assert_eq!(after_rtl_left.as_deref(), Some("Channels"));
    assert_eq!(after_rtl_right.as_deref(), Some("Chats"));
    assert!(
        end_rtl_bounds.left() >= rtl_viewport.left() - px(1.)
            && end_rtl_bounds.right() <= rtl_viewport.right() + px(1.),
        "RTL End + scroll_to_item must reveal the last tab: tab={end_rtl_bounds:?} viewport={rtl_viewport:?}"
    );
    assert!(
        reopened_chats_rtl.right() <= reopened_viewport.right() + px(1.)
            && reopened_chats_rtl.left() >= reopened_viewport.left() - px(1.),
        "reopening search in RTL after scrolling to End must reveal Chats: tab={reopened_chats_rtl:?} viewport={reopened_viewport:?}"
    );
}

#[gpui_kit::test]
fn caret_selection_edge_delete_and_click_return_a11y_focus_to_search_input(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-caret-return");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    // Open search and type a query with results so the top-people strip is hidden.
    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        app.search_ui
            .input
            .update(cx, |input, cx| input.set_value("a", window, cx));
        app.sync_search_query("a", cx);
    });
    frames(vcx);
    let seed_query = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.chats.values().next().map(|c| c.title.clone()))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "a".to_string())
    });
    let short_query: String = seed_query.chars().take(3).collect();
    app.update_in(vcx, |app, window, cx| {
        app.search_ui.input.update(cx, |input, cx| {
            input.set_value(short_query.clone(), window, cx);
        });
        app.sync_search_query(&short_query, cx);
    });
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.chat_list.keys.search_rows().is_empty()),
        "query must produce at least one search result row"
    );

    let highlight_first_row = |vcx: &mut VisualTestContext| {
        press_key(vcx, "down");
        assert!(highlight(&app, vcx).is_some());
        assert_eq!(
            focused_node(&draw_a11y_tree(vcx)).map(|n| n.role),
            Some(Role::ListBoxOption)
        );
    };
    let assert_returns_to_input = |vcx: &mut VisualTestContext, what: &str| {
        assert_eq!(
            highlight(&app, vcx),
            None,
            "{what} must clear result highlight"
        );
        assert_eq!(
            focused_node(&draw_a11y_tree(vcx)).map(|n| n.role),
            Some(Role::SearchInput),
            "{what} must return AccessKit focus to Role::SearchInput"
        );
    };

    // Left moves caret in the field AND returns AccessKit focus to SearchInput.
    press_key(vcx, "end");
    highlight_first_row(vcx);
    let cursor_before_left = app.read_with(vcx, |app, cx| app.search_ui.input.read(cx).cursor());
    assert!(cursor_before_left > 0);
    press_key(vcx, "left");
    assert!(
        app.read_with(vcx, |app, cx| app.search_ui.input.read(cx).cursor()) < cursor_before_left
    );
    assert_returns_to_input(vcx, "Left");

    for key in ["right", "home", "end", "shift-left"] {
        highlight_first_row(vcx);
        press_key(vcx, key);
        assert_returns_to_input(vcx, key);
    }

    highlight_first_row(vcx);
    vcx.dispatch_action(gpui_kit::component::input::SelectAll);
    frames(vcx);
    assert_returns_to_input(vcx, "SelectAll");

    // Backspace at byte 0 (no text change) still returns focus to SearchInput.
    press_key(vcx, "home");
    highlight_first_row(vcx);
    press_key(vcx, "backspace");
    assert_returns_to_input(vcx, "no-op Backspace");

    // Clicking inside the open search field returns focus to SearchInput.
    highlight_first_row(vcx);
    let field_center = draw_a11y_tree(vcx)
        .nodes
        .iter()
        .find(|n| n.role == Role::SearchInput)
        .and_then(|n| n.bounds)
        .expect("search input bounds")
        .center();
    vcx.simulate_click(field_center, Modifiers::default());
    frames(vcx);
    assert_returns_to_input(vcx, "left-clicking open search field");

    // Bare modifier press (e.g. Ctrl to silence NVDA speech) and Copy preserve highlight.
    highlight_first_row(vcx);
    let highlighted_before_mod = highlight(&app, vcx);
    vcx.simulate_modifiers_change(Modifiers::control());
    vcx.simulate_modifiers_change(Modifiers::none());
    frames(vcx);
    assert_eq!(highlight(&app, vcx), highlighted_before_mod);
    assert_eq!(
        focused_node(&draw_a11y_tree(vcx)).map(|n| n.role),
        Some(Role::ListBoxOption)
    );

    vcx.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::input::Copy), cx);
    });
    frames(vcx);
    assert_eq!(highlight(&app, vcx), highlighted_before_mod);
    assert_eq!(
        focused_node(&draw_a11y_tree(vcx)).map(|n| n.role),
        Some(Role::ListBoxOption)
    );

    // Undo and Cut return focus to SearchInput.
    vcx.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::input::Undo), cx);
    });
    frames(vcx);
    assert_returns_to_input(vcx, "Undo");

    highlight_first_row(vcx);
    vcx.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::input::Cut), cx);
    });
    frames(vcx);
    assert_returns_to_input(vcx, "Cut");
}

#[gpui_kit::test]
fn clear_recent_button_tab_order_context_menu_and_modal_confirm_dialog(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m5-clear-recent-dialog");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search = SearchState::default();
            session.open_search();
            session.search.search.top_chats = Fetch::Ready(vec![]);
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12)];
            session.search.search.surface = SearchSurface::Recents;
        }
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    });
    frames(vcx);

    // Tab from Search -> Close search -> Search tabs -> "Clear recent searches".
    let mut reached_clear = false;
    for _ in 0..8 {
        press_key(vcx, "tab");
        let tree = draw_a11y_tree(vcx);
        if focused_node(&tree).is_some_and(|n| {
            n.role == Role::Button && n.label.as_deref() == Some("Clear recent searches")
        }) {
            reached_clear = true;
            break;
        }
    }
    assert!(
        reached_clear,
        "Tab from search input must reach the 'Clear recent searches' button"
    );

    // Activating the Clear button opens the modal Dialog ("Recent") and traps focus.
    press_key(vcx, "enter");
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let dialog = find_node(&tree, Role::Dialog, "Recent");
    let dialog_desc = descendants_of(&tree, dialog.id);
    assert!(
        dialog_desc.iter().any(|n| {
            n.role == Role::Label
                && n.value.as_deref() == Some(quill::lang::tr(quill::lang::keys::RECENT_CLEAR_SURE))
                && n.bounds
                    .is_some_and(|b| b.size.width > px(0.) && b.size.height > px(0.))
        }),
        "SearchConfirm dialog must expose its body question as Role::Label value with bounds for AccessKit"
    );
    let mut dialog_buttons: Vec<&str> = dialog_desc
        .iter()
        .filter(|n| n.role == Role::Button)
        .filter_map(|n| n.label.as_deref())
        .collect();
    dialog_buttons.sort_unstable();
    assert_eq!(
        dialog_buttons,
        vec!["Cancel", "Clear all"],
        "SearchConfirm dialog must expose only Cancel and confirm buttons (no redundant Close button)"
    );
    let focused_id = focused_node(&tree).map(|n| n.id);
    assert!(
        focused_id == Some(dialog.id) || dialog_desc.iter().any(|n| Some(n.id) == focused_id),
        "SearchConfirm modal dialog must trap focus, got {:?}",
        focused_node(&tree).map(|n| (n.role, n.label.clone()))
    );

    // Escape cancels without clearing Recents and restores focus to the Clear button.
    press_key(vcx, "escape");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| {
            app.session()
                .map(|s| s.search.search.chat_ids.clone())
                .unwrap_or_default()
        }),
        vec![ChatId(11), ChatId(12)],
        "Escape must cancel ClearRecents without clearing recent chats"
    );
    let tree = draw_a11y_tree(vcx);
    assert!(
        !tree.nodes.iter().any(|n| n.role == Role::Dialog),
        "SearchConfirm dialog must close on Escape"
    );
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref())),
        Some((Role::Button, Some("Clear recent searches"))),
        "canceling SearchConfirm from Clear button must restore focus to that button"
    );

    // From a highlighted Recent row, Shift+F10 exposes "Clear all" which opens
    // the same modal Dialog; confirming it clears Recents and returns focus
    // cleanly to search_ui.input.
    focus_search_input(&app, vcx);
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Chat(ChatId(11))));
    press_key(vcx, "shift-f10");
    let clear_all_center = vcx
        .debug_bounds("recent-menu-clear-all")
        .expect("recent-menu-clear-all menu item")
        .center();
    vcx.simulate_click(clear_all_center, Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.message_ui.menu.row().is_none()));
    let tree = draw_a11y_tree(vcx);
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Dialog && n.label.as_deref() == Some("Recent")),
        "recent-menu-clear-all must open the SearchConfirm modal dialog"
    );

    // Tab inside the modal dialog to the destructive "Clear all" button, then
    // press Enter to confirm; Recents clears and focus returns to search_ui.input.
    confirm_search_dialog(vcx, Some("Clear all"));
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| {
            app.session().is_some_and(|s| {
                s.search.search.chat_ids.is_empty() && s.search.search.confirm.is_none()
            })
        }),
        "confirming SearchConfirm must clear recent chats and dismiss the prompt"
    );
    assert!(
        search_input_focused(&app, vcx),
        "confirming ClearRecents must return focus cleanly to search_ui.input"
    );
    assert_eq!(highlight(&app, vcx), None);
}

#[gpui_kit::test]
fn filter_bar_buttons_and_paid_posts_button_accessibility_metadata(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m5-filter-and-paid-posts");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(ChatId(13));
            session.search.search.query = "rust".into();
        }
        cx.notify();
    });
    frames(vcx);

    // "This Chat" is an action button (no toggle state), while the chat-type
    // and date filter buttons declare HasPopup::Menu.
    let tree = draw_a11y_tree(vcx);
    let this_chat = find_node(&tree, Role::Button, "This Chat");
    assert_eq!(
        this_chat.toggled, None,
        "This Chat button must not advertise a toggle state"
    );

    let type_menu = find_node(&tree, Role::Button, "All chats");
    assert_eq!(
        type_menu.has_popup,
        Some(HasPopup::Menu),
        "All chats filter button must expose HasPopup::Menu"
    );

    let date_menu = find_node(&tree, Role::Button, "Any time");
    assert_eq!(
        date_menu.has_popup,
        Some(HasPopup::Menu),
        "Any time filter button must expose HasPopup::Menu"
    );

    // Switch to Posts tab with exceeded free limits and a Premium account:
    // the paid search button announces the pluralized Star price.
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.payments.premium_option = Some(true);
            session.search.search.filters = SearchTab::Posts.apply(session.search.search.filters);
            session.search.search.accept_messages(Vec::new(), false);
            session.search.search.note_public_limits(true);
            session.search.search.tabs.limits = Fetch::Ready(PublicPostLimits {
                daily_free: 2,
                remaining_free: 0,
                next_free_in: 3600,
                star_count: 10,
                current_query_free: false,
            });
        }
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let _ = find_node(&tree, Role::Button, "Search public posts for 10 Stars");

    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search.tabs.limits = Fetch::Ready(PublicPostLimits {
                daily_free: 2,
                remaining_free: 0,
                next_free_in: 3600,
                star_count: 1,
                current_query_free: false,
            });
        }
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let paid_btn = find_node(&tree, Role::Button, "Search public posts for 1 Star");

    // Activating the paid button via keyboard opens SearchConfirm::PaidPostSearch
    // modal dialog; confirming it clears the confirmation state and returns
    // focus to search_ui.input while search stays open.
    a11y_action(vcx, paid_btn.id, AccessibleAction::Focus);
    press_key(vcx, "enter");
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let dialog = find_node(
        &tree,
        Role::Dialog,
        quill::lang::tr(quill::lang::keys::Q_CHAT_SEARCH_PUBLIC_POSTS_WITH_STARS),
    );
    assert!(
        !search_input_focused(&app, vcx),
        "modal PaidPostSearch dialog must move focus out of search_ui.input"
    );
    // Focusing the dialog container (not the pay button) and pressing Enter
    // must NOT spend Stars or close the dialog.
    a11y_action(vcx, dialog.id, AccessibleAction::Focus);
    press_key(vcx, "enter");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| {
            app.session().is_some_and(|s| {
                matches!(
                    s.search.search.confirm,
                    Some(quill::state::SearchConfirm::PaidPostSearch { price: 1, .. })
                )
            })
        }),
        "Enter on the PaidPostSearch dialog itself must not pay Stars or dismiss the prompt"
    );
    let tree = draw_a11y_tree(vcx);
    assert!(
        tree.nodes.iter().any(|n| n.role == Role::Dialog),
        "PaidPostSearch dialog must remain open after unfocused dialog-level Enter"
    );
    // Explicitly tabbing to the pay button and pressing Enter confirms and
    // returns focus cleanly to search_ui.input.
    let pay_label =
        quill::lang::tr_with(quill::lang::keys::Q_CHAT_SEARCH_FOR, &[("paid_price", "1")]);
    confirm_search_dialog(vcx, Some(pay_label.as_str()));
    assert!(
        app.read_with(vcx, |app, _| {
            app.session()
                .is_some_and(|s| s.search.search.confirm.is_none())
        }),
        "confirming PaidPostSearch dialog must clear search confirmation state"
    );
    assert!(
        app.read_with(vcx, |app, _| app.search_is_open()),
        "confirming PaidPostSearch must keep search open"
    );
    assert!(
        search_input_focused(&app, vcx),
        "confirming PaidPostSearch dialog must return focus to search_ui.input"
    );
    assert_eq!(
        highlight(&app, vcx),
        None,
        "confirming PaidPostSearch dialog must leave search_highlight cleared"
    );
}

#[gpui_kit::test]
fn apps_tab_unifies_onto_search_row_with_headings_listboxes_dedup_and_retry(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-apps-tab");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.users.insert(
                801,
                ParsedUser {
                    id: 801,
                    first_name: "Wallet".into(),
                    username: "walletbot".into(),
                    is_bot: true,
                    ..ParsedUser::default()
                },
            );
            session.users.insert(
                802,
                ParsedUser {
                    id: 802,
                    first_name: "Weather".into(),
                    username: "weatherbot".into(),
                    is_bot: true,
                    ..ParsedUser::default()
                },
            );
            session.bots.web_apps.attachment_menu_bots = vec![AttachmentMenuBot {
                bot_user_id: 801,
                name: "Wallet".into(),
                supports_self_chat: true,
                supports_user_chats: false,
                supports_bot_chats: false,
                supports_group_chats: false,
                supports_channel_chats: false,
                request_write_access: false,
                is_added: true,
                show_in_attachment_menu: true,
                show_in_side_menu: false,
                icon: None,
            }];
            // Include 801 in both lists to verify SearchRow::App deduplication.
            session.bots.web_apps.grossing = Fetch::Ready(vec![801, 802]);
            session.search.search.filters = SearchTab::Apps.apply(session.search.search.filters);
        }
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Heading && n.label.as_deref() == Some("Apps you use")),
        "Apps you use must expose an external Role::Heading"
    );
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Heading && n.label.as_deref() == Some("Grossing apps")),
        "Grossing apps must expose an external Role::Heading"
    );

    let used_list = find_node(&tree, Role::ListBox, "Apps you use");
    let used_opts: Vec<_> = direct_children_of(&tree, used_list.id);
    assert_eq!(used_opts.len(), 1);
    assert_eq!(used_opts[0].role, Role::ListBoxOption);
    assert_eq!(
        used_opts[0].label.as_deref(),
        Some("Wallet, @walletbot"),
        "app row label must use flat comma-separated parts without middle dot"
    );

    let top_list = find_node(&tree, Role::ListBox, "Grossing apps");
    let top_opts: Vec<_> = direct_children_of(&tree, top_list.id);
    assert_eq!(
        top_opts.len(),
        1,
        "bot already shown in Apps you use must be deduplicated from Grossing apps"
    );
    assert_eq!(top_opts[0].role, Role::ListBoxOption);
    assert_eq!(top_opts[0].label.as_deref(), Some("Weather, @weatherbot"));

    // Down/Up navigate across both Apps sections with ActiveDescendant.
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::App(801)));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref())),
        Some((Role::ListBoxOption, Some("Wallet, @walletbot")))
    );

    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::App(802)));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref())),
        Some((Role::ListBoxOption, Some("Weather, @weatherbot")))
    );

    press_key(vcx, "up");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::App(801)));

    // Failed grossing fetch exposes Retry as a Role::Button reachable via arrow keys.
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.bots.web_apps.attachment_menu_bots.clear();
            session.bots.web_apps.grossing = Fetch::Failed {
                error: "timeout".into(),
                stale: None,
            };
        }
        app.chat_list.keys.set_search_keyboard(None);
        cx.notify();
    });
    frames(vcx);

    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::AppsRetry));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref())),
        Some((Role::Button, Some("Retry")))
    );
    press_key(vcx, "enter");
    assert_eq!(highlight(&app, vcx), None);
}

#[gpui_kit::test]
fn public_stories_section_unifies_prompt_and_found_stories_onto_search_row(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-public-stories");
    let (app, mut vcx) = open_demo_named(cx, "ready-story-viewer", 1100., 800.);
    let vcx = &mut vcx;

    // Typed #tag shows the Public stories heading and arrow-navigable prompt button.
    app.update_in(vcx, |app, window, cx| {
        app.close_story_viewer(cx);
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search.query = "#sunset".into();
            session.search.search.chat_ids.clear();
            session.search.search.public_chat_ids.clear();
            session.search.search.messages.clear();
            session.stories.search = None;
        }
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    assert!(
        tree.nodes
            .iter()
            .any(|n| n.role == Role::Heading && n.label.as_deref() == Some("Public stories")),
        "Public stories must expose an external Role::Heading"
    );
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::StorySearchGo));
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| (n.role, n.label.as_deref())),
        Some((Role::Button, Some("Search public stories for #sunset")))
    );
    press_key(vcx, "enter");
    assert_eq!(highlight(&app, vcx), None);

    // Seed two real demo stories (plus a duplicate of the first) as search hits.
    let seeded_keys: Vec<(i64, i32)> = app.update(vcx, |app, cx| {
        let Some(session) = app.demo_session.as_mut() else {
            return Vec::new();
        };
        let mut keys: Vec<(i64, i32)> = session.stories.stories.keys().copied().collect();
        keys.sort_unstable();
        keys.truncate(2);
        let mut with_dup = keys.clone();
        if let Some(&first) = keys.first() {
            with_dup.push(first);
        }
        session.stories.search = Some(StorySearchState {
            query: StorySearchQuery::Tag("#sunset".into()),
            stories: with_dup,
            total_count: keys.len() as i32,
            next_offset: String::new(),
            page: PageFetch::Idle,
        });
        cx.notify();
        keys
    });
    assert_eq!(
        seeded_keys.len(),
        2,
        "demo session must have at least two stories"
    );
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let list = find_node(&tree, Role::ListBox, "Public stories");
    let options = direct_children_of(&tree, list.id);
    assert_eq!(
        options.len(),
        2,
        "duplicate story hit must be deduplicated inside Public stories ListBox"
    );
    assert!(options.iter().all(|n| n.role == Role::ListBoxOption));
    assert!(
        options
            .iter()
            .all(|n| n.label.as_deref().is_some_and(|l| !l.is_empty())),
        "found story options must have non-empty accessible labels"
    );

    // Down twice selects the second story with ActiveDescendant; Enter opens it in the viewer.
    press_key(vcx, "down");
    assert_eq!(
        highlight(&app, vcx),
        Some(SearchRow::Story(ChatId(seeded_keys[0].0), seeded_keys[0].1))
    );
    press_key(vcx, "down");
    assert_eq!(
        highlight(&app, vcx),
        Some(SearchRow::Story(ChatId(seeded_keys[1].0), seeded_keys[1].1))
    );
    let tree = draw_a11y_tree(vcx);
    assert_eq!(
        focused_node(&tree).map(|n| n.role),
        Some(Role::ListBoxOption)
    );

    press_key(vcx, "enter");
    assert_eq!(
        app.read_with(vcx, |app, _| {
            app.stories
                .viewer
                .current()
                .map(|item| (item.chat_id.0, item.story_id))
        }),
        Some(seeded_keys[1]),
        "Enter on highlighted Public stories row must open that story in the viewer"
    );

    // Scroll-reveal: close viewer, seed many chats above Public stories plus 12
    // found stories so both `results_scroll` and inner `found_scroll` overflow.
    // `AccessibleAction::ScrollIntoView` on the last hidden story scrolls both
    // viewports without changing highlight or focus.
    app.update_in(vcx, |app, window, cx| {
        app.close_story_viewer(cx);
        if let Some(session) = app.demo_session.as_mut() {
            let mut chat_ids: Vec<ChatId> = session.chats.keys().copied().map(ChatId).collect();
            chat_ids.sort_by_key(|c| c.0);
            session.search.search.chat_ids = chat_ids;
            if let Some(template) = session.stories.stories.values().next().cloned() {
                let mut long_hits = Vec::new();
                for ix in 0..12i32 {
                    let key = (seeded_keys[0].0, 5000 + ix);
                    let mut story = template.clone();
                    story.id = key.1;
                    session.stories.stories.insert(key, story);
                    long_hits.push(key);
                }
                session.stories.search = Some(StorySearchState {
                    query: StorySearchQuery::Tag("#sunset".into()),
                    stories: long_hits,
                    total_count: 12,
                    next_offset: String::new(),
                    page: PageFetch::Idle,
                });
            }
        }
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        app.chat_list.keys.set_search_keyboard(None);
        cx.notify();
    });
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let list = find_node(&tree, Role::ListBox, "Public stories");
    let last_story_id = direct_children_of(&tree, list.id)
        .last()
        .expect("last story option")
        .id;
    assert_eq!(
        app.read_with(vcx, |app, _| app.stories.found_scroll.offset().y),
        px(0.)
    );
    a11y_action(vcx, last_story_id, AccessibleAction::ScrollIntoView);
    assert!(
        app.read_with(vcx, |app, _| app.stories.found_scroll.offset().y) < px(0.),
        "ScrollIntoView on hidden story must scroll inner found_scroll"
    );
    assert!(
        app.read_with(vcx, |app, _| app.search_ui.results_scroll.offset().y) < px(0.),
        "ScrollIntoView on hidden story below chats must scroll outer results_scroll"
    );
    assert_eq!(
        highlight(&app, vcx),
        None,
        "ScrollIntoView must not change search highlight"
    );
}

#[gpui_kit::test]
fn search_overlays_block_interactions_and_search_clear_preserves_right_panel(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-overlays-and-clear");
    let (app, mut vcx) = open_demo_named(cx, "ready-story-viewer", 1100., 800.);
    let vcx = &mut vcx;

    // Seed search with results under the open story-viewer overlay.
    let open_before = app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.open_chat(ChatId(13));
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12)];
            session.search.search.surface = SearchSurface::Recents;
        }
        cx.notify();
        app.open_chat_id()
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.viewer.is_open()));

    // Under story-viewer, real Enter (`PressEnter` + `ChatListOpen`), Down, and
    // Shift+F10 must NOT activate or mutate search behind the overlay.
    press_key(vcx, "down");
    press_key(vcx, "enter");
    press_key(vcx, "shift-f10");
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    assert_eq!(app.read_with(vcx, |app, _| app.open_chat_id()), open_before);
    assert_eq!(highlight(&app, vcx), None);
    assert!(!app.read_with(vcx, |app, _| app.context_menu_open()));

    // Close story-viewer, seed Channels tab (with Show more nav button), capture
    // node IDs, then open Settings over search.
    app.update_in(vcx, |app, window, cx| {
        app.close_story_viewer(cx);
        if let Some(session) = app.demo_session.as_mut() {
            seed_joined_channels(session, 930, 6, "Overlay Channel", false);
        }
        app.pick_search_tab(SearchTab::Channels, cx);
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let opt_id = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::ListBoxOption)
        .expect("channel option")
        .id;
    let apps_tab_id = find_node(&tree, Role::Tab, "Apps").id;
    let show_more_id = find_node(&tree, Role::Button, "Show more").id;

    app.update_in(vcx, |app, window, cx| {
        app.open_settings(None, cx);
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    for key in ["down", "enter", "shift-f10"] {
        press_key(vcx, key);
    }
    vcx.update(|window, cx| {
        window.simulate_a11y_action(opt_id, AccessibleAction::Click, None, cx);
        window.simulate_a11y_action(apps_tab_id, AccessibleAction::Click, None, cx);
        window.simulate_a11y_action(show_more_id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    assert_eq!(app.read_with(vcx, |app, _| app.open_chat_id()), open_before);
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .session()
            .map(|s| SearchTab::of(&s.search.search.filters))),
        Some(SearchTab::Channels)
    );
    assert!(!app.read_with(vcx, |app, _| app.search_ui.channels_expanded));

    // Close Settings, open a non-blocking right-column panel (chat-search), and
    // click `search-clear` (reached via Tab from `search_ui.input`, distinct
    // from the title bar's search button): global search must close while
    // chat-search stays open.
    app.update_in(vcx, |app, window, cx| {
        app.close_settings();
        app.open_chat_search_ui(window, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_search_is_open()));
    focus_search_input(&app, vcx);
    press_key(vcx, "tab");
    let tree = draw_a11y_tree(vcx);
    let clear_btn = focused_node(&tree).expect("focused search-clear button");
    assert_eq!(clear_btn.role, Role::Button);
    assert_eq!(clear_btn.label.as_deref(), Some("Close search"));
    let clear_center = clear_btn
        .bounds
        .expect("search-clear button bounds")
        .center();
    vcx.simulate_click(clear_center, Modifiers::default());
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.search_is_open()),
        "search-clear must close global search directly"
    );
    assert!(
        app.read_with(vcx, |app, _| app.chat_search_is_open()),
        "search-clear must not dismiss an open right-column panel"
    );
}

#[gpui_kit::test]
fn search_results_mouse_keeps_input_focus_a11y_tab_click_and_recent_remove_clear(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-mouse-focus-a11y-tab");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    // Seed 6 joined channels so Channels tab shows `Show more` (`chat_search_nav_button`),
    // plus Frequent contacts and Recents on Chats tab.
    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            seed_joined_channels(session, 940, 6, "Mouse Channel", false);
            session.search.search.top_chats = Fetch::Ready(vec![ChatId(11), ChatId(12)]);
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12)];
            session.search.search.surface = SearchSurface::Recents;
        }
        app.pick_search_tab(SearchTab::Channels, cx);
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);

    let assert_input_not_sidebar = |vcx: &mut VisualTestContext, step: &str| {
        assert!(
            search_input_focused(&app, vcx),
            "{step}: search_ui.input must keep focus"
        );
        assert!(
            !app.update_in(vcx, |app, window, _| app.focus_sidebar.is_focused(window)),
            "{step}: focus_sidebar must not steal focus"
        );
    };

    // LMB on `chat_search_nav_button` ("Show more") keeps focus in search_ui.input.
    let show_more_center = draw_a11y_tree(vcx)
        .nodes
        .into_iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("Show more"))
        .and_then(|n| n.bounds)
        .expect("Show more bounds")
        .center();
    vcx.simulate_click(show_more_center, Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.search_ui.channels_expanded));
    assert_input_not_sidebar(vcx, "LMB on Show more");

    // Switch back to Chats tab: RMB on Recent + Escape, RMB on Frequent + Escape,
    // MMB and LMB on blank space inside `#search-results` keep focus in search_ui.input.
    app.update_in(vcx, |app, window, cx| {
        app.pick_search_tab(SearchTab::Chats, cx);
        app.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let recent_center = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::ListBox && n.label.as_deref() == Some("Recent"))
        .and_then(|lb| descendants_of(&tree, lb.id).into_iter().next())
        .and_then(|n| n.bounds)
        .expect("recent row bounds")
        .center();
    vcx.simulate_mouse_down(recent_center, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(recent_center, MouseButton::Right, Modifiers::default());
    frames(vcx);
    press_key(vcx, "escape");
    assert_input_not_sidebar(vcx, "RMB on Recent + Escape");

    let freq_center = vcx
        .debug_bounds("top-tile-11")
        .expect("frequent tile bounds")
        .center();
    vcx.simulate_mouse_down(freq_center, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(freq_center, MouseButton::Right, Modifiers::default());
    frames(vcx);
    press_key(vcx, "escape");
    assert_input_not_sidebar(vcx, "RMB on Frequent + Escape");

    let results_bounds = app.read_with(vcx, |app, _| app.search_ui.results_scroll.bounds());
    let blank_pt = gpui_kit::point(results_bounds.center().x, results_bounds.bottom() - px(16.));
    for button in [MouseButton::Middle, MouseButton::Left] {
        vcx.simulate_mouse_down(blank_pt, button, Modifiers::default());
        vcx.simulate_mouse_up(blank_pt, button, Modifiers::default());
        frames(vcx);
        assert_input_not_sidebar(vcx, "blank-area press inside #search-results");
    }

    // Mouse-clicking `search-recent-remove` on a keyboard-highlighted Recent row
    // removes it and clears highlight to None (mouse click does not step to neighbor).
    press_key(vcx, "down"); // Top(11)
    press_key(vcx, "down"); // Recent ChatId(11)
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Chat(ChatId(11))));
    let remove_center = vcx
        .update(|window, _| window.find(("search-recent-remove", 11u64)).bounds())
        .center();
    vcx.simulate_click(remove_center, Modifiers::default());
    frames(vcx);
    assert_eq!(
        highlight(&app, vcx),
        None,
        "clicking search-recent-remove must clear stale keyboard highlight"
    );

    // AccessKit `Click` on a scrolled-off `#search-tabs` tab switches to it
    // without moving focus back to `search_ui.input`.
    assert!(
        app.read_with(vcx, |app, _| app.search_ui.tabs_scroll.max_offset().x) > px(0.),
        "#search-tabs must overflow horizontally to verify scrolled-off a11y Click"
    );
    let tree = draw_a11y_tree(vcx);
    let chats_tab_id = search_tab_id(&tree, "Chats");
    let last_tab = SearchTab::strip(false).last().copied().expect("last tab");
    let scrolled_tab_id = search_tab_id(&tree, last_tab.label());
    a11y_action(vcx, chats_tab_id, AccessibleAction::Focus);
    a11y_action(vcx, scrolled_tab_id, AccessibleAction::Click);
    assert_eq!(
        active_search_tab(&app, vcx),
        Some(last_tab),
        "a11y Click on scrolled-off search tab must activate that tab"
    );
    assert_eq!(
        focused_node(&draw_a11y_tree(vcx)).map(|n| n.role),
        Some(Role::Tab),
        "a11y Click on search tab must keep focus on Role::Tab"
    );
}

#[gpui_kit::test]
fn aria_active_descendant_for_tracks_non_ancestor_owner_focus(cx: &mut TestAppContext) {
    use gpui_kit::{
        Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Render,
        StatefulInteractiveElement, Styled, Window, div,
    };

    struct SiblingComboboxView {
        owner: FocusHandle,
        other: FocusHandle,
    }

    impl Render for SiblingComboboxView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    div()
                        .id("owner")
                        .role(Role::SearchInput)
                        .aria_label("Search")
                        .track_focus(&self.owner),
                )
                .child(
                    div()
                        .id("other")
                        .role(Role::Button)
                        .aria_label("Other")
                        .track_focus(&self.other),
                )
                .child(
                    div()
                        .id("option")
                        .role(Role::ListBoxOption)
                        .aria_label("First result")
                        .aria_active_descendant_for(&self.owner),
                )
        }
    }

    let handle = cx.open_window(size(px(320.), px(200.)), |_, cx| SiblingComboboxView {
        owner: cx.focus_handle(),
        other: cx.focus_handle(),
    });
    let view = handle.entity(cx).expect("view entity");
    let (owner, other) = view.read_with(cx, |v, _| (v.owner.clone(), v.other.clone()));
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);

    vcx.update(|window, cx| window.focus(&owner, cx));
    assert_eq!(
        focused_node(&draw_a11y_tree(&mut vcx)).map(|n| n.role),
        Some(Role::ListBoxOption),
        "aria_active_descendant_for must claim a11y focus while non-ancestor owner is focused"
    );

    vcx.update(|window, cx| window.focus(&other, cx));
    assert_eq!(
        focused_node(&draw_a11y_tree(&mut vcx)).map(|n| n.role),
        Some(Role::Button),
        "aria_active_descendant_for must ignore claim when owner is not focused"
    );
}

#[gpui_kit::test]
fn title_bar_search_button_tab_stop_only_when_sidebar_hidden_and_search_closed(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-title-bar-search-tab-stop");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    app.update(vcx, |app, _| app.frame.sidebar.pin());
    frames(vcx);

    let title_buttons = vcx
        .debug_bounds("title-strip-buttons")
        .expect("title-strip-buttons bounds");

    // Sidebar visible, search closed: Tab from the start of the window skips
    // the title bar's Search button.
    vcx.update(|window, cx| window.blur(cx));
    press_key(vcx, "tab");
    let tree = draw_a11y_tree(vcx);
    let focused = focused_node(&tree).expect("first Tab stop with sidebar visible");
    assert!(
        focused
            .bounds
            .is_none_or(|bounds| !title_buttons.contains(&bounds.center())),
        "title-bar Search button must not be a Tab stop while sidebar is visible: {focused:?}"
    );

    // Sidebar visible, search open: the title-bar Close search button is also
    // skipped from Tab order (only search-clear next to the field is a Tab stop).
    app.update_in(vcx, |app, window, cx| app.open_search_ui(window, cx));
    frames(vcx);
    vcx.update(|window, cx| window.blur(cx));
    press_key(vcx, "tab");
    let tree = draw_a11y_tree(vcx);
    let focused = focused_node(&tree).expect("first Tab stop with search open");
    assert!(
        focused
            .bounds
            .is_none_or(|bounds| !title_buttons.contains(&bounds.center())),
        "title-bar Close search button must not be a Tab stop while search is open: {focused:?}"
    );
    app.update_in(vcx, |app, window, cx| app.close_search_ui(window, cx));
    frames(vcx);

    // Sidebar hidden, search closed: the title-bar Search button becomes a Tab
    // stop so keyboard users can still reach global search without knowing Ctrl+K.
    app.update_in(vcx, |app, window, cx| app.toggle_sidebar(window, cx));
    app.update(vcx, |app, _| {
        app.frame.sidebar.advance(
            crate::ui::sidebar_reveal::SLIDE_DURATION + std::time::Duration::from_millis(60),
        );
    });
    frames(vcx);
    vcx.update(|window, cx| window.blur(cx));
    press_key(vcx, "tab");
    let tree = draw_a11y_tree(vcx);
    let focused = focused_node(&tree).expect("first Tab stop with sidebar hidden");
    assert_eq!(focused.role, Role::Button);
    assert_eq!(focused.label.as_deref(), Some("Search"));
    assert!(
        focused
            .bounds
            .is_some_and(|bounds| title_buttons.contains(&bounds.center())),
        "title-bar Search button must be reachable by Tab while sidebar is hidden: {focused:?}"
    );

    // Narrow pictures column (`list_is_pictures()`): title-bar Search button is
    // a Tab stop; activating it expands the sidebar and focuses search_ui.input,
    // and Escape closes search back to the narrow column without losing focus.
    app.update_in(vcx, |app, window, cx| {
        app.toggle_sidebar(window, cx);
        app.set_list_form(
            crate::ui::chat_list::pictures::ListForm::Pictures,
            window,
            cx,
        );
    });
    app.update(vcx, |app, _| {
        app.frame.sidebar.advance(
            crate::ui::sidebar_reveal::SLIDE_DURATION + std::time::Duration::from_millis(60),
        );
    });
    vcx.background_executor
        .advance_clock(std::time::Duration::from_millis(300));
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.list_is_pictures()),
        "sidebar must be in narrow pictures mode"
    );
    vcx.update(|window, cx| window.blur(cx));
    press_key(vcx, "tab");
    let tree = draw_a11y_tree(vcx);
    let focused = focused_node(&tree).expect("first Tab stop in narrow pictures mode");
    assert_eq!(focused.role, Role::Button);
    assert_eq!(focused.label.as_deref(), Some("Search"));
    assert!(
        focused
            .bounds
            .is_some_and(|bounds| title_buttons.contains(&bounds.center())),
        "title-bar Search button must be reachable by Tab in narrow pictures mode: {focused:?}"
    );
    press_key(vcx, "enter");
    vcx.background_executor
        .advance_clock(std::time::Duration::from_millis(300));
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.search_is_open()));
    assert!(
        !app.read_with(vcx, |app, _| app.list_is_pictures()),
        "opening search from narrow pictures mode must expand the sidebar"
    );
    assert!(
        search_input_focused(&app, vcx),
        "opening search from narrow pictures mode must focus search_ui.input"
    );
    press_key(vcx, "escape");
    vcx.background_executor
        .advance_clock(std::time::Duration::from_millis(300));
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.search_is_open()));
    assert!(
        app.read_with(vcx, |app, _| app.list_is_pictures()),
        "Escape must return the sidebar to narrow pictures mode"
    );
    assert!(
        app.update_in(vcx, |app, window, _| {
            app.chat_list.focus_chat_list.is_focused(window)
        }),
        "closing search back to narrow pictures mode must keep focus on #chat-rows"
    );
}

#[gpui_kit::test]
fn clicking_sidebar_padding_beside_search_results_keeps_focus_and_keys_working(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-sidebar-padding-click");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.search.search.chat_ids = vec![ChatId(11), ChatId(12)];
            session.search.search.surface = SearchSurface::Recents;
        }
        cx.notify();
    });
    frames(vcx);

    let results_bounds = app.read_with(vcx, |app, _| app.search_ui.results_scroll.bounds());
    let list_width = app.read_with(vcx, |app, _| app.list_width());
    assert!(
        results_bounds.left() > px(2.) && results_bounds.right() < list_width,
        "expected non-zero sidebar horizontal padding around #search-results ({results_bounds:?}, list_width={list_width:?})"
    );
    let pad_pt = gpui_kit::point(results_bounds.left() * 0.5, results_bounds.center().y);
    assert!(
        pad_pt.x > px(0.) && pad_pt.x < results_bounds.left() && !results_bounds.contains(&pad_pt),
        "test point {pad_pt:?} must lie in sidebar left padding outside #search-results ({results_bounds:?})"
    );

    // Clicking sidebar padding while search_ui.input is focused must not move
    // focus to focus_sidebar.
    vcx.simulate_click(pad_pt, Modifiers::default());
    frames(vcx);
    assert!(
        search_input_focused(&app, vcx),
        "LMB on sidebar padding must keep focus in search_ui.input"
    );
    assert!(
        !app.update_in(vcx, |app, window, _| app.focus_sidebar.is_focused(window)),
        "focus_sidebar must not take focus while search is open"
    );

    // Right-clicking sidebar padding must also not drop focus onto focus_sidebar.
    vcx.simulate_mouse_down(pad_pt, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(pad_pt, MouseButton::Right, Modifiers::default());
    frames(vcx);
    assert!(
        search_input_focused(&app, vcx)
            && !app.update_in(vcx, |app, window, _| app.focus_sidebar.is_focused(window)),
        "RMB on sidebar padding must keep focus in search_ui.input"
    );

    // Even if focus was outside search (e.g. blurred), clicking sidebar padding
    // returns focus to search_ui.input.
    vcx.update(|window, cx| window.blur(cx));
    frames(vcx);
    vcx.simulate_click(pad_pt, Modifiers::default());
    frames(vcx);
    assert!(
        search_input_focused(&app, vcx),
        "clicking sidebar padding while search is open must focus search_ui.input"
    );

    // Moving focus elsewhere (e.g. the message composer) and clicking an empty
    // spot inside #search-results must also return focus to search_ui.input so
    // Down and Enter immediately work.
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    assert!(
        !search_input_focused(&app, vcx)
            && app.update_in(vcx, |app, window, cx| {
                app.composer.read(cx).focus_handle(cx).is_focused(window)
            }),
        "composer must hold focus before clicking empty space inside #search-results"
    );
    let last_row_bottom = app.read_with(vcx, |app, _| {
        app.chat_list
            .keys
            .search_bounds_of(&SearchRow::Chat(ChatId(12)))
            .expect("row 12 bounds")
            .row
            .bottom()
    });
    let empty_results_pt = gpui_kit::point(
        results_bounds.center().x,
        (last_row_bottom + results_bounds.bottom()) * 0.5,
    );
    assert!(
        results_bounds.contains(&empty_results_pt) && empty_results_pt.y > last_row_bottom + px(4.),
        "test point {empty_results_pt:?} must lie in empty space inside #search-results below rows ({results_bounds:?}, last_row_bottom={last_row_bottom:?})"
    );
    vcx.simulate_click(empty_results_pt, Modifiers::default());
    frames(vcx);
    assert!(
        search_input_focused(&app, vcx)
            && !app.update_in(vcx, |app, window, _| app.focus_sidebar.is_focused(window)),
        "clicking empty space inside #search-results must return focus to search_ui.input"
    );

    press_key(vcx, "down");
    assert_eq!(
        highlight(&app, vcx),
        Some(SearchRow::Chat(ChatId(11))),
        "Down must work immediately after clicking empty space inside #search-results"
    );
    press_key(vcx, "enter");
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.search_is_open()),
        "Enter must open the selected search result after clicking inside #search-results"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id())),
        Some(ChatId(11))
    );
}

#[gpui_kit::test]
fn search_confirm_dialog_keeps_question_during_closing_animation_and_shared_confirm_keeps_close_button(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m5-confirm-closing-text");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        app.set_search_prompt(Some(quill::state::SearchConfirm::DisableTopChats), cx);
    });
    vcx.background_executor
        .advance_clock(std::time::Duration::from_millis(300));
    frames(vcx);

    let expected_title = quill::lang::tr(quill::lang::keys::Q_CHAT_FREQUENT_CONTACTS);
    let expected_body = quill::lang::tr(quill::lang::keys::Q_CHAT_CLEAR_AND_DISABLE_THE_FREQUENT);
    let expected_action = quill::lang::tr(quill::lang::keys::Q_CHAT_HIDE);

    let tree = draw_a11y_tree(vcx);
    let _ = find_node(&tree, Role::Dialog, expected_title);

    // Dismiss via Escape: `session.search.search.confirm` clears immediately
    // while the kit dialog animates out. Mid-animation, the dialog must keep
    // the DisableTopChats title, body, and action button rather than reverting
    // to "Recent" / "Clear all".
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.background_executor
        .advance_clock(std::time::Duration::from_millis(20));
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();

    assert!(
        app.read_with(vcx, |app, _| {
            app.session()
                .is_some_and(|s| s.search.search.confirm.is_none())
        }),
        "session confirm must already be cleared during closing animation"
    );
    let mid_close_tree = draw_a11y_tree(vcx);
    let closing_dialog = find_node(&mid_close_tree, Role::Dialog, expected_title);
    let closing_desc = descendants_of(&mid_close_tree, closing_dialog.id);
    assert!(
        closing_desc
            .iter()
            .any(|n| n.role == Role::Label && n.value.as_deref() == Some(expected_body)),
        "closing SearchConfirm dialog must keep its body question until gone"
    );
    assert!(
        closing_desc
            .iter()
            .any(|n| n.role == Role::Button && n.label.as_deref() == Some(expected_action)),
        "closing SearchConfirm dialog must keep its action button label until gone"
    );

    // Finish the exit transition: the dialog unmounts cleanly.
    vcx.background_executor
        .advance_clock(std::time::Duration::from_millis(400));
    frames(vcx);
    let closed_tree = draw_a11y_tree(vcx);
    assert!(
        !closed_tree.nodes.iter().any(|n| n.role == Role::Dialog),
        "SearchConfirm dialog must finish closing after the exit transition"
    );

    // Shared `confirm_box` dialogs (e.g. StopPollConfirm) must keep their
    // close cross button (`.close_button(false)` applies only to SearchConfirm).
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    app.update_in(vcx, |app, window, cx| {
        app.close_search_ui(window, cx);
        app.chat_ui.pending_stop_poll = Some((ChatId(11), MessageId(101), false));
        app.open_box(crate::ui::shell::DialogKind::StopPollConfirm);
        cx.notify();
    });
    frames(vcx);
    let shared_tree = draw_a11y_tree(vcx);
    let shared_dialog = find_node(
        &shared_tree,
        Role::Dialog,
        quill::lang::tr(quill::lang::keys::Q_MEDIA_STOP_THIS_POLL),
    );
    let shared_buttons: Vec<&str> = descendants_of(&shared_tree, shared_dialog.id)
        .into_iter()
        .filter(|n| n.role == Role::Button)
        .filter_map(|n| n.label.as_deref())
        .collect();
    assert!(
        shared_buttons.contains(&"Close"),
        "shared confirm_box dialogs must retain their Close button: {shared_buttons:?}"
    );
}

#[gpui_kit::test]
fn enter_without_selection_opens_first_recent_not_frequent_contact(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m5-enter-no-selection");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session
                .search
                .search
                .top_chats
                .replace_data(vec![ChatId(12)]);
            session.search.search.chat_ids = vec![ChatId(11)];
            session.search.search.surface = SearchSurface::Recents;
        }
        cx.notify();
    });
    frames(vcx);
    assert_eq!(highlight(&app, vcx), None);

    // With nothing selected, Enter opens the first Recent chat (ChatId(11)),
    // NOT the first Frequent contact (ChatId(12)).
    press_key(vcx, "enter");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id())),
        Some(ChatId(11)),
        "Enter without selection must open the first Recent chat, not a Frequent contact"
    );

    // Explicitly selecting the Frequent contact with Down, then Enter, opens it.
    app.update_in(vcx, |app, window, cx| {
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session
                .search
                .search
                .top_chats
                .replace_data(vec![ChatId(12)]);
            session.search.search.chat_ids = vec![ChatId(11)];
            session.search.search.surface = SearchSurface::Recents;
        }
        cx.notify();
    });
    frames(vcx);
    press_key(vcx, "down");
    assert_eq!(highlight(&app, vcx), Some(SearchRow::Top(ChatId(12))));
    press_key(vcx, "enter");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id())),
        Some(ChatId(12)),
        "Enter with a Frequent contact selected must open that contact"
    );
}

#[gpui_kit::test]
fn search_tabs_and_nav_buttons_follow_compact_and_standard_density(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m5-density-sizes");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;

    app.update_in(vcx, |app, window, cx| {
        app.appearance.density = quill::density::Density::Standard;
        app.open_search_ui(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            seed_joined_channels(session, 960, 6, "Density Channel", false);
            session.bots.web_apps.attachment_menu_bots.clear();
            session.bots.web_apps.grossing = Fetch::Failed {
                error: "timeout".into(),
                stale: None,
            };
        }
        app.pick_search_tab(SearchTab::Channels, cx);
    });
    frames(vcx);

    let standard_tab_h = vcx.update(|w, _| {
        w.find(("search-tab", SearchTab::Chats as u64))
            .bounds()
            .size
            .height
    });
    let standard_show_more_h =
        vcx.update(|w, _| w.find("search-channels-more").bounds().size.height);

    app.update(vcx, |app, cx| {
        app.pick_search_tab(SearchTab::Apps, cx);
    });
    frames(vcx);
    let standard_retry_h = vcx.update(|w, _| w.find("search-apps-retry").bounds().size.height);

    app.update(vcx, |app, cx| {
        app.appearance.density = quill::density::Density::Compact;
        app.pick_search_tab(SearchTab::Channels, cx);
    });
    frames(vcx);

    let compact_tab_h = vcx.update(|w, _| {
        w.find(("search-tab", SearchTab::Chats as u64))
            .bounds()
            .size
            .height
    });
    let compact_show_more_h =
        vcx.update(|w, _| w.find("search-channels-more").bounds().size.height);

    app.update(vcx, |app, cx| {
        app.pick_search_tab(SearchTab::Apps, cx);
    });
    frames(vcx);
    let compact_retry_h = vcx.update(|w, _| w.find("search-apps-retry").bounds().size.height);

    assert_eq!(
        standard_tab_h,
        px(24.),
        "#search-tabs must use control_size().smaller() (Small = 24px) in Standard density"
    );
    assert_eq!(
        compact_tab_h,
        px(20.),
        "#search-tabs must use control_size().smaller() (XSmall = 20px) in Compact density"
    );
    assert_eq!(
        standard_show_more_h, standard_tab_h,
        "Show more must stay compact at control_size().smaller() in Standard density"
    );
    assert_eq!(
        compact_show_more_h, compact_tab_h,
        "Show more must stay compact at control_size().smaller() in Compact density"
    );
    assert!(
        compact_retry_h < standard_retry_h,
        "Retry must shrink in Compact density (standard={standard_retry_h:?}, compact={compact_retry_h:?})"
    );
    assert!(
        standard_tab_h < standard_retry_h && compact_tab_h < compact_retry_h,
        "tabs and Show more must stay smaller than Retry (standard tab={standard_tab_h:?} retry={standard_retry_h:?}, compact tab={compact_tab_h:?} retry={compact_retry_h:?})"
    );
}
