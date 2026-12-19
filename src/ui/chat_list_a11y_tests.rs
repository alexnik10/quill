//! Headless GPUI behavioral tests for M3 (`chat-list-a11y-focus-nav`):
//! focus split (`focus_sidebar` vs. `focus_chat_list`), empty-list tab-stop,
//! cached-view replay safety, normal vs. multi-select Role/State contract,
//! 1-based `posinset` (excluding `StoryStrip`), Unread deduplication,
//! focus-in selection guarantee, row disappearance clamping, Archive/Community
//! `Escape` restore, AccessKit row actions, keyboard shortcuts (`Space`,
//! `Cmd/Ctrl+Enter`, `Shift+F10` / `Cmd/Ctrl+\`, multi-select `Escape`),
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
use gpui_kit::component::Root;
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

#[cfg(target_os = "macos")]
const CHAT_MENU_CHORD: &str = "cmd-\\";
#[cfg(not(target_os = "macos"))]
const CHAT_MENU_CHORD: &str = "ctrl-\\";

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
    let _prefs = own_appearance_prefs("quill-m3-focus-split");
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
    // without passing through the search input (which still auto-opens on focus until M5).
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    let mut reached_non_empty = false;
    for _ in 0..30 {
        vcx.simulate_keystrokes("shift-tab");
        frames(vcx);
        if vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)) {
            reached_non_empty = true;
            break;
        }
    }
    assert!(
        reached_non_empty,
        "non-empty #chat-rows must be reachable via Shift+Tab"
    );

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

    // An empty list — even when `StoryStrip` is expanded as `items[0]` — disables
    // `focus_chat_list`'s tab stop so Tab skips `#chat-rows`.
    app.update_in(vcx, |app, _, cx| {
        app.set_chat_list_view(ChatListFilter::Unread, None);
        if let Some(session) = app.demo_session.as_mut() {
            for chat in session.chats.values_mut() {
                chat.unread_count = 0;
                chat.is_marked_as_unread = false;
            }
        }
        app.stories.strip.pull.expand_in_place();
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert_eq!(
            app.chat_list
                .items
                .iter()
                .filter(|item| item.list_row().is_some())
                .count(),
            0
        );
    });
    for _ in 0..30 {
        vcx.simulate_keystrokes("shift-tab");
        frames(vcx);
        assert!(
            !vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
            "empty chat list (including StoryStrip-only) must skip Shift+Tab"
        );
    }
}

#[gpui_kit::test]
fn normal_and_multiselect_role_contract_posinset_and_unread_dedup(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m3-roles-dedup");
    let (app, mut vcx) = open_demo(cx, "ready-communities", 1100., 800.);
    let vcx = &mut vcx;

    // Expand `StoryStrip` at `items[0]` so we verify `posinset` and `size_of_set`
    // exclude the non-selectable strip.
    let (first_chat, second_chat) = app.update_in(vcx, |app, window, cx| {
        app.stories.strip.pull.expand_in_place();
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
        app.select_listed_chat(first, window, cx);
        app.notify_sidebar(cx);
        cx.notify();
        (first, second)
    });
    frames(vcx);

    let normal = draw_a11y_tree(vcx);
    let list_node = node_by_tag(&normal, quill::agent::ui_driver::redact::PART_ROWS);
    assert_eq!(list_node.role, Role::ListBox);
    assert_eq!(list_node.label, None);
    let selectable_count = app.read_with(vcx, |app, _| {
        app.chat_list
            .items
            .iter()
            .filter(|item| item.list_row().is_some())
            .count()
    });
    assert_eq!(list_node.size_of_set, Some(selectable_count));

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
    let dedup_count = app.read_with(vcx, |app, _| {
        app.chat_list
            .items
            .iter()
            .filter(|item| {
                matches!(
                    item,
                    ChatListItem::Chat {
                        id: ChatId(9991),
                        ..
                    }
                )
            })
            .count()
    });
    assert_eq!(
        dedup_count, 1,
        "Unread filter must deduplicate ChatId(9991)"
    );
    let dedup_tree = draw_a11y_tree(vcx);
    let tag_9991 = quill::agent::ui_driver::redact::chat_tag(9991);
    assert_eq!(
        dedup_tree
            .nodes
            .iter()
            .filter(|n| n.tag.as_deref() == Some(tag_9991.as_str()))
            .count(),
        1
    );
}

