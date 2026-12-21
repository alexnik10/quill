//! Headless GPUI behavioral tests for chat-list accessibility and keyboard navigation:
//! focus split (`focus_sidebar` vs. `focus_chat_list`), empty-list tab-stop,
//! cached-view replay safety, normal vs. multi-select Role/State contract,
//! 1-based `posinset` (excluding `StoryStrip`), Unread deduplication,
//! focus-in selection guarantee, row disappearance clamping, Archive/Community
//! `Escape` restore, AccessKit row actions, keyboard shortcuts (`Space`,
//! `Cmd/Ctrl+Enter`, `Shift+F10`, multi-select `Escape`),
//! forum row context menu items, `#select-bar` / `proxy-shield` /
//! `suggestion-body` accessibility, and hidden sidebar / drawer focus trap.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::app::{ChatListFilter, QuillApp};
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chat_list_keys::ListRow;
use crate::ui::chat_row::ChatListItem;
use crate::ui::keybindings::{SIDEBAR_CHORD, bind_keys};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::sidebar_reveal::{LEAVE_GRACE, Peek, SLIDE_DURATION};
use gpui_kit::accesskit::{HasPopup, Role, Toggled};
use gpui_kit::component::{Root, WindowExt};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AccessibleAction, AppContext, Entity, Focusable, Modifiers,
    MouseButton, TestAppContext, VisualTestContext, point, px, size,
};
use quill::calls::proxy::ProxyKind;
use quill::chatlist_suggestions::{ACTION_PASSWORD, ACTION_PHONE};
use quill::folder_icons::FolderTabsView;
use quill::ids::ChatId;
use quill::layout_style::LayoutStyle;
use quill::proxy::{ProxyDraft, ProxyEntry, ProxyState};
use quill::telegram::OwnedEnvelope;
use quill::telegram::envelope::{ConnectionState, parse_envelope};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[cfg(target_os = "macos")]
const FOCUS_SIDEBAR_CHORD: &str = "cmd-alt-1";
#[cfg(not(target_os = "macos"))]
const FOCUS_SIDEBAR_CHORD: &str = "ctrl-alt-1";

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open_demo(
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

fn node_by_tag<'a>(tree: &'a A11yTreeSnapshot, tag: &str) -> &'a A11yNodeSnapshot {
    tree.nodes
        .iter()
        .find(|node| node.tag.as_deref() == Some(tag))
        .unwrap_or_else(|| panic!("missing a11y node with tag `{tag}` in {:?}", tree.nodes))
}

fn apply_json(session: &mut quill::state::Session, seq: &AtomicU64, json: &str) {
    let n = seq.fetch_add(1, Ordering::Relaxed) + 1;
    let envelope = parse_envelope(json).expect("valid test TDLib JSON");
    session.apply(OwnedEnvelope {
        seq: n,
        client_id: None,
        envelope,
    });
}

fn seed_archived_chat(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, chat_id: i64) {
    let seq = AtomicU64::new(88_000 + chat_id.unsigned_abs());
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            apply_json(
                session,
                &seq,
                &format!(
                    r#"{{"@type":"updateNewChat","chat":{{"id":{chat_id},"title":"Archived Demo","type":{{"@type":"chatTypePrivate","user_id":1}},"unread_count":1,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListArchive"}},"order":"100","is_pinned":false}}]}}}}"#
                ),
            );
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
}

fn chat_ids(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Vec<ChatId> {
    app.read_with(vcx, |app, _| {
        app.chat_list
            .items
            .iter()
            .filter_map(|item| match item {
                ChatListItem::Chat { id, .. } => Some(*id),
                _ => None,
            })
            .collect()
    })
}

#[gpui_kit::test]
fn focus_split_containment_empty_list_tab_stop_and_replay_safety(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-focus-split");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;

    // Left folder rail keeps both the rail and `#chat-rows` inside `focus_sidebar`.
    app.update_in(vcx, |app, window, cx| {
        app.appearance.folder_tabs_view = FolderTabsView::Left;
        app.focus_chat_list(window, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.update(|window, cx| {
        let app = app.read(cx);
        assert!(app.chat_list.focus_chat_list.is_focused(window));
        assert!(app.focus_sidebar.contains_focused(window, cx));
    });

    // Walking backward via Shift+Tab from the composer reaches `#chat-rows`
    // without passing through the search input (which opens search on focus).
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    let mut steps_to_reach = None;
    for step in 1..=20 {
        vcx.simulate_keystrokes("shift-tab");
        frames(vcx);
        if vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)) {
            steps_to_reach = Some(step);
            break;
        }
    }
    let steps_to_reach =
        steps_to_reach.expect("non-empty #chat-rows must be reachable via Shift+Tab");

    // Keyboard highlight claims active descendant while `#chat-rows` is focused,
    // and blurring to the composer invalidates `AppSlice::Sidebar` so `A11y::replay`
    // does not keep a stale `ActiveDescendant` claim.
    vcx.simulate_keystrokes("down");
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let container = node_by_tag(&tree, quill::agent::ui_driver::redact::PART_ROWS);
    assert_eq!(container.role, Role::ListBox);
    assert_eq!(container.label, None, "#chat-rows must stay unnamed");
    let active_row = tree
        .active_descendant
        .expect("highlighted row claims active_descendant");
    assert!(container.children.contains(&active_row));

    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    let blurred = draw_a11y_tree(vcx);
    assert_eq!(
        blurred.active_descendant, None,
        "blurring #chat-rows must clear active_descendant across cached sidebar frames"
    );

    // An empty list stays focusable via keyboard, exposes its empty-state copy
    // as `#chat-rows`'s `aria_description` (replacing `EmptyState`'s
    // `Role::Status`), and puts any empty-state action button immediately next
    // in Tab order (as a sibling outside `Role::ListBox`).
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.chat_list.chat_folders = vec![quill::telegram::envelope::ChatFolderInfo {
                id: 9,
                name: "Travel".into(),
                icon_name: "Custom".into(),
                color_id: -1,
                is_shareable: false,
                has_my_invite_links: false,
            }];
        }
        app.set_chat_list_view(ChatListFilter::All, Some(9));
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let empty_tree = draw_a11y_tree(vcx);
    let empty_list = node_by_tag(&empty_tree, quill::agent::ui_driver::redact::PART_ROWS);
    assert_eq!(empty_list.role, Role::ListBox);
    assert_eq!(empty_list.label, None);
    assert_eq!(empty_list.size_of_set, Some(0));
    assert_eq!(
        empty_list.description.as_deref(),
        Some("No chats in this folder yet. Add chats to the folder from its settings.")
    );
    assert!(
        !empty_tree.nodes.iter().any(|n| n.role == Role::Status
            && n.label
                .as_deref()
                .is_some_and(|l| l.contains("No chats in this folder"))),
        "empty #chat-rows aria_description must replace EmptyState's Role::Status node"
    );
    let edit_folder_node = empty_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("Edit folder"))
        .expect("Edit folder button must remain in the AccessKit tree");
    assert!(
        !empty_list.children.contains(&edit_folder_node.id),
        "Edit folder button must be a sibling outside Role::ListBox"
    );

    // Focusing empty `#chat-rows` via Shift+Tab succeeds, and pressing Tab once
    // from empty `#chat-rows` lands immediately on `Edit folder`.
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    let mut reached_empty_list = false;
    for _ in 0..=(steps_to_reach + 6) {
        vcx.simulate_keystrokes("shift-tab");
        frames(vcx);
        if vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)) {
            reached_empty_list = true;
            break;
        }
    }
    assert!(
        reached_empty_list,
        "empty #chat-rows must stay reachable via Shift+Tab"
    );
    vcx.simulate_keystrokes("tab");
    frames(vcx);
    let after_tab = draw_a11y_tree(vcx);
    let focused_after_tab = after_tab
        .nodes
        .iter()
        .find(|n| Some(n.id) == after_tab.focus)
        .expect("focused node after Tab from empty #chat-rows");
    assert_eq!(focused_after_tab.role, Role::Button);
    assert_eq!(
        focused_after_tab.label.as_deref(),
        Some("Edit folder"),
        "Tab from empty #chat-rows must move directly to the empty-state action button"
    );

    // Empty Archived view also announces via `#chat-rows` `aria_description`
    // with no duplicate `Role::Status` node.
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.archive_order.clear();
        }
        app.set_chat_list_view(ChatListFilter::Archived, None);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let empty_archive_tree = draw_a11y_tree(vcx);
    let empty_archive_list = node_by_tag(
        &empty_archive_tree,
        quill::agent::ui_driver::redact::PART_ROWS,
    );
    assert_eq!(empty_archive_list.size_of_set, Some(0));
    assert_eq!(
        empty_archive_list.description.as_deref(),
        Some("No archived chats. Chats you archive stay here until they get a new message.")
    );
    assert!(
        !empty_archive_tree
            .nodes
            .iter()
            .any(|n| n.role == Role::Status),
        "empty archive must not emit a duplicate Role::Status node"
    );
}

