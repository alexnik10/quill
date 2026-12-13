//! Headless GPUI AccessKit tests for S02 shell landmarks, F6 pane cycling,
//! global banners, main menu popover, pop-out chat windows, and secondary
//! windows (G1–G6).
#![cfg(test)]
#![cfg(feature = "demo-capture")]
#![deny(clippy::indexing_slicing)]

use super::test_support::{A11yTree, snapshot};
use super::{LIVE_ASSERTIVE_ID, LIVE_POLITE_ID};
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{Live, NodeId, Orientation};
use gpui_kit::component::{Root, WindowExt as _};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AccessibleAction, AnyWindowHandle, AppContext, Entity, Focusable, Role, TestAppContext,
    VisualTestContext, px, size,
};
use quill::agent::ui_driver::redact::{
    PART_FOLDERS, PART_SEARCH, REGION_CHAT, REGION_CHAT_LIST, REGION_PANELS,
};
use quill::crash_log::PendingCrash;
use quill::folder_icons::FolderTabsView;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::notify::OsNotification;
use quill::notify::custom::NotifyPlatform;
use quill::state::InfoPanelTarget;
use quill::telegram::ConnectionState;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn open_quill_demo(
    cx: &mut TestAppContext,
    demo_name: &str,
) -> (Entity<QuillApp>, AnyWindowHandle, VisualTestContext) {
    let root = quill::scratch::process_dir("quill-a11y-s02");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot: Rc<RefCell<Option<Entity<QuillApp>>>> = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named(demo_name);
    let handle = cx.open_window(size(px(1200.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        if let Ok(mut guard) = slot_in.try_borrow_mut() {
            *guard = Some(view.clone());
        }
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot
        .try_borrow()
        .ok()
        .and_then(|guard| guard.clone())
        .expect("app created");
    let any_handle: AnyWindowHandle = handle.into();
    let mut vcx = VisualTestContext::from_window(any_handle, cx);
    frames(&mut vcx);
    (app, any_handle, vcx)
}

fn is_descendant(tree: &A11yTree, ancestor: NodeId, target: NodeId) -> bool {
    let mut stack = vec![ancestor];
    while let Some(id) = stack.pop() {
        let Some(node) = tree.node(id) else {
            continue;
        };
        for &child in &node.children {
            if child == target {
                return true;
            }
            stack.push(child);
        }
    }
    false
}

fn assert_tree_contains_no_text(tree: &A11yTree, forbidden: &str) {
    for node in &tree.0.nodes {
        assert!(
            !node.label.as_deref().is_some_and(|s| s.contains(forbidden)),
            "tree leaked {forbidden:?} in node label: {node:#?}"
        );
        assert!(
            !node.value.as_deref().is_some_and(|s| s.contains(forbidden)),
            "tree leaked {forbidden:?} in node value: {node:#?}"
        );
    }
}

// ---------------------------------------------------------------------------
// G1: Main window landmarks, sidebar focus node, Left rail TabList separation,
//     a11y_tag preservation, Complementary side panels, and slice replay
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn main_window_exposes_labeled_landmarks_preserves_a11y_tags_and_survives_slice_replay(
    cx: &mut TestAppContext,
) {
    let (app, _main, mut vcx) = open_quill_demo(cx, "ready-chats");
    let vcx = &mut vcx;

    let tree = snapshot(vcx);

    // Core landmarks present with localized labels.
    assert!(
        tree.by_role(Role::Navigation)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::Q_CHATLIST_CHAT_FOLDERS))),
        "expected Chat folders Navigation landmark"
    );
    assert!(
        tree.by_role(Role::Search)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::Q_CHAT_SEARCH))),
        "expected Search landmark"
    );
    assert!(
        tree.by_role(Role::Region)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::Q_MISC_KEY_GROUP_CHAT_LIST))),
        "expected Chat list Region landmark"
    );
    assert!(
        tree.by_role(Role::Main).iter().any(|n| n
            .label
            .as_deref()
            .is_some_and(|l| l.starts_with("Conversation — "))),
        "expected named Conversation Main landmark, found: {:#?}",
        tree.by_role(Role::Main)
    );
    assert!(
        tree.by_role(Role::Region)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::Q_SR_MESSAGE_COMPOSER))),
        "expected Message composer Region landmark"
    );
    assert!(
        tree.by_role(Role::Complementary).is_empty(),
        "Complementary landmark must be absent when no side panel is open"
    );

    // Preserved .a11y_tag annotations for agent_driver_tree redaction.
    for tag in [REGION_CHAT_LIST, REGION_CHAT, PART_SEARCH, PART_FOLDERS] {
        assert!(
            !tree.by_tag(tag).is_empty(),
            "expected preserved a11y_tag {tag:?}"
        );
    }

    // Sidebar focus node guard: focusing self.focus_sidebar must produce a real
    // focused AccessKit node (Role::Region), never dropped by focus_without_node.
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.focus_sidebar, cx);
    });
    frames(vcx);
    let focused_tree = snapshot(vcx);
    let focused = focused_tree
        .focused_node()
        .expect("focus_sidebar must resolve to a focused AccessKit node");
    assert_eq!(focused.role, Role::Region);
    assert_eq!(
        focused.label.as_deref(),
        Some(tr(keys::Q_MISC_KEY_GROUP_CHAT_LIST))
    );

    // Left folder-rail layout: Navigation encloses Vertical TabList, and
    // folder-manage Button sits inside Navigation but OUTSIDE TabList.
    app.update(vcx, |app, cx| {
        app.appearance.folder_tabs_view = FolderTabsView::Left;
        cx.notify();
    });
    frames(vcx);
    let rail_tree = snapshot(vcx);
    let nav = rail_tree
        .by_role(Role::Navigation)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(tr(keys::Q_CHATLIST_CHAT_FOLDERS)))
        .expect("Left folder-rail Navigation landmark");
    let tablist = rail_tree
        .by_role(Role::TabList)
        .into_iter()
        .find(|n| n.orientation == Some(Orientation::Vertical))
        .expect("Left folder-rail Vertical TabList");
    let manage_btn = rail_tree
        .by_role(Role::Button)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(tr(keys::Q_CHATLIST_MANAGE_CHAT_FOLDERS)))
        .expect("folder-manage Button in Left rail");
    assert!(is_descendant(&rail_tree, nav.id, tablist.id));
    assert!(is_descendant(&rail_tree, nav.id, manage_btn.id));
    assert!(
        !is_descendant(&rail_tree, tablist.id, manage_btn.id),
        "folder-manage Button must sit outside Role::TabList"
    );

    // Switch back to Top folder tabs and open Info Panel -> Complementary appears.
    app.update_in(vcx, |app, window, cx| {
        app.appearance.folder_tabs_view = FolderTabsView::Top;
        app.open_info_panel_target(InfoPanelTarget::SavedMessages, window, cx);
        cx.notify();
    });
    frames(vcx);
    let panel_tree = snapshot(vcx);
    let comp = panel_tree
        .by_role(Role::Complementary)
        .into_iter()
        .find(|n| n.tag.as_deref() == Some(REGION_PANELS))
        .expect("Complementary side-panels landmark with REGION_PANELS tag");
    assert!(
        comp.label
            .as_deref()
            .is_some_and(|l| l.starts_with(tr(keys::Q_SR_CHAT_INFO))),
        "expected Chat info Complementary label, got {:?}",
        comp.label
    );

    // Trigger conversation-only cached slice redraw -> landmarks, tags, and focus survive replay.
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.focus_sidebar, cx);
        app.notify_conversation(cx);
    });
    frames(vcx);
    let replay_tree = snapshot(vcx);
    assert!(
        replay_tree
            .by_role(Role::Navigation)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::Q_CHATLIST_CHAT_FOLDERS)))
    );
    assert!(!replay_tree.by_tag(REGION_CHAT_LIST).is_empty());
    assert!(!replay_tree.by_tag(REGION_CHAT).is_empty());
    assert!(!replay_tree.by_tag(REGION_PANELS).is_empty());
    assert_eq!(
        replay_tree.focused_node().map(|n| n.role),
        Some(Role::Region)
    );
}