#[gpui_kit::test]
fn focus_in_selection_guarantee_disappearance_clamp_and_archive_escape(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m3-focus-in-recovery");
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
    seed_archived_chat(&app, vcx, 9901);
    let ids = chat_ids(&app, vcx);
    assert!(ids.len() >= 4, "fixture needs at least 4 chats");

    // Mouse-modality programmatic focus must NOT auto-select a row.
    app.update_in(vcx, |app, window, cx| app.focus_chat_list(window, cx));
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.chat_list.keys.has_list_selection()),
        "mouse-modality focus must not flash keyboard selection"
    );

    // Move focus to composer, open chat[1] (a private chat with composer),
    // switch to keyboard modality, and focus `#chat-rows`:
    // focus-in selects the open chat without changing which chat is open.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(ids[1], window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .composer
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }));
    vcx.simulate_keystrokes(FOCUS_SIDEBAR_CHORD);
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list.keys.list_highlighted(ListRow::Chat(ids[1]))
    }));
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(ids[1]),
        "focus-in must not change open chat"
    );

    // Row disappearance clamping: removing the highlighted row clamps to `min(old_ix, new_len - 1)`.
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
    assert!(
        app.read_with(vcx, |app, _| {
            app.chat_list
                .keys
                .list_highlighted(ListRow::Chat(expected_neighbor))
        }),
        "removing highlighted row must clamp to neighbor at same index"
    );

    // Seed a populated folder (3) and an initially empty folder (4) so warm,
    // cold/async-loading, and unfocused folder switches can all be verified.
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

    // Focused in-place view switch (`Enter` on `ListRow::Archive`): `#chat-rows` stays
    // focused and immediately restores a valid row highlight + `active_descendant` on Frame 1.
    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list.keys.list_highlighted(ListRow::Archive)
    }));
    vcx.simulate_keystrokes("enter");
    let archive_tree = draw_a11y_tree(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.filter()),
        ChatListFilter::Archived
    );
    assert!(vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)));
    assert!(
        app.read_with(vcx, |app, _| {
            app.chat_list
                .keys
                .list_highlighted(ListRow::Chat(ChatId(9901)))
        }),
        "entering Archive while `#chat-rows` is focused must highlight archived row 0 on Frame 1"
    );
    let archived_node = node_by_tag(
        &archive_tree,
        &quill::agent::ui_driver::redact::chat_tag(9901),
    );
    assert_eq!(archive_tree.active_descendant, Some(archived_node.id));

    // Archive Escape restore: pressing Escape returns to `All`, focuses `focus_chat_list`,
    // highlights `ListRow::Archive`, and makes it active_descendant.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.filter()),
        ChatListFilter::All
    );
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list.keys.list_highlighted(ListRow::Archive)
    }));
    let tree = draw_a11y_tree(vcx);
    let archive_node = node_by_tag(&tree, quill::agent::ui_driver::redact::ARCHIVE);
    assert_eq!(tree.active_descendant, Some(archive_node.id));

    // Focused folder switch (`NextFolder`): `#chat-rows` stays focused and preserves a
    // valid `active_descendant` inside the new folder on Frame 1.
    vcx.simulate_keystrokes("ctrl-shift-down");
    let folder_tree = draw_a11y_tree(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(3)
    );
    assert!(vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)));
    assert!(
        app.read_with(vcx, |app, _| {
            app.chat_list
                .keys
                .list_highlighted(ListRow::Chat(ChatId(9903)))
        }),
        "switching folder while `#chat-rows` is focused must highlight a row on Frame 1"
    );
    let folder_chat_node = node_by_tag(
        &folder_tree,
        &quill::agent::ui_driver::redact::chat_tag(9903),
    );
    assert_eq!(folder_tree.active_descendant, Some(folder_chat_node.id));

    // Cold/async-loading folder switch (`NextFolder` into initially empty folder 4):
    // Frame 1 stays focused with `rows.is_empty()` (`tab_stop == false`), and Frame 2
    // selects row 0 + `active_descendant` immediately once the folder's chat arrives.
    vcx.simulate_keystrokes("ctrl-shift-down");
    let empty_folder_tree = draw_a11y_tree(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(4)
    );
    assert!(app.read_with(vcx, |app, _| app.chat_list.items.is_empty()));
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
    assert!(
        app.read_with(vcx, |app, _| {
            app.chat_list
                .keys
                .list_highlighted(ListRow::Chat(ChatId(9904)))
        }),
        "cold folder arrival while `#chat-rows` stayed focused must highlight row 0 on Frame 2"
    );
    let async_chat_node = node_by_tag(
        &loaded_folder_tree,
        &quill::agent::ui_driver::redact::chat_tag(9904),
    );
    assert_eq!(
        loaded_folder_tree.active_descendant,
        Some(async_chat_node.id)
    );

    // Same-view >4px mouse move with screen reader active still drops keyboard highlight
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
    vcx.simulate_mouse_move(
        list_bounds.center() + point(px(20.), px(0.)),
        Option::<MouseButton>::None,
        Modifiers::default(),
    );
    frames(vcx);
    let after_mouse_tree = draw_a11y_tree(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.chat_list.keys.has_list_selection()),
        ">4px mouse move must drop keyboard highlight even with screen reader active"
    );
    assert_eq!(after_mouse_tree.active_descendant, None);
    app.update_in(vcx, |app, _, _| {
        app.message_ui.a11y.force_screen_reader = false;
    });

    // Disappearance-to-empty followed by blur before new rows arrive clears `ReenterView`,
    // yielding zero ghost `nav_fill` when a chat later arrives in that folder.
    vcx.simulate_keystrokes("down");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list
            .keys
            .list_highlighted(ListRow::Chat(ChatId(9904)))
    }));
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
    assert!(app.read_with(vcx, |app, _| app.chat_list.items.is_empty()));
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

    // Unfocused folder switch must NOT flash a ghost keyboard highlight (`nav_fill`).
    app.update_in(vcx, |app, window, cx| {
        window.blur(cx);
        app.open_folder_tab(None, cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        None
    );
    assert!(
        !vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "`#chat-rows` must remain unfocused after unfocused folder switch"
    );
    assert!(
        !app.read_with(vcx, |app, _| app.chat_list.keys.has_list_selection()),
        "unfocused folder switch must leave `has_list_selection() == false` (no ghost nav_fill)"
    );
}

#[gpui_kit::test]
fn accesskit_actions_focus_scroll_and_click_drive_chat_and_archive_rows(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m3-a11y-actions");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    seed_archived_chat(&app, vcx, 9902);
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

    // `Action::ScrollIntoView` does not change keyboard highlight.
    let other_tag = quill::agent::ui_driver::redact::chat_tag(ids[2].0);
    let other_node = node_by_tag(&after_focus, &other_tag);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(other_node.id, AccessibleAction::ScrollIntoView, None, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| {
        app.chat_list.keys.list_highlighted(ListRow::Chat(target))
    }));

    // `Action::Click` opens the chat in normal mode.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(target_after_focus.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_chat_id()),
        Some(target)
    );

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
}