#[gpui_kit::test]
fn normal_and_multiselect_role_contract_posinset_and_unread_dedup(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-roles-dedup");
    let (app, mut vcx) = open_demo(cx, "ready-communities", 1100., 800.);
    let vcx = &mut vcx;

    // Select `first` first so `open_chat_id()` is settled, then expand
    // `StoryStrip` at `items[0]` (changing `open_chat_id()` in the same frame
    // would collapse the strip via `follow_story_pull`).
    let (first_chat, second_chat) = app.update_in(vcx, |app, window, cx| {
        let ids: Vec<ChatId> = app
            .chat_list
            .items
            .iter()
            .filter_map(|item| match item {
                ChatListItem::Chat { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let first = ids.first().copied().expect("first chat");
        let second = ids.get(1).copied().expect("second chat");
        if let Some(session) = app.demo_session.as_mut() {
            let seq = AtomicU64::new(session.last_seq);
            apply_json(
                session,
                &seq,
                &format!(
                    r#"{{"@type":"updateChatActiveStories","active_stories":{{"@type":"chatActiveStories","chat_id":{},"list":{{"@type":"storyListMain"}},"order":"100","can_be_archived":false,"max_read_story_id":0,"stories":[{{"@type":"storyInfo","story_id":1,"date":1790000000,"is_for_close_friends":false,"is_live":false}}]}}}}"#,
                    first.0
                ),
            );
        }
        app.select_listed_chat(first, window, cx);
        app.notify_sidebar(cx);
        cx.notify();
        (first, second)
    });
    frames(vcx);
    app.update_in(vcx, |app, _, cx| {
        app.stories.strip.pull.expand_in_place();
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let normal = draw_a11y_tree(vcx);
    let list_node = node_by_tag(&normal, quill::agent::ui_driver::redact::PART_ROWS);
    assert_eq!(list_node.role, Role::ListBox);
    assert_eq!(list_node.label, None);
    let total_items = app.read_with(vcx, |app, _| {
        assert!(matches!(
            app.chat_list.items.first(),
            Some(ChatListItem::StoryStrip)
        ));
        app.chat_list.items.len()
    });
    assert_eq!(list_node.size_of_set, Some(total_items - 1));

    let first_tag = quill::agent::ui_driver::redact::chat_tag(first_chat.0);
    let second_tag = quill::agent::ui_driver::redact::chat_tag(second_chat.0);
    let first_node = node_by_tag(&normal, &first_tag);
    let second_node = node_by_tag(&normal, &second_tag);
    assert_eq!(first_node.role, Role::ListBoxOption);
    assert_eq!(first_node.selected, Some(true));
    assert_eq!(first_node.toggled, None);
    assert_eq!(second_node.role, Role::ListBoxOption);
    assert_eq!(second_node.selected, Some(false));
    assert_eq!(second_node.toggled, None);

    // Every visible selectable child in `#chat-rows` has contiguous 0-based AccessKit
    // `position_in_set` starting at 0 (excluding `StoryStrip`).
    let first_selectable_pos = list_node
        .children
        .iter()
        .filter_map(|id| normal.nodes.iter().find(|n| n.id == *id))
        .find(|n| n.role == Role::ListBoxOption)
        .and_then(|n| n.position_in_set);
    assert_eq!(
        first_selectable_pos,
        Some(0),
        "first selectable row must have AccessKit posinset 0 even when StoryStrip is items[0]"
    );

    let community_normal = normal
        .nodes
        .iter()
        .find(|n| {
            n.label
                .as_deref()
                .is_some_and(|l| l.starts_with("Community, "))
        })
        .expect("collapsed community row");
    assert_eq!(community_normal.role, Role::ListBoxOption);
    assert_eq!(community_normal.selected, Some(false));
    assert_eq!(community_normal.toggled, None);

    // Multi-select mode: `#chat-rows` becomes `Role::List`, chats become `CheckBox`
    // with `toggled` (and NO `selected`), and Archive/Community become `Button`
    // with neither `selected` nor `toggled`.
    app.update_in(vcx, |app, _, cx| {
        app.toggle_chat_selected(first_chat, cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let multi = draw_a11y_tree(vcx);
    let multi_list = node_by_tag(&multi, quill::agent::ui_driver::redact::PART_ROWS);
    assert_eq!(multi_list.role, Role::List);
    assert_eq!(multi_list.label, None);
    let checked_node = node_by_tag(&multi, &first_tag);
    let unchecked_node = node_by_tag(&multi, &second_tag);
    assert_eq!(checked_node.role, Role::CheckBox);
    assert_eq!(checked_node.toggled, Some(Toggled::True));
    assert_eq!(checked_node.selected, None);
    assert_eq!(unchecked_node.role, Role::CheckBox);
    assert_eq!(unchecked_node.toggled, Some(Toggled::False));
    assert_eq!(unchecked_node.selected, None);

    let community_multi = multi
        .nodes
        .iter()
        .find(|n| {
            n.label
                .as_deref()
                .is_some_and(|l| l.starts_with("Community, "))
        })
        .expect("collapsed community row in multi-select");
    assert_eq!(community_multi.role, Role::Button);
    assert_eq!(community_multi.selected, None);
    assert_eq!(community_multi.toggled, None);

    // Unread deduplication: a chat transiently positioned in both Main and Archive
    // must appear only once in `items` and the AccessKit tree (no double ActiveDescendant panic).
    let seq = AtomicU64::new(90_000);
    app.update_in(vcx, |app, window, cx| {
        app.exit_select_mode(cx);
        if let Some(session) = app.demo_session.as_mut() {
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateNewChat","chat":{"id":9991,"title":"Dual Position","type":{"@type":"chatTypePrivate","user_id":1},"unread_count":3,"positions":[{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"999999999999999999","is_pinned":false},{"@type":"chatPosition","list":{"@type":"chatListArchive"},"order":"999999999999999998","is_pinned":false}]}}"#,
            );
        }
        app.set_chat_list_view(ChatListFilter::Unread, None);
        app.focus_chat_list(window, cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes("down");
    frames(vcx);
    let dedup_tree = draw_a11y_tree(vcx);
    let tag_9991 = quill::agent::ui_driver::redact::chat_tag(9991);
    assert_eq!(
        dedup_tree
            .nodes
            .iter()
            .filter(|n| n.tag.as_deref() == Some(tag_9991.as_str()))
            .count(),
        1,
        "Unread filter must deduplicate ChatId(9991) in AccessKit tree"
    );
}

#[gpui_kit::test]
fn focus_in_selects_open_chat_and_clamps_on_disappearance(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-focus-in-clamp");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            crate::ui::demo::add_stress_chats(session, 2);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let ids = chat_ids(&app, vcx);
    assert!(ids.len() >= 4, "fixture needs at least 4 chats");

    // Mouse-modality programmatic focus must NOT auto-select a row.
    app.update_in(vcx, |app, window, cx| app.focus_chat_list(window, cx));
    frames(vcx);
    assert_eq!(
        draw_a11y_tree(vcx).active_descendant,
        None,
        "mouse-modality focus must not flash keyboard selection"
    );

    // Keyboard focus-in selects the open chat without changing which chat is open.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(ids[1], window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    vcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    frames(vcx);
    let tree = draw_a11y_tree(vcx);
    let open_node = node_by_tag(&tree, &quill::agent::ui_driver::redact::chat_tag(ids[1].0));
    assert_eq!(tree.active_descendant, Some(open_node.id));
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(ids[1]),
        "focus-in must not change open chat"
    );

    // Removing the highlighted row clamps to `min(old_ix, new_len - 1)`.
    let expected_neighbor = ids[2];
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.main_order.retain(|id| *id != ids[1]);
            session.chats.remove(&ids[1].0);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let clamped_tree = draw_a11y_tree(vcx);
    let neighbor_node = node_by_tag(
        &clamped_tree,
        &quill::agent::ui_driver::redact::chat_tag(expected_neighbor.0),
    );
    assert_eq!(
        clamped_tree.active_descendant,
        Some(neighbor_node.id),
        "removing highlighted row must clamp to neighbor at same index"
    );
}

#[gpui_kit::test]
fn entering_archive_highlights_row_and_escape_restores_archive_row(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-archive-escape");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    seed_archived_chat(&app, vcx, 9901);

    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    vcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    frames(vcx);
    vcx.simulate_keystrokes("home");
    frames(vcx);
    vcx.simulate_keystrokes("enter");
    let archive_tree = draw_a11y_tree(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.filter()),
        ChatListFilter::Archived
    );
    assert!(vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)));
    let archived_node = node_by_tag(
        &archive_tree,
        &quill::agent::ui_driver::redact::chat_tag(9901),
    );
    assert_eq!(
        archive_tree.active_descendant,
        Some(archived_node.id),
        "entering Archive while `#chat-rows` is focused must highlight archived row 0 on Frame 1"
    );

    // Pressing Escape returns to `All`, keeps `#chat-rows` focused, and restores
    // `active_descendant` on `ListRow::Archive`.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.filter()),
        ChatListFilter::All
    );
    let tree = draw_a11y_tree(vcx);
    let archive_node = node_by_tag(&tree, quill::agent::ui_driver::redact::ARCHIVE);
    assert_eq!(tree.active_descendant, Some(archive_node.id));
}

#[gpui_kit::test]
fn folder_switches_keep_focus_through_async_load_and_avoid_ghost_highlight(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-folder-switches");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let seq = AtomicU64::new(98_000);
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateChatFolders","chat_folders":[{"@type":"chatFolderInfo","id":3,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Work","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Work"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false},{"@type":"chatFolderInfo","id":4,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Async","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Custom"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false}],"main_chat_list_position":0,"are_tags_enabled":false}"#,
            );
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateNewChat","chat":{"id":9903,"title":"Folder Demo","type":{"@type":"chatTypePrivate","user_id":1},"unread_count":0,"positions":[{"@type":"chatPosition","list":{"@type":"chatListFolder","chat_folder_id":3},"order":"100","is_pinned":false}]}}"#,
            );
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    // Warm folder switch keeps `#chat-rows` focused and highlights row 0 on Frame 1.
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    vcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    frames(vcx);
    vcx.simulate_keystrokes("ctrl-shift-down");
    let folder_tree = draw_a11y_tree(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(3)
    );
    let folder_chat_node = node_by_tag(
        &folder_tree,
        &quill::agent::ui_driver::redact::chat_tag(9903),
    );
    assert_eq!(folder_tree.active_descendant, Some(folder_chat_node.id));

    // Cold/async-loading folder switch into initially empty folder 4 stays focused
    // on Frame 1 and highlights row 0 immediately when the chat arrives on Frame 2.
    vcx.simulate_keystrokes("ctrl-shift-down");
    let empty_folder_tree = draw_a11y_tree(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(4)
    );
    assert!(vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)));
    assert_eq!(empty_folder_tree.active_descendant, None);
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let seq = AtomicU64::new(98_100);
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateNewChat","chat":{"id":9904,"title":"Async Folder Chat","type":{"@type":"chatTypePrivate","user_id":1},"unread_count":0,"positions":[{"@type":"chatPosition","list":{"@type":"chatListFolder","chat_folder_id":4},"order":"100","is_pinned":false}]}}"#,
            );
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    let loaded_folder_tree = draw_a11y_tree(vcx);
    let async_chat_node = node_by_tag(
        &loaded_folder_tree,
        &quill::agent::ui_driver::redact::chat_tag(9904),
    );
    assert_eq!(
        loaded_folder_tree.active_descendant,
        Some(async_chat_node.id),
        "cold folder arrival while `#chat-rows` stayed focused must highlight row 0 on Frame 2"
    );

    // Same-view mouse move with screen reader active drops keyboard highlight
    // cleanly without `ReenterView` fighting mouse takeover.
    app.update_in(vcx, |app, _, _| {
        app.message_ui.a11y.force_screen_reader = true;
    });
    let list_bounds = app.read_with(vcx, |app, _| app.chat_list.scroll.bounds());
    vcx.simulate_mouse_move(
        list_bounds.center(),
        Option::<MouseButton>::None,
        Modifiers::default(),
    );
    frames(vcx);
    assert_eq!(
        draw_a11y_tree(vcx).active_descendant,
        None,
        "mouse move must drop keyboard highlight even with screen reader active"
    );
    app.update_in(vcx, |app, _, _| {
        app.message_ui.a11y.force_screen_reader = false;
    });

    // Disappearance-to-empty followed by blur before new rows arrive clears `ReenterView`,
    // leaving zero ghost highlight when a chat later arrives or on an unfocused folder switch.
    vcx.simulate_keystrokes("down");
    frames(vcx);
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let seq = AtomicU64::new(98_150);
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateChatPosition","chat_id":9904,"position":{"@type":"chatPosition","list":{"@type":"chatListFolder","chat_folder_id":4},"order":"0","is_pinned":false}}"#,
            );
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    app.update_in(vcx, |_, window, cx| window.blur(cx));
    frames(vcx);
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let seq = AtomicU64::new(98_200);
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateNewChat","chat":{"id":9905,"title":"Late Folder Chat","type":{"@type":"chatTypePrivate","user_id":1},"unread_count":0,"positions":[{"@type":"chatPosition","list":{"@type":"chatListFolder","chat_folder_id":4},"order":"100","is_pinned":false}]}}"#,
            );
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.chat_list.keys.has_list_selection()),
        "blurring an empty loading view before rows arrive must leave zero ghost nav_fill"
    );

    app.update_in(vcx, |app, window, cx| {
        window.blur(cx);
        app.open_folder_tab(None, cx);
    });
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.chat_list.keys.has_list_selection()),
        "unfocused folder switch must leave no ghost nav_fill"
    );
}