// ---------------------------------------------------------------------------
// G2: F6 / Shift+F6 pane cycling, hidden-pane skipping, and modal/popover/lock guards
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn f6_and_shift_f6_cycle_visible_panes_skip_hidden_panes_and_block_escape_from_modals(
    cx: &mut TestAppContext,
) {
    let (app, _main, mut vcx) = open_quill_demo(cx, "ready-chats");
    let vcx = &mut vcx;

    // Helper returning which top-level pane currently owns focus.
    let active_pane = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| -> &'static str {
        app.update_in(vcx, |app, window, cx| {
            let search = app.search_ui.input.read(cx).focus_handle(cx);
            let composer = app.composer.read(cx).focus_handle(cx);
            if app.frame.focus_folders.contains_focused(window, cx) {
                "folders"
            } else if search.contains_focused(window, cx) {
                "search"
            } else if app.focus_sidebar.contains_focused(window, cx) {
                "chat_list"
            } else if app.frame.focus_forum.contains_focused(window, cx) {
                "forum"
            } else if app.message_ui.history_focus.contains_focused(window, cx) {
                "history"
            } else if composer.contains_focused(window, cx) {
                "composer"
            } else if app.frame.focus_panels.contains_focused(window, cx) {
                "panels"
            } else {
                "other"
            }
        })
    };

    // Start in Composer, cycle forward through visible panes and wrap around.
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "composer");

    let mut visited = Vec::new();
    for _ in 0..5 {
        vcx.simulate_keystrokes("f6");
        frames(vcx);
        visited.push(active_pane(&app, vcx));
    }
    assert_eq!(
        visited,
        vec!["folders", "search", "chat_list", "history", "composer"]
    );

    // Shift+F6 steps backward cleanly.
    vcx.simulate_keystrokes("shift-f6");
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "history");
    vcx.simulate_keystrokes("shift-f6");
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "chat_list");

    // Hide sidebar -> Folders, Search, and ChatList are skipped (History <-> Composer).
    app.update_in(vcx, |app, window, cx| {
        app.toggle_sidebar(window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "composer");
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "history");
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "composer");

    // Open Info Panel -> Complementary panels join the cycle.
    app.update_in(vcx, |app, window, cx| {
        app.open_info_panel_target(InfoPanelTarget::SavedMessages, window, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "panels");

    // Restore sidebar before modal/popover/lock negative guards.
    app.update_in(vcx, |app, window, cx| {
        app.toggle_sidebar(window, cx);
        cx.notify();
    });
    frames(vcx);

    // Blocker 1: Kit modal dialog (DialogKind::MyChats) must block F6 escape.
    app.update(vcx, |app, cx| {
        app.open_my_chats(false, cx);
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| window.has_active_dialog(cx)));
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert_eq!(
        active_pane(&app, vcx),
        "other",
        "F6 must not escape active modal dialog into background shell panes"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);

    // Blocker 2: main-menu-popover must block F6 escape.
    vcx.update(|window, cx| window.click("main-menu", cx));
    frames(vcx);
    let filter_focused = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.update_in(vcx, |app, window, cx| {
            app.main_menu
                .filter
                .focus_handle(cx)
                .contains_focused(window, cx)
        })
    };
    assert!(
        filter_focused(&app, vcx),
        "main-menu-popover filter should hold focus when open"
    );
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert!(
        filter_focused(&app, vcx),
        "F6 must not steal focus out of main-menu-popover"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);

    // Blocker 3: Open kit DropdownMenu (PopupMenu) must block F6 escape.
    vcx.update(|window, cx| window.click("folder-tabs-more", cx));
    frames(vcx);
    let menu_open = snapshot(vcx);
    assert!(
        !menu_open.by_role(Role::Menu).is_empty(),
        "clicking folder-tabs-more should open PopupMenu"
    );
    let menu_focus_before = menu_open.focused_node().map(|n| n.id);
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    let menu_after_f6 = snapshot(vcx);
    assert!(
        !menu_after_f6.by_role(Role::Menu).is_empty(),
        "F6 must not dismiss or steal focus out of open PopupMenu"
    );
    assert_eq!(
        menu_after_f6.focused_node().map(|n| n.id),
        menu_focus_before,
        "F6 must leave focus inside open folder-tabs-more PopupMenu"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);

    // Left folder-rail remains reachable via F6 / Shift+F6 even while global Search is open.
    app.update_in(vcx, |app, window, cx| {
        app.appearance.folder_tabs_view = FolderTabsView::Left;
        app.open_search_ui(window, cx);
    });
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "search");
    vcx.simulate_keystrokes("shift-f6");
    frames(vcx);
    assert_eq!(
        active_pane(&app, vcx),
        "folders",
        "Left folder-rail must remain reachable via Shift+F6 while Search is open"
    );
    vcx.simulate_keystrokes("escape");
    app.update(vcx, |app, cx| {
        app.appearance.folder_tabs_view = FolderTabsView::Top;
        cx.notify();
    });
    frames(vcx);

    // One-column narrow window with sidebar.hidden() == true and no open chat
    // must still cycle full-screen sidebar panes via F6 instead of going dead.
    app.update_in(vcx, |app, window, cx| {
        app.toggle_sidebar(window, cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.open = quill::state::OpenView::Closed;
        }
        cx.notify();
    });
    vcx.simulate_resize(size(px(500.), px(800.)));
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.frame.focus_folders, cx);
    });
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "folders");
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert_eq!(
        active_pane(&app, vcx),
        "search",
        "one-column narrow window with hidden sidebar must still cycle sidebar panes"
    );
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert_eq!(active_pane(&app, vcx), "chat_list");

    // Blocker 4: Passcode lock must block F6 escape and keep background panes hidden.
    app.update(vcx, |app, cx| {
        app.set_locked(true, cx);
    });
    frames(vcx);
    vcx.simulate_keystrokes("f6");
    frames(vcx);
    assert_eq!(
        active_pane(&app, vcx),
        "other",
        "F6 must not focus any background pane while locked"
    );
}