#[gpui_kit::test]
fn shortcuts_space_context_menu_forum_items_and_multiselect_escape(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m3-keys-menus");
    let (app, mut vcx) = open_demo(cx, "ready-forum-row-topics", 1100., 800.);
    let vcx = &mut vcx;

    // Focus `#chat-rows` and highlight forum chat 71 ("Dev Forum", unread topic 6 "Off topic").
    app.update_in(vcx, |app, window, cx| {
        app.focus_chat_list(window, cx);
        app.select_list_row(ListRow::Chat(ChatId(71)), window);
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
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| !app.context_menu_open()));

    // `Cmd/Ctrl+\` opens the highlighted row's menu too (test on failed-topics
    // forum chat 73 to also verify `Retry loading topics`).
    app.update_in(vcx, |app, window, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.threads.forum_topics.fail(73, "failed");
        }
        app.focus_chat_list(window, cx);
        app.select_list_row(ListRow::Chat(ChatId(73)), window);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes(CHAT_MENU_CHORD);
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

    // Multi-select mode: `Space` toggles the highlighted chat, `Shift+F10` / `Cmd/Ctrl+\`
    // are swallowed (no menu opens), and `Escape` exits multi-select while preserving focus.
    app.update_in(vcx, |app, window, cx| {
        app.toggle_chat_selected(ChatId(71), cx);
        app.focus_chat_list(window, cx);
        app.select_list_row(ListRow::Chat(ChatId(72)), window);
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
    vcx.simulate_keystrokes(CHAT_MENU_CHORD);
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "Cmd/Ctrl+\\ must be swallowed in multi-select without bubbling to open chat menu"
    );

    // `Escape` from `#chat-rows` exits multi-select and keeps focus on `focus_chat_list`.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| !app.selecting_chats()));
    assert!(vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)));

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
    let _prefs = own_appearance_prefs("quill-m3-header-select-suggestion");
    let (app, mut vcx) = open_demo(cx, "ready-chats", 1100., 800.);
    let vcx = &mut vcx;
    let first = chat_ids(&app, vcx).first().copied().expect("first chat");

    // 1. `#select-bar`: `Role::Toolbar`, localized counter, `HasPopup::Menu` on `select-more`.
    // 2. `proxy-shield`: live status in `accessibility_label` with no redundant `description`.
    // 3. `suggestion-body`: clickable suggestion (`ACTION_PASSWORD`) exposes `Role::Button`.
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
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some("Proxy settings, enabled"))
        .expect("proxy-shield enabled label");
    assert_eq!(proxy_enabled.description, None);

    assert!(
        tree.nodes.iter().any(|n| {
            n.role == Role::Button && n.label.as_deref().is_some_and(|l| l.contains("password"))
        }),
        "clickable suggestion-body must expose Role::Button"
    );

    // Switch proxy to connecting and suggestion to `CheckPhone`:
    // `proxy-shield` updates label without redundant description, and `suggestion-body`
    // must NOT be a button wrapper around `Yes`/`No`.
    app.update_in(vcx, |app, _, cx| {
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
    let proxy_connecting = connecting_tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::Button && n.label.as_deref() == Some("Proxy settings, connecting…")
        })
        .expect("proxy-shield connecting label");
    assert_eq!(proxy_connecting.description, None);
    assert!(
        !connecting_tree.nodes.iter().any(|n| {
            n.role == Role::Button
                && n.label
                    .as_deref()
                    .is_some_and(|l| l.contains("phone number"))
        }),
        "phone-check suggestion-body must not wrap Yes/No in a Button"
    );
}

#[gpui_kit::test]
fn hidden_sidebar_focus_sidebar_toggle_peek_and_drawer_focus_trap(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m3-hidden-drawer");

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
    // Keep keyboard modality active while checking `sidebar_peek_held`.
    vcx.simulate_keystrokes("down");
    app.update(vcx, |app, _| app.frame.sidebar.advance(LEAVE_GRACE));
    vcx.executor()
        .advance_clock(LEAVE_GRACE + Duration::from_millis(20));
    frames(vcx);
    assert!(
        vcx.debug_bounds("sidebar-peek").is_some(),
        "peeking sidebar must stay held while keyboard-focused inside focus_sidebar"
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
    for _ in 0..20 {
        dvcx.simulate_keystrokes("tab");
        frames(dvcx);
        dvcx.update(|window, cx| {
            let app = drawer_app.read(cx);
            assert!(
                app.chat_list.focus_drawer.contains_focused(window, cx),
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