#[gpui_kit::test]
fn accesskit_actions_focus_scroll_and_click_drive_chat_and_archive_rows(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-actions");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    seed_archived_chat(&app, vcx, 9902);
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            crate::ui::demo::add_stress_chats(session, 20);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let ids = chat_ids(&app, vcx);
    assert!(ids.len() >= 3);

    let target = ids[1];
    let target_tag = quill::agent::ui_driver::redact::chat_tag(target.0);
    let tree = draw_a11y_tree(vcx);
    let target_node = node_by_tag(&tree, &target_tag);
    assert!(target_node.actions.contains(&AccessibleAction::Click));
    assert!(target_node.actions.contains(&AccessibleAction::Focus));
    assert!(
        target_node
            .actions
            .contains(&AccessibleAction::ScrollIntoView)
    );

    // `Action::Focus` focuses `#chat-rows` and makes the target row active_descendant.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(target_node.id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    let after_focus = draw_a11y_tree(vcx);
    let target_after_focus = node_by_tag(&after_focus, &target_tag);
    assert_eq!(after_focus.active_descendant, Some(target_after_focus.id));
    assert!(vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)));

    // `Action::ScrollIntoView` scrolls a partially clipped row back into view
    // without changing keyboard highlight.
    app.update_in(vcx, |app, _, cx| {
        let mut offset = app.chat_list.scroll.offset();
        offset.y = px(-24.);
        app.chat_list.scroll.set_offset(offset);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let offset_before = app.read_with(vcx, |app, _| app.chat_list.scroll.offset().y);
    assert!(
        offset_before <= px(-20.),
        "list must be scrolled down before ScrollIntoView check, got {offset_before:?}"
    );
    let scrolled_tree = draw_a11y_tree(vcx);
    let top_archive = node_by_tag(&scrolled_tree, quill::agent::ui_driver::redact::ARCHIVE);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(top_archive.id, AccessibleAction::ScrollIntoView, None, cx);
    });
    frames(vcx);
    let offset_after = app.read_with(vcx, |app, _| app.chat_list.scroll.offset().y);
    assert!(
        offset_after > offset_before,
        "ScrollIntoView must scroll clipped top row back into view (before={offset_before:?}, after={offset_after:?})"
    );
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list.keys.list_highlighted(ListRow::Chat(target))
    }));

    // `Action::Click` opens the chat in normal mode, even when a separate chat
    // window's slot is currently swapped into `QuillApp` (`windows.scope == Some(...)`).
    app.update_in(vcx, |app, window, cx| {
        app.open_chat_in_new_window(ids[2], window, cx);
    });
    vcx.run_until_parked();
    assert!(
        app.update(vcx, |app, _| app.set_window_scope(Some(ids[2]))),
        "separate chat window slot must be active before AccessKit Click arrives on main window"
    );
    let target_click_node = node_by_tag(&scrolled_tree, &target_tag);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(target_click_node.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert_eq!(
        app.update(vcx, |app, cx| app
            .in_window_scope(None, cx, |app, _| app.open_chat_id())
            .flatten()),
        Some(target)
    );
    app.update(vcx, |app, _| {
        app.set_window_scope(None);
    });

    // Direct AccessKit row actions must be blocked while an overlay (e.g. Settings)
    // is open, even if the row's NodeId is still in the AccessKit tree underneath.
    let before_overlay_tree = draw_a11y_tree(vcx);
    let first_tag = quill::agent::ui_driver::redact::chat_tag(ids[0].0);
    let first_node_id = node_by_tag(&before_overlay_tree, &first_tag).id;
    app.update_in(vcx, |app, _, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(first_node_id, AccessibleAction::Click, None, cx);
        window.simulate_a11y_action(first_node_id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(target),
        "AccessKit Click must not open a chat behind Settings"
    );
    assert!(
        !vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "AccessKit Focus must not steal focus from Settings"
    );
    app.update_in(vcx, |app, _, cx| {
        app.close_settings();
        cx.notify();
    });
    frames(vcx);

    // In multi-select mode, `Action::Click` toggles the chat's checkbox instead of opening,
    // while `Action::Click` on `Archive` still opens the archive folder.
    app.update_in(vcx, |app, _, cx| {
        app.toggle_chat_selected(ids[0], cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let multi_tree = draw_a11y_tree(vcx);
    let multi_target = node_by_tag(&multi_tree, &target_tag);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(multi_target.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_list.selected.contains(&target.0)));

    let archive_node = node_by_tag(&multi_tree, quill::agent::ui_driver::redact::ARCHIVE);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(archive_node.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.filter()),
        ChatListFilter::Archived
    );

    // Passcode lock must block queued AccessKit row actions immediately.
    let archived_tree = draw_a11y_tree(vcx);
    let archived_tag = quill::agent::ui_driver::redact::chat_tag(9902);
    let archived_node_id = node_by_tag(&archived_tree, &archived_tag).id;
    app.update_in(vcx, |app, _, cx| {
        app.account.passcode.enabled = true;
        app.lock_by_passcode(cx);
    });
    vcx.update(|window, cx| {
        window.simulate_a11y_action(archived_node_id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(target),
        "AccessKit Click must be ignored while passcode-locked"
    );
}

#[gpui_kit::test]
fn shortcuts_space_context_menu_forum_items_and_multiselect_escape(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-keys-menus");
    let (app, mut vcx) = open_demo(cx, "ready-forum-row-topics", 1100., 800.);
    let vcx = &mut vcx;

    // Focus `#chat-rows` and highlight forum chat 71 ("Dev Forum", unread topic 6 "Off topic").
    app.update_in(vcx, |app, window, cx| {
        app.focus_chat_list(window, cx);
        app.select_list_row(ListRow::Chat(ChatId(71)));
        app.notify_sidebar(cx);
    });
    frames(vcx);

    // `Shift+F10` opens the anchored row context menu for highlighted forum chat 71,
    // exposing `Open topic Off topic` without inner row tab stops.
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    let menu_anchor = app.read_with(vcx, |app, _| {
        let menu = app.message_ui.menu.row().expect("chat 71 row menu opened");
        assert_eq!(menu.chat_id, ChatId(71));
        menu.position
    });
    let viewport = app.read_with(vcx, |app, _| app.chat_list.scroll.bounds());
    assert!(
        menu_anchor.y >= viewport.top() && menu_anchor.y <= viewport.bottom(),
        "row context menu anchor {menu_anchor:?} must lie inside list viewport {viewport:?}"
    );
    let menu_tree = draw_a11y_tree(vcx);
    let open_topic = menu_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Open topic Off topic"))
        .expect("forum row menu must include `Open topic Off topic`");
    assert!(open_topic.bounds.is_some());
    vcx.update(|window, cx| {
        window.simulate_a11y_action(open_topic.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| !app.context_menu_open()));
    assert_eq!(
        app.read_with(vcx, |app, _| {
            app.session()
                .map(|s| (s.open_chat_id(), s.open_forum_topic()))
        }),
        Some((Some(ChatId(71)), Some(6))),
        "activating `Open topic Off topic` must open forum chat 71 topic 6"
    );

    // Reopening chat 71's menu now omits `Open topic Off topic` (`already_open`).
    app.update_in(vcx, |app, window, cx| {
        app.focus_chat_list(window, cx);
        app.select_list_row(ListRow::Chat(ChatId(71)));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    let reopened_menu = draw_a11y_tree(vcx);
    assert!(
        !reopened_menu.nodes.iter().any(|n| {
            n.role == Role::MenuItem && n.label.as_deref() == Some("Open topic Off topic")
        }),
        "already-open forum topic must not be listed again in row menu"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| !app.context_menu_open()));

    // `Shift+F10` on failed-topics forum chat 73 exposes `Retry loading topics`.
    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.threads.forum_topics.fail(73, "failed");
        }
        app.focus_chat_list(window, cx);
        app.select_list_row(ListRow::Chat(ChatId(73)));
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    let retry_tree = draw_a11y_tree(vcx);
    assert!(
        retry_tree.nodes.iter().any(|n| {
            n.role == Role::MenuItem && n.label.as_deref() == Some("Retry loading topics")
        }),
        "failed forum row menu must expose `Retry loading topics`"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);

    // Multi-select mode: `Space` toggles the highlighted chat, `Shift+F10` is
    // inactive (no menu opens), and `Escape` exits multi-select while preserving focus.
    app.update_in(vcx, |app, window, cx| {
        app.toggle_chat_selected(ChatId(71), cx);
        app.focus_chat_list(window, cx);
        app.select_list_row(ListRow::Chat(ChatId(72)));
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    vcx.simulate_keystrokes("space");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_list.selected.contains(&72)));
    vcx.simulate_keystrokes("space");
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.chat_list.selected.contains(&72)));

    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "Shift+F10 must be inactive in multi-select"
    );
    vcx.simulate_keystrokes(crate::ui::chat_list_keys::OPEN_NEW_WINDOW_CHORD);
    frames(vcx);
    assert_eq!(
        vcx.update(|_, cx| cx.windows().len()),
        1,
        "Cmd/Ctrl+Enter must not open a new window in multi-select"
    );

    // `Escape` from `#chat-rows` exits multi-select and keeps focus on `focus_chat_list`.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| !app.selecting_chats()));
    assert!(vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)));

    // `Cmd/Ctrl+Enter` in normal mode opens the highlighted chat in a new window.
    vcx.simulate_keystrokes(crate::ui::chat_list_keys::OPEN_NEW_WINDOW_CHORD);
    frames(vcx);
    assert_eq!(
        vcx.update(|_, cx| cx.windows().len()),
        2,
        "Cmd/Ctrl+Enter in normal mode must open the highlighted chat in a new window"
    );

    // `Escape` from composer exits multi-select while keeping focus in composer.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(ChatId(71), window, cx);
        app.toggle_chat_selected(ChatId(71), cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| !app.selecting_chats()));
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .composer
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }));
}