// ---------------------------------------------------------------------------
// G3: Global connection & disk banners announce once, no duplicate live,
//     lock-screen isolation, and modal disk-full AlertDialog focus trap
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn global_connection_and_disk_banners_announce_once_without_duplicate_live_or_redraw_spam(
    cx: &mut TestAppContext,
) {
    let (app, _main, mut vcx) = open_quill_demo(cx, "ready-chats");
    let vcx = &mut vcx;

    // Ready -> WaitingForNetwork: LIVE_ASSERTIVE_ID announces once, visual Alert has live == None.
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.connection = ConnectionState::WaitingForNetwork;
        }
        cx.notify();
    });
    frames(vcx);
    let offline_tree = snapshot(vcx);
    let waiting_text = tr(keys::Q_MISC_WAITING_FOR_NETWORK);
    assert_eq!(
        offline_tree
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        Some(waiting_text)
    );
    let offline_alert = offline_tree
        .by_role(Role::Alert)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(waiting_text))
        .expect("visual offline Alert banner present for browse mode");
    assert_eq!(
        offline_alert.live, None,
        "visual offline Alert must set live(None) to avoid duplicate speech with A11yAnnouncer"
    );

    // Second unchanged frame produces no \u{200B} parity flip (zero redraw spam).
    let steady_tree = snapshot(vcx);
    assert_eq!(
        steady_tree
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        Some(waiting_text)
    );

    // Lock-screen isolation while offline: waiting text must not leak into locked_root.
    app.update(vcx, |app, cx| app.set_locked(true, cx));
    frames(vcx);
    let locked_tree = snapshot(vcx);
    assert_tree_contains_no_text(&locked_tree, waiting_text);
    assert_eq!(
        locked_tree
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        None
    );

    // Unlock and transition WaitingForNetwork -> Connecting -> Ready.
    app.update(vcx, |app, cx| app.set_locked(false, cx));
    frames(vcx);
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.connection = ConnectionState::Connecting;
        }
        cx.notify();
    });
    frames(vcx);
    let connecting_tree = snapshot(vcx);
    let connecting_text = tr(keys::Q_MISC_CONNECTION_CONNECTING);
    assert_eq!(
        connecting_tree
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        Some(connecting_text)
    );
    let status_strip = connecting_tree
        .by_role(Role::Status)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(connecting_text))
        .expect("transitioning connection-status strip");
    assert!(status_strip.busy);

    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.connection = ConnectionState::Ready;
        }
        cx.notify();
    });
    frames(vcx);
    let ready_tree = snapshot(vcx);
    assert_eq!(
        ready_tree
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some(tr(keys::Q_OPS_CONNECTED))
    );

    // Full-disk cover requires two readings below close (CONFIRM_READ).
    app.update(vcx, |app, cx| {
        app.apply_disk_reading(Some(0), cx);
        app.apply_disk_reading(Some(0), cx);
    });
    frames(vcx);
    let disk_tree = snapshot(vcx);
    let disk_title = tr(keys::Q_DISK_FULL_TITLE);
    let disk_dialog = disk_tree.assert_modal_dialog(disk_title);
    assert_eq!(disk_dialog.role, Role::AlertDialog);
    assert_eq!(
        disk_tree
            .by_author_id(LIVE_ASSERTIVE_ID)
            .and_then(|n| n.label.as_deref()),
        Some(disk_title)
    );
    let focused_in_cover = app.update_in(vcx, |app, window, cx| {
        app.disk.cover_focus.contains_focused(window, cx)
    });
    assert!(
        focused_in_cover,
        "disk_full_cover must receive initial focus inside its modal focus trap"
    );

    // Losing focus to a detached handle while disk_full_cover is mounted must
    // recover into disk.cover_focus and never escape behind the modal cover.
    let detached = vcx.update(|window, cx| {
        let handle = cx.focus_handle();
        window.focus(&handle, cx);
        handle
    });
    frames(vcx);
    assert!(!vcx.update(|window, _| detached.is_focused(window)));
    assert!(
        app.update_in(vcx, |app, window, cx| {
            app.disk.cover_focus.contains_focused(window, cx)
        }),
        "KeyboardHome must recover focus inside disk_full_cover while disk screen is shown"
    );
}

// ---------------------------------------------------------------------------
// G4: Main menu popover label, arrow announcements, empty status dedup, focus return
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn main_menu_popover_exposes_dialog_label_arrow_announcements_empty_status_and_focus_return(
    cx: &mut TestAppContext,
) {
    let (_app, _main, mut vcx) = open_quill_demo(cx, "ready-chats");
    let vcx = &mut vcx;

    // Focus the main-menu trigger (keyboard activation path) and open main-menu-popover.
    let trigger_id = snapshot(vcx)
        .by_role(Role::Button)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(tr(keys::MAIN_MENU)))
        .expect("main-menu trigger before open")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(trigger_id, AccessibleAction::Focus, None, cx);
        window.click("main-menu", cx);
    });
    frames(vcx);

    let open_tree = snapshot(vcx);
    let trigger = open_tree
        .by_role(Role::Button)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(tr(keys::MAIN_MENU)))
        .expect("main-menu trigger button");
    assert_eq!(trigger.expanded, Some(true));
    assert!(
        open_tree
            .by_role(Role::Dialog)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::MAIN_MENU))),
        "main-menu-popover must expose Dialog role named 'Main menu'"
    );
    assert!(
        open_tree
            .by_role(Role::TextInput)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::DLG_FILTER))),
        "main-menu filter input must expose accessible label"
    );

    // Arrow navigation announces highlighted tile with position ("<Label>, 1 of <N>").
    vcx.simulate_keystrokes("down");
    frames(vcx);
    let arrow_tree = snapshot(vcx);
    let arrow_announcement = arrow_tree
        .by_author_id(LIVE_POLITE_ID)
        .and_then(|n| n.label.as_deref())
        .expect("arrow move must announce highlighted tile");
    assert!(
        arrow_announcement.contains(", 1 of "),
        "expected '<Label>, 1 of <N>' announcement, got {arrow_announcement:?}"
    );

    // Unmatched filter query shows Role::Status "No results" and announces once.
    vcx.simulate_keystrokes("z z z z z");
    frames(vcx);
    let empty_tree = snapshot(vcx);
    let no_results = tr(keys::Q_MEDIA_NO_RESULTS);
    assert!(
        empty_tree
            .by_role(Role::Status)
            .iter()
            .any(|n| n.label.as_deref() == Some(no_results)),
        "main-menu-empty must expose Role::Status 'No results'"
    );
    assert_eq!(
        empty_tree
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some(no_results)
    );

    // Typing a second unmatched character must NOT repeat-announce "No results" (\u{200B}).
    vcx.simulate_keystrokes("z");
    frames(vcx);
    let still_empty = snapshot(vcx);
    assert_eq!(
        still_empty
            .by_author_id(LIVE_POLITE_ID)
            .and_then(|n| n.label.as_deref()),
        Some(no_results),
        "staying in empty filter state must not re-announce 'No results'"
    );

    // Escape closes popover, clears expanded state, and returns focus to trigger.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    let closed_tree = snapshot(vcx);
    let closed_trigger = closed_tree
        .by_role(Role::Button)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(tr(keys::MAIN_MENU)))
        .expect("main-menu trigger after close");
    assert_eq!(closed_trigger.expanded, Some(false));
    assert_eq!(
        closed_tree.focused_node().map(|n| n.id),
        Some(closed_trigger.id),
        "focus must return to main-menu trigger on Escape"
    );
}