#[gpui_kit::test]
fn select_bar_proxy_shield_and_suggestion_body_accessibility(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-header-select-suggestion");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    let ids = chat_ids(&app, vcx);
    let first = ids.first().copied().expect("first chat");
    let second = ids.get(1).copied().expect("second chat");

    // 1. `#select-bar`: `Role::Toolbar`, localized counter (`Role::Label` via `value`),
    //    dynamic count update, `HasPopup::Menu` on `select-more`.
    // 2. `proxy-shield`: `Proxy settings` label with live status in `description` (no duplication).
    // 3. `suggestion-body`: clickable suggestion (`ACTION_PASSWORD`) exposes a leaf
    //    `Role::Button` with `title` + `aria_description(about)`.
    app.update_in(vcx, |app, _, cx| {
        app.toggle_chat_selected(first, cx);
        if let Some(session) = app.demo_session.as_mut() {
            let mut socks = ProxyDraft::empty(ProxyKind::Socks5);
            socks.server = "127.0.0.1".into();
            socks.port = 1080;
            session.settings.proxy = ProxyState {
                list: Some(vec![ProxyEntry {
                    id: 1,
                    last_used_date: 1_790_000_001,
                    is_enabled: true,
                    comment: String::new(),
                    proxy: socks,
                }]),
                ..ProxyState::default()
            };
            session.connection = ConnectionState::Ready;
            session.chat_list.suggestions.add_action(ACTION_PASSWORD);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let toolbar = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Toolbar && n.label.as_deref() == Some("Selected chat actions"))
        .expect("#select-bar toolbar");
    assert!(
        toolbar.children.iter().any(|id| {
            tree.nodes.iter().any(|n| {
                n.id == *id
                    && n.role == Role::Label
                    && n.value.as_deref() == Some("1 selected")
                    && n.label.is_none()
            })
        }),
        "#select-bar must expose the selected chat count via Role::Label value (not label)"
    );
    assert!(
        toolbar.children.iter().any(|id| {
            tree.nodes.iter().any(|n| {
                n.id == *id
                    && n.role == Role::Button
                    && n.label.as_deref() == Some("More")
                    && n.has_popup == Some(HasPopup::Menu)
            })
        }),
        "select-more button must expose HasPopup::Menu"
    );

    let proxy_enabled = tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("Proxy settings"))
        .expect("proxy-shield label");
    assert_eq!(proxy_enabled.description.as_deref(), Some("Proxy enabled"));

    let password_button = tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::Button && n.label.as_deref().is_some_and(|l| l.contains("password"))
        })
        .expect("clickable suggestion-body must expose Role::Button");
    assert!(
        password_button
            .description
            .as_deref()
            .is_some_and(|d| d.contains("2-Step Verification")),
        "clickable suggestion-body must expose its subtitle via aria_description, got {:?}",
        password_button.description
    );
    assert!(
        password_button.children.is_empty(),
        "clickable suggestion-body button must stay a clean leaf without redundant child labels, got {:?}",
        password_button.children
    );
    assert!(
        password_button.actions.contains(&AccessibleAction::Click)
            && password_button.actions.contains(&AccessibleAction::Focus),
        "clickable suggestion-body must expose Click and Focus actions, got {:?}",
        password_button.actions
    );

    // Select a second chat, switch proxy to connecting, and switch suggestion to `CheckPhone`:
    // `#select-bar` count updates to `"2 selected"`, `proxy-shield` updates live status
    // description, and `suggestion-body` must NOT be a button wrapper around `Yes`/`No` —
    // instead it exposes a non-focusable labeled `Role::Group` with `Role::Label` (`value`)
    // title/about children alongside the `Yes`/`No` buttons.
    app.update_in(vcx, |app, _, cx| {
        app.toggle_chat_selected(second, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.connection = ConnectionState::ConnectingToProxy;
            session.chat_list.suggestions = Default::default();
            session.chat_list.suggestions.add_action(ACTION_PHONE);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let connecting_tree = draw_a11y_tree(vcx);
    let updated_toolbar = connecting_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Toolbar && n.label.as_deref() == Some("Selected chat actions"))
        .expect("#select-bar toolbar after selecting second chat");
    assert!(
        updated_toolbar.children.iter().any(|id| {
            connecting_tree.nodes.iter().any(|n| {
                n.id == *id
                    && n.role == Role::Label
                    && n.value.as_deref() == Some("2 selected")
                    && n.label.is_none()
            })
        }),
        "#select-bar count Role::Label value must update to \"2 selected\""
    );
    assert!(
        connecting_tree.nodes.iter().any(|n| {
            n.role == Role::Button
                && n.label.as_deref() == Some("Proxy settings")
                && n.description.as_deref() == Some("Connecting through proxy…")
        }),
        "proxy-shield must expose Proxy settings label and connecting status description"
    );
    assert!(
        !connecting_tree.nodes.iter().any(|n| {
            n.role == Role::Button
                && n.label
                    .as_deref()
                    .is_some_and(|l| l.contains("still your number"))
        }),
        "phone-check suggestion-body must not wrap Yes/No in a Button"
    );
    let phone_group = connecting_tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::Group
                && n.label
                    .as_deref()
                    .is_some_and(|l| l.contains("still your number"))
        })
        .expect("phone-check suggestion-body must expose a labeled Role::Group");
    assert!(
        phone_group
            .description
            .as_deref()
            .is_some_and(|d| d.contains("Keep your number up to date")),
        "phone-check suggestion-body group must expose its subtitle via aria_description, got {:?}",
        phone_group.description
    );
    assert!(
        !phone_group.actions.contains(&AccessibleAction::Click)
            && !phone_group.actions.contains(&AccessibleAction::Focus),
        "phone-check suggestion-body group must not retain Click or Focus actions, got {:?}",
        phone_group.actions
    );
    let group_labels: Vec<&str> = phone_group
        .children
        .iter()
        .filter_map(|id| {
            connecting_tree
                .nodes
                .iter()
                .find(|n| n.id == *id && n.role == Role::Label)
                .map(|n| {
                    assert!(
                        n.label.is_none(),
                        "Role::Label child must use value, not label: {n:?}"
                    );
                    n.value.as_deref().expect("Role::Label child value")
                })
        })
        .collect();
    assert_eq!(
        group_labels.len(),
        2,
        "phone-check group must expose title and about as Role::Label children, got {group_labels:?}"
    );
    assert!(
        group_labels
            .first()
            .is_some_and(|l| l.contains("still your number")),
        "first phone-check label must carry the phone question, got {group_labels:?}"
    );
    assert!(
        group_labels
            .get(1)
            .is_some_and(|l| l.contains("Keep your number up to date")),
        "second phone-check label must carry the phone subtitle, got {group_labels:?}"
    );
    assert!(
        phone_group.children.iter().any(|id| {
            connecting_tree
                .nodes
                .iter()
                .any(|n| n.id == *id && n.role == Role::Button && n.label.as_deref() == Some("Yes"))
        }) && phone_group.children.iter().any(|id| {
            connecting_tree
                .nodes
                .iter()
                .any(|n| n.id == *id && n.role == Role::Button && n.label.as_deref() == Some("No"))
        }),
        "phone-check group must contain Yes and No buttons"
    );

    // Activating an inline `#select-bar` button while focus is in the sidebar
    // exits multi-select and returns focus to `#chat-rows` instead of letting
    // `keyboard_home` bounce focus to `composer`.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(first, window, cx);
        if !app.selecting_chats() {
            app.toggle_chat_selected(first, cx);
        }
        app.focus_chat_list(window, cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let inline_tree = draw_a11y_tree(vcx);
    let inline_toolbar = inline_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::Toolbar && n.label.as_deref() == Some("Selected chat actions"))
        .expect("#select-bar toolbar");
    let mute_button = inline_toolbar
        .children
        .iter()
        .find_map(|id| {
            inline_tree.nodes.iter().find(|n| {
                n.id == *id
                    && n.role == Role::Button
                    && matches!(n.label.as_deref(), Some("Mute" | "Unmute"))
            })
        })
        .expect("inline Mute/Unmute button in #select-bar");
    vcx.update(|window, cx| {
        window.simulate_a11y_action(mute_button.id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(
        vcx.update(|window, cx| {
            let app = app.read(cx);
            app.focus_sidebar.contains_focused(window, cx)
                && !app.chat_list.focus_chat_list.is_focused(window)
        }),
        "inline Mute button must hold focus inside focus_sidebar before activation"
    );
    vcx.update(|window, cx| {
        window.simulate_a11y_action(mute_button.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.selecting_chats()),
        "inline Mute action must exit multi-select"
    );
    assert!(
        vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "inline #select-bar action must return sidebar focus to #chat-rows"
    );
}

#[gpui_kit::test]
fn select_bar_overflow_and_cancel_focus_restore(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-select-bar-overflow");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    let ids = chat_ids(&app, vcx);
    let first = ids.first().copied().expect("first chat");

    let select_bar_button = |tree: &A11yTreeSnapshot, label: &str| {
        let toolbar = tree
            .nodes
            .iter()
            .find(|n| {
                n.role == Role::Toolbar && n.label.as_deref() == Some("Selected chat actions")
            })
            .expect("#select-bar toolbar");
        toolbar
            .children
            .iter()
            .find_map(|id| {
                tree.nodes.iter().find(|n| {
                    n.id == *id && n.role == Role::Button && n.label.as_deref() == Some(label)
                })
            })
            .unwrap_or_else(|| panic!("{label} button in #select-bar"))
            .clone()
    };

    let open_select_more_via_keyboard = |vcx: &mut VisualTestContext| {
        let tree = draw_a11y_tree(vcx);
        let more_button = select_bar_button(&tree, "More");
        vcx.update(|window, cx| {
            window.simulate_a11y_action(more_button.id, AccessibleAction::Focus, None, cx);
        });
        frames(vcx);
        let more_focus = vcx.update(|window, cx| window.focused(cx));
        vcx.simulate_keystrokes("enter");
        frames(vcx);
        (draw_a11y_tree(vcx), more_focus)
    };

    // 1. Overflow `Select unread` staying in multi-select restores focus to `select-more`.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(first, window, cx);
        app.toggle_chat_selected(first, cx);
        app.focus_chat_list(window, cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let (menu_tree, more_focus) = open_select_more_via_keyboard(vcx);
    assert!(
        more_focus.is_some(),
        "select-more must hold focus before opening menu"
    );
    let select_unread = menu_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Select unread"))
        .expect("Select unread item in select-more overflow menu");
    vcx.update(|window, cx| {
        window.simulate_a11y_action(select_unread.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.selecting_chats()),
        "Select unread must keep multi-select active when a listed chat is selected"
    );
    assert_eq!(
        vcx.update(|window, cx| window.focused(cx)),
        more_focus,
        "Select unread staying in multi-select must return focus specifically to select-more"
    );

    // 2. Overflow `Delete` opens the confirmation dialog and moves focus off the sidebar.
    let (delete_menu_tree, _) = open_select_more_via_keyboard(vcx);
    let delete_item = delete_menu_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Delete"))
        .expect("Delete item in select-more overflow menu");
    vcx.update(|window, cx| {
        window.simulate_a11y_action(delete_item.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        vcx.update(|window, cx| {
            let has_dialog = window.has_active_dialog(cx);
            let app = app.read(cx);
            has_dialog && !app.focus_sidebar.contains_focused(window, cx)
        }),
        "overflow Delete must open the confirmation dialog and leave sidebar focus"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(
        vcx.update(|window, cx| !window.has_active_dialog(cx)),
        "Escape must close the confirmation dialog"
    );

    // 3. Keyboard-opened overflow action exiting multi-select returns focus to `#chat-rows`.
    //    Replace `selected` with an unlisted id (`i64::MAX`) without redrawing so `Select unread`
    //    exits multi-select while the popup is open.
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            for chat in session.chats.values_mut() {
                chat.unread_count = 0;
                chat.is_marked_as_unread = false;
            }
        }
        app.chat_list.selected.clear();
        app.chat_list.selected.insert(first.0);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let (exit_menu_tree, _) = open_select_more_via_keyboard(vcx);
    let select_unread_exit = exit_menu_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Select unread"))
        .expect("Select unread item in open overflow menu");
    app.update_in(vcx, |app, _, _| {
        app.chat_list.selected.clear();
        app.chat_list.selected.insert(i64::MAX);
    });
    vcx.update(|window, cx| {
        window.simulate_a11y_action(select_unread_exit.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.selecting_chats()),
        "Select unread with no listed selection or unread chats must exit multi-select"
    );
    assert!(
        vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "keyboard-opened overflow action exiting multi-select must return focus to #chat-rows"
    );

    // 4. Mouse-clicking `select-more` while focus is in `composer` must preserve
    //    `composer` focus even when the overflow action exits multi-select.
    app.update_in(vcx, |app, window, cx| {
        app.chat_list.selected.clear();
        app.chat_list.selected.insert(first.0);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let mouse_tree = draw_a11y_tree(vcx);
    let more_bounds = select_bar_button(&mouse_tree, "More")
        .bounds
        .expect("select-more bounds");
    vcx.simulate_click(more_bounds.center(), Modifiers::none());
    frames(vcx);
    let mouse_menu_tree = draw_a11y_tree(vcx);
    let mouse_select_unread = mouse_menu_tree
        .nodes
        .iter()
        .find(|n| n.role == Role::MenuItem && n.label.as_deref() == Some("Select unread"))
        .expect("Select unread item after mouse-clicking select-more");
    app.update_in(vcx, |app, _, _| {
        app.chat_list.selected.clear();
        app.chat_list.selected.insert(i64::MAX);
    });
    vcx.update(|window, cx| {
        window.simulate_a11y_action(mouse_select_unread.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.selecting_chats()),
        "mouse overflow action must exit multi-select"
    );
    assert!(
        vcx.update(|window, cx| {
            app.read(cx)
                .composer
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        }),
        "mouse-clicking select-more from composer must preserve composer focus on exit"
    );

    // 5. `select-cancel` (`Exit selection`) returns sidebar focus to `#chat-rows`.
    app.update_in(vcx, |app, _, cx| {
        app.toggle_chat_selected(first, cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let cancel_tree = draw_a11y_tree(vcx);
    let cancel_button = select_bar_button(&cancel_tree, "Exit selection");
    vcx.update(|window, cx| {
        window.simulate_a11y_action(cancel_button.id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(
        vcx.update(|window, cx| {
            let app = app.read(cx);
            app.focus_sidebar.contains_focused(window, cx)
                && !app.chat_list.focus_chat_list.is_focused(window)
        }),
        "select-cancel must hold sidebar focus off #chat-rows before activation"
    );
    vcx.update(|window, cx| {
        window.simulate_a11y_action(cancel_button.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.selecting_chats()),
        "select-cancel must exit multi-select"
    );
    assert!(
        vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "select-cancel must return sidebar focus to #chat-rows"
    );
}

#[gpui_kit::test]
fn hidden_sidebar_focus_sidebar_toggle_peek_and_drawer_focus_trap(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-chat-list-a11y-hidden-drawer");

    // Part A: Wide docked window (1100px) — Frame-0 un-hide preserves `focus_chat_list`,
    // and peeking stays open while keyboard-focused inside `focus_sidebar`.
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    vcx.simulate_keystrokes(SIDEBAR_CHORD);
    app.update(vcx, |app, _| {
        app.frame
            .sidebar
            .advance(SLIDE_DURATION + Duration::from_millis(60));
    });
    frames(vcx);
    assert!(vcx.debug_bounds("sidebar-reveal-edge").is_some());

    // `FocusSidebar` must be ignored while Settings (or another overlay) is open,
    // leaving the hidden sidebar untouched and not stealing focus.
    app.update_in(vcx, |app, _, cx| {
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.frame.sidebar.hidden()),
        "FocusSidebar must not un-hide the sidebar while Settings is open"
    );
    assert!(
        !vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "FocusSidebar must not steal focus from Settings"
    );
    app.update_in(vcx, |app, _, cx| {
        app.close_settings();
        cx.notify();
    });
    frames(vcx);

    // `FocusSidebar` while hidden un-hides AND keeps `focus_chat_list` focused on Frame 0
    // (before advancing the pinned slide clock!).
    vcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    frames(vcx);
    assert!(
        vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "FocusSidebar must keep focus_chat_list focused on Frame 0 of docked un-hide"
    );
    assert!(
        vcx.debug_bounds("sidebar-reveal-edge").is_none(),
        "sidebar-reveal-edge must not double-mount on Frame 0 of un-hiding"
    );

    // Hide again -> returns focus to composer.
    app.update(vcx, |app, _| {
        app.frame
            .sidebar
            .advance(SLIDE_DURATION + Duration::from_millis(60));
    });
    frames(vcx);
    vcx.simulate_keystrokes(SIDEBAR_CHORD);
    app.update(vcx, |app, _| {
        app.frame
            .sidebar
            .advance(SLIDE_DURATION + Duration::from_millis(60));
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .composer
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }));

    // Mouse-peek the sidebar, then focus `#chat-rows` via keyboard (`FocusSidebar` while peeking):
    // moving pointer away + waiting past `LEAVE_GRACE` must keep the peeking column open.
    vcx.simulate_mouse_move(
        point(px(2.), px(400.)),
        Option::<MouseButton>::None,
        Modifiers::default(),
    );
    app.update(vcx, |app, _| {
        app.frame
            .sidebar
            .advance(SLIDE_DURATION + Duration::from_millis(60));
    });
    frames(vcx);
    assert!(vcx.debug_bounds("sidebar-peek").is_some());
    vcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    frames(vcx);
    vcx.simulate_mouse_move(
        point(px(900.), px(400.)),
        Option::<MouseButton>::None,
        Modifiers::default(),
    );
    frames(vcx);
    app.update(vcx, |app, _| app.frame.sidebar.advance(LEAVE_GRACE));
    vcx.executor()
        .advance_clock(LEAVE_GRACE + Duration::from_millis(20));
    frames(vcx);
    assert!(
        vcx.debug_bounds("sidebar-peek").is_some(),
        "peeking sidebar must stay held while focused inside focus_sidebar"
    );

    // Part B: Drawer band (800px Floating) — `FocusSidebar` opens `Peek::Held` drawer,
    // `DismissLayer::focus_trap` keeps `Tab` inside the drawer (never escaping to composer),
    // and `ToggleSidebar` closes the drawer and returns focus to composer.
    let (drawer_app, mut dvcx) = open_demo(cx, "ready-chats", 800., 800.);
    let dvcx = &mut dvcx;
    let open_id = chat_ids(&drawer_app, dvcx)
        .first()
        .copied()
        .expect("chat for drawer");
    drawer_app.update_in(dvcx, |app, window, cx| {
        app.set_appearance(cx, |a| a.layout = LayoutStyle::Floating);
        app.select_listed_chat(open_id, window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    });
    drawer_app.update(dvcx, |app, _| {
        app.frame
            .sidebar
            .advance(SLIDE_DURATION + Duration::from_millis(60));
    });
    frames(dvcx);
    assert!(drawer_app.read_with(dvcx, |app, _| app.shell_layout().drawer()));

    dvcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    drawer_app.update(dvcx, |app, _| {
        app.frame
            .sidebar
            .advance(SLIDE_DURATION + Duration::from_millis(60));
    });
    frames(dvcx);
    assert_eq!(
        drawer_app.read_with(dvcx, |app, _| app.frame.sidebar.pointer()),
        Peek::Held
    );
    assert!(dvcx.update(|window, cx| {
        drawer_app
            .read(cx)
            .chat_list
            .focus_chat_list
            .is_focused(window)
    }));

    // Repeated Tab presses must stay inside the drawer's `focus_drawer` trap
    // and never leak behind the scrim to the composer.
    for _ in 0..12 {
        dvcx.simulate_keystrokes("tab");
        frames(dvcx);
        dvcx.update(|window, cx| {
            let app = drawer_app.read(cx);
            assert!(
                app.frame.focus_drawer.contains_focused(window, cx),
                "Tab escaped held sidebar drawer focus trap"
            );
            assert!(
                !app.composer.read(cx).focus_handle(cx).is_focused(window),
                "Tab leaked through held drawer scrim into composer"
            );
        });
    }

    // Closing the drawer returns focus to composer.
    dvcx.simulate_keystrokes(SIDEBAR_CHORD);
    drawer_app.update(dvcx, |app, _| {
        app.frame
            .sidebar
            .advance(SLIDE_DURATION + Duration::from_millis(60));
    });
    frames(dvcx);
    assert!(dvcx.update(|window, cx| {
        drawer_app
            .read(cx)
            .composer
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }));
}