// ---------------------------------------------------------------------------
// G5: Pop-out ChatWindowView landmarks, F6 cycling, and KeyboardHome recovery
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn popout_chat_window_exposes_landmarks_f6_cycling_and_focus_recovery(cx: &mut TestAppContext) {
    let (app, main, mut main_vcx) = open_quill_demo(cx, "ready-chats");
    // ChatId(12) ("Demo chat B") has unread_count=0 so offline open_window_chat
    // keeps its seeded message history without resetting for a TDLib reload.
    let chat_id = ChatId(12);

    main_vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_chat_in_new_window(chat_id, window, cx)
        });
    });
    main_vcx.run_until_parked();

    let popout_handle = main_vcx
        .update(|_, cx| {
            cx.windows()
                .into_iter()
                .find(|h| h.window_id() != main.window_id())
        })
        .expect("pop-out chat window opened");
    let mut popout = VisualTestContext::from_window(popout_handle, &main_vcx);
    frames(&mut popout);

    let popout_tree = snapshot(&mut popout);
    assert!(
        popout_tree.by_role(Role::Main).iter().any(|n| n
            .label
            .as_deref()
            .is_some_and(|l| l.starts_with("Conversation"))),
        "pop-out chat window must expose Role::Main conversation landmark"
    );
    assert!(
        popout_tree
            .by_role(Role::Region)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::Q_SR_MESSAGE_COMPOSER))),
        "pop-out chat window must expose Message composer Region landmark"
    );

    // Focus composer in pop-out, press F6 -> History -> Composer.
    popout.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.in_window_scope(Some(chat_id), cx, |app, cx| {
                app.composer.update(cx, |input, cx| input.focus(window, cx));
            });
        });
    });
    frames(&mut popout);
    let popout_pane = |popout: &mut VisualTestContext| -> &'static str {
        popout.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.in_window_scope(Some(chat_id), cx, |app, cx| {
                    let composer = app.composer.read(cx).focus_handle(cx);
                    if app.message_ui.history_focus.contains_focused(window, cx) {
                        "history"
                    } else if composer.contains_focused(window, cx) {
                        "composer"
                    } else {
                        "other"
                    }
                })
                .unwrap_or("other")
            })
        })
    };
    assert_eq!(popout_pane(&mut popout), "composer");

    popout.simulate_keystrokes("f6");
    frames(&mut popout);
    assert_eq!(popout_pane(&mut popout), "history");

    popout.simulate_keystrokes("f6");
    frames(&mut popout);
    assert_eq!(popout_pane(&mut popout), "composer");

    // Move focus to history (which has no inner focusable ancestor like Input's
    // outer frame), then focus a detached handle not in the tree -> KeyboardHome's
    // places callback recovers focus back to the pop-out composer.
    popout.simulate_keystrokes("f6");
    frames(&mut popout);
    assert_eq!(popout_pane(&mut popout), "history");

    let detached = popout.update(|window, cx| {
        let handle = cx.focus_handle();
        window.focus(&handle, cx);
        handle
    });
    frames(&mut popout);
    assert!(
        !popout.update(|window, _| detached.is_focused(window)),
        "detached focus handle should be replaced by KeyboardHome"
    );
    let recovered = popout_pane(&mut popout);
    assert_eq!(
        recovered, "composer",
        "expected KeyboardHome recovery to pop-out composer, got {recovered:?}"
    );
}

// ---------------------------------------------------------------------------
// G6: Secondary windows — NotifyView, WhatsNewView, and crash_notice
// ---------------------------------------------------------------------------

#[gpui_kit::test]
fn secondary_windows_notify_whats_new_and_crash_notice_expose_roles_labels_and_live_alerts(
    cx: &mut TestAppContext,
) {
    let (app, main, mut vcx) = open_quill_demo(cx, "ready-chats");
    let vcx = &mut vcx;

    // --- 1. NotifyView (no focus steal, redaction, empty body, Escape, HideAll) ---
    let me = app.read_with(vcx, |app, _| app.notification_account(None));
    // Focus composer in main window first to verify notifications never steal focus.
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.delivery.windows.platform = NotifyPlatform::Windows;
        // 1) Visible sender with non-empty body.
        app.show_custom_notification(
            &me,
            OsNotification {
                chat_id: ChatId(101),
                message_id: None,
                topic_id: None,
                title: "Alice".into(),
                body: "Hello there".into(),
            },
            None,
            None,
            false,
            false,
            cx,
        );
        // 2) Hidden sender (redacted) with non-empty body (also triggers HideAll with 2+ popups).
        app.show_custom_notification(
            &me,
            OsNotification {
                chat_id: ChatId(102),
                message_id: None,
                topic_id: None,
                title: "Secret Sender".into(),
                body: "New message".into(),
            },
            None,
            None,
            true,
            false,
            cx,
        );
        // 3) Empty-body notification -> label must equal visible title without trailing ": ".
        app.show_custom_notification(
            &me,
            OsNotification {
                chat_id: ChatId(103),
                message_id: None,
                topic_id: None,
                title: "Bob".into(),
                body: "   ".into(),
            },
            None,
            None,
            false,
            false,
            cx,
        );
    });
    frames(vcx);

    // Main window composer still holds focus (zero focus steal).
    assert!(
        app.update_in(vcx, |app, window, cx| {
            app.composer.read(cx).focus_handle(cx).is_focused(window)
        }),
        "custom notification popups must not steal focus from the main window"
    );

    let notify_handles: Vec<AnyWindowHandle> = vcx.update(|_, cx| {
        cx.windows()
            .into_iter()
            .filter(|h| h.window_id() != main.window_id())
            .collect()
    });
    assert!(
        notify_handles.len() >= 4,
        "expected 3 notification windows + HideAll window, got {}",
        notify_handles.len()
    );

    let mut saw_visible_msg = false;
    let mut saw_redacted_msg = false;
    let mut saw_empty_body_msg = false;
    let mut saw_hide_all = false;
    let mut escape_target: Option<AnyWindowHandle> = None;

    for handle in notify_handles {
        let mut nvcx = VisualTestContext::from_window(handle, vcx);
        let tree = snapshot(&mut nvcx);
        assert!(
            tree.focused_node().is_none(),
            "notification popup window must open unfocused (focus: false)"
        );
        tree.assert_no_unnamed_interactive();

        if let Some(alert) = tree.by_role(Role::Alert).into_iter().next() {
            assert_eq!(alert.live, Some(Live::Polite));
            assert!(
                tree.by_role(Role::Button)
                    .iter()
                    .any(|b| { b.label.as_deref() == Some(tr(keys::Q_SR_DISMISS_NOTIFICATION)) }),
                "message popup must have named 'Dismiss notification' button"
            );
            match alert.label.as_deref() {
                Some("Alice: Hello there") => {
                    saw_visible_msg = true;
                    escape_target = Some(handle);
                }
                Some(label) if label == format!("{}: New message", tr(keys::Q_MISC_QUILL)) => {
                    assert_tree_contains_no_text(&tree, "Secret Sender");
                    saw_redacted_msg = true;
                }
                Some("Bob") => {
                    saw_empty_body_msg = true;
                }
                other => panic!("unexpected notify Alert label: {other:?}"),
            }
        } else if let Some(hide_btn) = tree
            .by_role(Role::Button)
            .into_iter()
            .find(|b| b.label.as_deref() == Some(tr(keys::Q_MISC_HIDE_ALL)))
        {
            assert!(
                hide_btn.actions.contains(&AccessibleAction::Focus),
                "HideAll button must be keyboard-focusable (tab_index(0))"
            );
            saw_hide_all = true;
        }
    }
    assert!(saw_visible_msg, "expected Alice message popup");
    assert!(saw_redacted_msg, "expected redacted sender popup");
    assert!(
        saw_empty_body_msg,
        "expected empty-body popup without trailing ': '"
    );
    assert!(saw_hide_all, "expected HideAll focusable button popup");

    // Pressing Escape when a message popup is focused dismisses it even with reply == None.
    let escape_handle = escape_target.expect("escape target popup");
    let before_live = app.read_with(vcx, |app, _| app.delivery.windows.live());
    assert_eq!(before_live, 3);
    {
        let mut evcx = VisualTestContext::from_window(escape_handle, vcx);
        let dismiss_node = snapshot(&mut evcx)
            .by_role(Role::Button)
            .into_iter()
            .find(|b| b.label.as_deref() == Some(tr(keys::Q_SR_DISMISS_NOTIFICATION)))
            .expect("dismiss button")
            .id;
        evcx.update(|window, cx| {
            window.simulate_a11y_action(dismiss_node, AccessibleAction::Focus, None, cx);
        });
        evcx.simulate_keystrokes("escape");
        evcx.run_until_parked();
    }
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.delivery.windows.live()),
        before_live - 1,
        "Escape must dismiss focused NotifyView even when reply == None"
    );

    // Clear remaining notifications before checking What's New.
    app.update(vcx, |app, cx| {
        app.clear_custom_notifications(&me, ChatId(101), cx);
        app.clear_custom_notifications(&me, ChatId(102), cx);
        app.clear_custom_notifications(&me, ChatId(103), cx);
    });
    frames(vcx);

    // --- 2. WhatsNewView (Loading Status+busy, Failed Alert+Assertive, Loaded Main/H1/H2/GitHub) ---
    app.update(vcx, |app, cx| {
        app.preferences.whats_new.notes = crate::ui::whats_new::Notes::Idle;
        app.open_whats_new(cx);
    });
    frames(vcx);
    let wn_handle = app
        .read_with(vcx, |app, _| app.whats_new_window())
        .expect("What's New window opened");
    let mut wn = VisualTestContext::from_window(wn_handle, vcx);
    frames(&mut wn);

    // Loading state: Role::Status + busy + Live::Polite.
    let loading_tree = snapshot(&mut wn);
    let loading = loading_tree
        .by_role(Role::Status)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(tr(keys::Q_WHATS_NEW_LOADING)))
        .expect("loading Status node in WhatsNewView");
    assert!(loading.busy);
    assert_eq!(loading.live, Some(Live::Polite));

    // Failed state: Role::Alert + Live::Assertive.
    app.update(vcx, |app, cx| {
        app.preferences.whats_new.notes = crate::ui::whats_new::Notes::Failed;
        cx.notify();
    });
    frames(&mut wn);
    let failed_tree = snapshot(&mut wn);
    let failed = failed_tree
        .by_role(Role::Alert)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(tr(keys::Q_WHATS_NEW_FAILED)))
        .expect("failed Alert node in WhatsNewView");
    assert_eq!(failed.live, Some(Live::Assertive));

    // Loaded state: Role::Main, H1 "What's new", H2 per release, distinct GitHub buttons.
    app.update(vcx, |app, cx| {
        app.demo_release_notes();
        cx.notify();
    });
    frames(&mut wn);
    let loaded_tree = snapshot(&mut wn);
    assert!(
        loaded_tree
            .by_role(Role::Main)
            .iter()
            .any(|n| n.label.as_deref() == Some(tr(keys::Q_WHATS_NEW_TITLE))),
        "WhatsNewView must expose Role::Main"
    );
    assert!(
        loaded_tree
            .by_role(Role::Heading)
            .iter()
            .any(|n| n.level == Some(1) && n.label.as_deref() == Some(tr(keys::Q_WHATS_NEW_TITLE))),
        "WhatsNewView must expose H1 'What's new'"
    );
    let h2s: Vec<_> = loaded_tree
        .by_role(Role::Heading)
        .into_iter()
        .filter(|n| n.level == Some(2))
        .collect();
    assert!(
        h2s.len() >= 3,
        "expected H2 per release in demo_release_notes, found {}",
        h2s.len()
    );
    for version in ["2099.1.1", quill::version::APP, "2026.1018.3075"] {
        let expected_gh = tr_with(keys::Q_SR_VIEW_RELEASE_ON_GITHUB, &[("version", version)]);
        assert!(
            loaded_tree
                .by_role(Role::Link)
                .iter()
                .any(|b| b.label.as_deref() == Some(expected_gh.as_str())),
            "expected version-specific GitHub link {expected_gh:?}"
        );
    }

    // --- 3. crash_notice Notification (Role::Alert, title+message label, Live::Assertive, Show log) ---
    let crash = PendingCrash {
        unix_secs: 3_000,
        path: PathBuf::from("/tmp/quill-crash-test.log"),
        disk_full: false,
    };
    vcx.update(|window, cx| {
        window.push_notification(crate::ui::crash_notice::notice(&crash), cx);
    });
    frames(vcx);
    let crash_tree = snapshot(vcx);
    let expected_crash_label = format!(
        "{}: {}",
        tr(keys::Q_MISC_QUILL_CLOSED_UNEXPECTEDLY_LAST_TIME),
        tr(keys::Q_MISC_A_CRASH_REPORT_WAS_SAVED),
    );
    let crash_alert = crash_tree
        .by_role(Role::Alert)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(expected_crash_label.as_str()))
        .expect("crash_notice Role::Alert with title+message aria_label");
    assert_eq!(crash_alert.live, Some(Live::Assertive));
    assert!(
        crash_tree
            .by_role(Role::Button)
            .iter()
            .any(|b| b.label.as_deref() == Some(tr(keys::Q_MISC_SHOW_LOG))),
        "crash_notice must expose reachable 'Show log' button"
    );
}
