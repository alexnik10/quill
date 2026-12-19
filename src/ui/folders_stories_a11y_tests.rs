//! Headless GPUI behavioral tests for M4 (`chat-list-a11y-folders-stories`):
//! horizontal `folder-tabs` labels/TabList/more/overflow scroll/context menu,
//! vertical `folder-rail` `gpui_base::Tabs` single tab-stop/vertical scroll/
//! labels/context menu, `story-compact` keyboard expand & `Escape` round-trip
//! (plus mouse-click animation invariance), `#story-tray` horizontal nav/
//! pre-render scroll/replay safety/AccessKit actions/`Shift+F10` menu, and
//! scroll-collapse focus transfer to `focus_chat_list`.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::app::{ChatListFilter, QuillApp};
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chat_ui_state::A11yFocus;
use crate::ui::folder_extras::FolderTabTarget;
use crate::ui::frame_clock::take_slice_renders;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{HasPopup, Role};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AccessibleAction, AppContext, Entity, Modifiers,
    MouseButton, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, point,
    px, size,
};
use quill::folder_icons::{FolderTabsMode, FolderTabsView};
use quill::ids::{ChatId, RequestId};
use quill::telegram::OwnedEnvelope;
use quill::telegram::envelope::parse_envelope;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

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

/// Step the deterministic test clock so `TabReveal`'s spring finishes moving.
fn settle_spring(vcx: &mut VisualTestContext) {
    for _ in 0..40 {
        vcx.executor().advance_clock(Duration::from_millis(16));
        vcx.update(|window, cx| window.render_frame(cx));
    }
    vcx.run_until_parked();
}

/// Dispatch key-down followed by key-up so GPUI `Div::on_click` keyboard
/// activation (`Enter` / `Space` on `BaseTab` and `story-compact`) runs the
/// real OS key sequence (`context_menu_focus_tests.rs`).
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

fn apply_json(session: &mut quill::state::Session, seq: &AtomicU64, json: &str) {
    let n = seq.fetch_add(1, Ordering::Relaxed) + 1;
    let envelope = parse_envelope(json).expect("valid test TDLib JSON");
    session.apply(OwnedEnvelope {
        seq: n,
        client_id: None,
        envelope,
    });
}

fn seed_folders_and_badges(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, count: usize) {
    let seq = AtomicU64::new(71_000);
    app.update_in(vcx, |app, _, cx| {
        app.chat_prefs.show_newsfeed = true;
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            session.settings.badge_prefs.include_muted_folders = true;
            let entries: Vec<String> = (1..=count)
                .map(|i| {
                    let name = match i {
                        1 => "Work".to_string(),
                        2 => "News".to_string(),
                        n => format!("Folder {n}"),
                    };
                    format!(
                        r#"{{"@type":"chatFolderInfo","id":{i},"name":{{"@type":"chatFolderName","text":{{"@type":"formattedText","text":"{name}","entities":[]}},"animate_custom_emoji":true}},"icon":{{"@type":"chatFolderIcon","name":"Custom"}},"color_id":-1,"is_shareable":false,"has_my_invite_links":false}}"#
                    )
                })
                .collect();
            let json = format!(
                r#"{{"@type":"updateChatFolders","chat_folders":[{}],"main_chat_list_position":0,"are_tags_enabled":false}}"#,
                entries.join(",")
            );
            apply_json(session, &seq, &json);
            // Folder 1 ("Work"): 3 unmuted unread chats -> "Work, 3 unread chats".
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateUnreadChatCount","chat_list":{"@type":"chatListFolder","chat_folder_id":1},"marked_as_unread_count":0,"marked_as_unread_unmuted_count":0,"total_count":5,"unread_count":3,"unread_unmuted_count":3}"#,
            );
            // Folder 2 ("News"): 2 unread chats, all muted -> "News, 2 unread chats, Muted".
            apply_json(
                session,
                &seq,
                r#"{"@type":"updateUnreadChatCount","chat_list":{"@type":"chatListFolder","chat_folder_id":2},"marked_as_unread_count":0,"marked_as_unread_unmuted_count":0,"total_count":4,"unread_count":2,"unread_unmuted_count":0}"#,
            );
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
}

fn seed_stories(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    posters: &[(i64, i32, i32, bool, bool)],
) {
    let seq = AtomicU64::new(72_000);
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            if session.my_user_id.is_none() {
                session.my_user_id = Some(1);
            }
            crate::ui::demo::add_stress_chats(session, 30);
            for (ix, &(chat_id, max_read, story_count, close_friends, live)) in
                posters.iter().enumerate()
            {
                if !session.chats.contains_key(&chat_id) && Some(chat_id) != session.my_user_id {
                    apply_json(
                        session,
                        &seq,
                        &format!(
                            r#"{{"@type":"updateNewChat","chat":{{"id":{chat_id},"title":"Poster {chat_id}","type":{{"@type":"chatTypePrivate","user_id":{chat_id}}},"unread_count":0,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"{}","is_pinned":false}}]}}}}"#,
                            500 + ix
                        ),
                    );
                }
                let stories: Vec<String> = (1..=story_count)
                    .map(|sid| {
                        format!(
                            r#"{{"@type":"storyInfo","story_id":{sid},"date":1790000000,"is_for_close_friends":{close_friends},"is_live":{live}}}"#
                        )
                    })
                    .collect();
                let order = 1000usize.saturating_sub(ix);
                apply_json(
                    session,
                    &seq,
                    &format!(
                        r#"{{"@type":"updateChatActiveStories","active_stories":{{"@type":"chatActiveStories","chat_id":{chat_id},"list":{{"@type":"storyListMain"}},"order":"{order}","can_be_archived":false,"max_read_story_id":{max_read},"stories":[{}]}}}}"#,
                        stories.join(",")
                    ),
                );
                // Seed the first story payload so opening the viewer resolves immediately.
                apply_json(
                    session,
                    &seq,
                    &format!(
                        r#"{{"@type":"updateStory","story":{{"@type":"story","id":1,"poster_chat_id":{chat_id},"date":1790000000,"is_being_posted":false,"is_being_edited":false,"is_edited":false,"is_posted_to_chat_page":false,"is_visible_only_for_self":false,"can_be_added_to_album":false,"can_be_deleted":false,"can_be_edited":false,"can_be_forwarded":false,"can_be_replied":false,"can_toggle_is_posted_to_chat_page":false,"can_get_statistics":false,"can_get_interactions":false,"has_expired_viewers":false,"content":{{"@type":"storyContentUnsupported"}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}}}"#
                    ),
                );
            }
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
}

fn find_node(
    tree: &A11yTreeSnapshot,
    predicate: impl Fn(&A11yNodeSnapshot) -> bool,
) -> Option<&A11yNodeSnapshot> {
    tree.nodes.iter().find(|n| predicate(n))
}

#[gpui_kit::test]
fn folder_tabs_a11y_labels_overflow_scroll_and_context_menu(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-folder-tabs");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    seed_folders_and_badges(&app, vcx, 10);

    // Verify TabList, PART_FOLDERS, folder-tabs-more, and unread/muted labels
    // across Text, Icons, and TextAndIcons modes.
    for mode in [
        FolderTabsMode::TextOnly,
        FolderTabsMode::IconsOnly,
        FolderTabsMode::TextAndIcons,
    ] {
        app.update_in(vcx, |app, _, cx| {
            app.appearance.folder_tabs_view = FolderTabsView::Top;
            app.appearance.folder_tabs_mode = mode;
            app.notify_sidebar(cx);
            cx.notify();
        });
        frames(vcx);
        let tree = draw_a11y_tree(vcx);

        let group = find_node(&tree, |n| {
            n.tag.as_deref() == Some(quill::agent::ui_driver::redact::PART_FOLDERS)
        })
        .expect("PART_FOLDERS group");
        assert_eq!(group.role, Role::Group);

        let tablist = find_node(&tree, |n| {
            n.role == Role::TabList && n.label.as_deref() == Some("Chat folders")
        })
        .expect("Chat folders TabList");

        let tab_labels: Vec<&str> = tree
            .nodes
            .iter()
            .filter(|n| n.role == Role::Tab && tablist.children.contains(&n.id))
            .filter_map(|n| n.label.as_deref())
            .collect();
        assert!(
            tab_labels.iter().any(|l| l.starts_with("All")),
            "mode={mode:?}, tabs={tab_labels:?}"
        );
        assert!(
            tab_labels.contains(&"Newsfeed"),
            "mode={mode:?}, tabs={tab_labels:?}"
        );
        assert!(
            tab_labels.contains(&"Work, 3 unread chats"),
            "mode={mode:?}, tabs={tab_labels:?}"
        );
        assert!(
            tab_labels.contains(&"News, 2 unread chats, Muted"),
            "mode={mode:?}, tabs={tab_labels:?}"
        );
        assert!(
            tab_labels.contains(&"Unread") && tab_labels.contains(&"Archived"),
            "mode={mode:?}, tabs={tab_labels:?}"
        );

        let more = find_node(&tree, |n| {
            n.role == Role::Button && n.label.as_deref() == Some("All folders")
        })
        .expect("folder-tabs-more button");
        assert_eq!(more.description, None, "matching tooltip must not echo");
        assert_eq!(more.has_popup, Some(HasPopup::Menu));
    }

    // Focus the selected folder tab ("All") via AccessKit Focus and test
    // overflow scroll (`End` / `Home`) + `Shift+F10` / `Cmd/Ctrl+\` context menu.
    let tree = draw_a11y_tree(vcx);
    let tablist = find_node(&tree, |n| {
        n.role == Role::TabList && n.label.as_deref() == Some("Chat folders")
    })
    .expect("tablist");
    let all_tab = tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::Tab
                && tablist.children.contains(&n.id)
                && n.label.as_deref().is_some_and(|l| l.starts_with("All"))
        })
        .expect("All tab")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(all_tab, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);

    // Move to the last tab ("Archived") via `End`: strip scrolls horizontally
    // while active folder selection remains on "All" until Enter.
    vcx.simulate_keystrokes("end");
    settle_spring(vcx);
    let scrolled_x = app.read_with(vcx, |app, _| f32::from(app.folders.tabs_scroll.offset().x));
    assert!(
        scrolled_x < -1.,
        "End must scroll overflowing horizontal folder-tabs (offset.x = {scrolled_x})"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.filter()),
        crate::ui::app::ChatListFilter::All,
        "roving arrow/End focus must not activate tab before Enter"
    );

    // `Shift+F10` and `Cmd/Ctrl+\` on focused "Archived" (`menu_target == None`)
    // must be graceful no-ops and NEVER open the open chat's header menu.
    for chord in ["shift-f10", CHAT_MENU_CHORD] {
        vcx.simulate_keystrokes(chord);
        frames(vcx);
        assert!(
            app.read_with(vcx, |app, _| !app.context_menu_open()),
            "{chord} on Archived tab must not open folder menu or chat menu"
        );
    }

    // `Home` returns to "All" (`offset.x` scrolls back toward 0), then `Right`
    // focuses "Newsfeed" and `Right` focuses "Work" (Folder(1)).
    vcx.simulate_keystrokes("home");
    settle_spring(vcx);
    let back_x = app.read_with(vcx, |app, _| f32::from(app.folders.tabs_scroll.offset().x));
    assert!(
        back_x > scrolled_x,
        "Home must scroll back toward start ({back_x} vs {scrolled_x})"
    );

    vcx.simulate_keystrokes("right");
    frames(vcx);
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .message_ui
            .menu
            .folder_tab()
            .map(|m| m.target)),
        Some(FolderTabTarget::Newsfeed),
        "Shift+F10 on focused Newsfeed tab opens FolderTabTarget::Newsfeed menu"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.message_ui.menu.folder_tab().is_none()));

    // Move right to "Work" (Folder(1)) and open via `Cmd/Ctrl+\`; verify anchor
    // lies near the strip viewport and `Escape` restores focus to the Work tab.
    vcx.simulate_keystrokes("right");
    frames(vcx);
    vcx.simulate_keystrokes(CHAT_MENU_CHORD);
    frames(vcx);
    let menu = app
        .read_with(vcx, |app, _| app.message_ui.menu.folder_tab())
        .expect("FolderTabMenu opened via Cmd/Ctrl+\\");
    assert_eq!(menu.target, FolderTabTarget::Folder(1));
    let strip_bounds = app.read_with(vcx, |app, _| app.folders.tabs_scroll.bounds());
    assert!(
        menu.position.x >= strip_bounds.left() && menu.position.x <= strip_bounds.right(),
        "menu anchor {:?} should lie inside strip viewport {:?}",
        menu.position,
        strip_bounds
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    // Focus returned to Work tab: pressing Enter now activates Folder(1).
    press_key(vcx, "enter");
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(1)
    );
}

#[gpui_kit::test]
fn folder_rail_vertical_tabs_scroll_labels_and_context_menu(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-folder-rail");
    // Short window so 12+ vertical rail items genuinely overflow.
    let (app, mut vcx) = open_demo(cx, 1100., 360.);
    let vcx = &mut vcx;
    seed_folders_and_badges(&app, vcx, 12);

    app.update_in(vcx, |app, _, cx| {
        app.appearance.folder_tabs_view = FolderTabsView::Left;
        app.appearance.folder_tabs_mode = FolderTabsMode::TextAndIcons;
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let tree = draw_a11y_tree(vcx);
    let tablist = find_node(&tree, |n| {
        n.role == Role::TabList && n.label.as_deref() == Some("Chat folders")
    })
    .expect("vertical Chat folders TabList");
    assert_eq!(
        tablist.tag.as_deref(),
        Some(quill::agent::ui_driver::redact::PART_FOLDERS)
    );
    let slot_count = app.read_with(vcx, |app, _| app.folder_slots().len());
    assert_eq!(tablist.size_of_set, Some(slot_count));

    // `folder-manage` MUST be strictly outside the vertical TabList.
    let manage = find_node(&tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Manage chat folders")
    })
    .expect("folder-manage button");
    assert!(
        !tablist.children.contains(&manage.id),
        "folder-manage must sit outside Role::TabList"
    );

    let tab_labels: Vec<&str> = tree
        .nodes
        .iter()
        .filter(|n| n.role == Role::Tab && tablist.children.contains(&n.id))
        .filter_map(|n| n.label.as_deref())
        .collect();
    assert!(tab_labels.contains(&"Work, 3 unread chats"));
    assert!(tab_labels.contains(&"News, 2 unread chats, Muted"));
    assert!(tab_labels.contains(&"Newsfeed"));
    assert!(tab_labels.contains(&"Archived"));

    // Focus the selected rail tab ("All"), then verify single tab-stop:
    // one `Tab` moves directly to `folder-manage` (skipping the other 15 rail tabs).
    let all_tab_id = tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::Tab
                && tablist.children.contains(&n.id)
                && n.label.as_deref().is_some_and(|l| l.starts_with("All"))
        })
        .expect("All rail tab")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(all_tab_id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    vcx.simulate_keystrokes("tab");
    frames(vcx);
    let after_tab = draw_a11y_tree(vcx);
    assert_eq!(
        after_tab.focus,
        Some(manage.id),
        "Tab from vertical folder-rail must leave the TabList in one step to folder-manage"
    );

    // `Shift+Tab` returns to the vertical rail, then `End` scrolls the overflowing
    // rail down to "Archived" without changing the active filter.
    vcx.simulate_keystrokes("shift-tab");
    frames(vcx);
    vcx.simulate_keystrokes("end");
    frames(vcx);
    let scrolled_y = app.read_with(vcx, |app, _| f32::from(app.folders.rail_scroll.offset().y));
    assert!(
        scrolled_y < -1.,
        "End must scroll overflowing vertical folder-rail (offset.y = {scrolled_y})"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.filter()),
        crate::ui::app::ChatListFilter::All
    );

    // `Cmd/Ctrl+\` on focused "Archived" rail tab is a graceful no-op.
    vcx.simulate_keystrokes(CHAT_MENU_CHORD);
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "Cmd/Ctrl+\\ on Archived rail tab must not open folder or chat menu"
    );

    // `Home` scrolls back to top, `Down` -> Newsfeed, `Down` -> Work (Folder(1)).
    vcx.simulate_keystrokes("home");
    frames(vcx);
    let top_y = app.read_with(vcx, |app, _| f32::from(app.folders.rail_scroll.offset().y));
    assert!(top_y > scrolled_y, "Home must scroll vertical rail back up");

    // Regression: active message multi-selection in the open chat must NOT
    // steal `Up`/`Down` from vertical `folder-rail`.
    let selected_msg = app.update_in(vcx, |app, _, cx| {
        let chat_id = app.open_chat_id().expect("open chat in ready-chats");
        let ids = app.loaded_selectable_ids(chat_id);
        assert!(
            ids.len() >= 2,
            "ready-chats open chat must have selectable messages"
        );
        let first = ids[0];
        app.toggle_select_group(chat_id, vec![first], cx);
        app.chat_ui.focus = A11yFocus::Row(first);
        assert!(app.selecting_in(chat_id));
        cx.notify();
        first
    });
    frames(vcx);

    vcx.simulate_keystrokes("down down up down");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_ui.focus.row()),
        Some(selected_msg),
        "Up/Down in vertical folder-rail must not move chat message selection focus"
    );
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .message_ui
            .menu
            .folder_tab()
            .map(|m| m.target)),
        Some(FolderTabTarget::Folder(1)),
        "Shift+F10 on focused Work rail tab opens Folder(1) menu"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    press_key(vcx, "enter");
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(1),
        "Escape restores focus to Work rail tab so Enter selects Folder(1)"
    );
}

#[gpui_kit::test]
fn story_compact_keyboard_expand_escape_round_trip_and_mouse_invariance(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-story-compact");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    // 12 posters: 2 unseen + 10 seen -> overflows `#story-tray` so `End` ->
    // `Escape` -> `Enter` exercises Frame-0 reveal of an off-screen tile.
    let posters: Vec<(i64, i32, i32, bool, bool)> = (0..12)
        .map(|i| {
            let chat_id = 11 + i as i64;
            let max_read = if i < 2 { 0 } else { 1 };
            let count = if i == 1 { 2 } else { 1 };
            (chat_id, max_read, count, i == 1, i == 2)
        })
        .collect();
    seed_stories(&app, vcx, &posters);

    let tree = draw_a11y_tree(vcx);
    let compact = find_node(&tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Stories, 12, 2 unseen")
    })
    .expect("story-compact button with total & unseen counts");
    assert_eq!(
        compact.expanded, None,
        "story-compact must not set aria_expanded"
    );

    // Focus `story-compact` and activate with `Enter`: expands in place at
    // scroll_top == 0 and focuses `#story-tray`.
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.stories.strip.story_compact_focus, cx);
    });
    frames(vcx);
    press_key(vcx, "enter");
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.revealing()));
    assert_eq!(app.read_with(vcx, |app, _| app.chat_list_scroll_top()), 0.);
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));

    // Regression (`End` -> `Escape` -> `Enter`): remembered off-screen tile
    // must be revealed immediately on Frame 0 (before deferred focus-in runs).
    vcx.simulate_keystrokes("end");
    frames(vcx);
    let last_tile = app.read_with(vcx, |app, _| app.stories.strip.active_tile);
    assert_eq!(last_tile, Some(22));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .story_compact_focus
            .is_focused(window)
    }));
    // Even if scroll was at 0 before reopening, Frame 0 reveals the active tile.
    app.update(vcx, |app, _| app.stories.strip.scroll = 0.);
    vcx.simulate_keystrokes("enter");
    vcx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse_with_os("enter", crate::ui::host_os::HOST_OS)
            .expect("valid key"),
    });
    let frame0_tree = vcx.update(|window, cx| {
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
        window.a11y_tree_snapshot().expect("frame0 snapshot")
    });
    assert!(
        app.read_with(vcx, |app, _| app.stories.strip.scroll) > 1.,
        "re-opening remembered off-screen tile must reveal it on Frame 0"
    );
    let frame0_active = frame0_tree
        .active_descendant
        .and_then(|id| find_node(&frame0_tree, |n| n.id == id))
        .and_then(|n| n.label.as_deref());
    assert_eq!(frame0_active, Some("Story from Poster 22"));
    frames(vcx);

    // `Escape` collapses `#story-tray` and returns focus to `story-compact`;
    // `Space` also expands in place and focuses `#story-tray` (not swallowed
    // by global ViewerQuickLook).
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    press_key(vcx, "space");
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));

    // Collapse back and verify mouse click with normal motion preserves the
    // 200ms slide reveal (Principle 6) AND settling through the full slide
    // transfers focus cleanly without stranding on unroled `focus_sidebar`.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    let compact_bounds = vcx
        .update(|window, cx| {
            let tree = {
                window.set_a11y_forced(true);
                window.draw(cx).clear(cx);
                window.a11y_tree_snapshot().expect("snapshot")
            };
            find_node(&tree, |n| {
                n.role == Role::Button && n.label.as_deref() == Some("Stories, 12, 2 unseen")
            })
            .expect("story-compact")
            .bounds
        })
        .expect("story-compact bounds");
    vcx.simulate_click(compact_bounds.center(), Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(
        app.read_with(vcx, |app, _| app.stories.strip.pull.revealing()),
        "mouse click with normal motion preserves animated slide reveal"
    );
    settle_spring(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.revealing()));
    assert!(
        vcx.update(|window, cx| {
            let app = app.read(cx);
            app.stories.strip.focus_story_tray.is_focused(window)
                && !app.focus_sidebar.is_focused(window)
        }),
        "settling mouse-click expand must transfer story_compact_focus to focus_story_tray (not strand on focus_sidebar)"
    );
    let settled_tree = draw_a11y_tree(vcx);
    assert!(
        settled_tree.focus.is_some(),
        "settled mouse-click expand must keep a roled AccessKit focus node"
    );

    // Regression: switching to Archived while `story_compact_focus` is focused
    // unmounts `story-compact` and transfers focus to `focus_chat_list`.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .story_compact_focus
            .is_focused(window)
    }));
    app.update_in(vcx, |app, _, cx| {
        app.chat_list.show_view(ChatListFilter::Archived, None);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    assert!(
        vcx.update(|window, cx| {
            let app = app.read(cx);
            app.chat_list.focus_chat_list.is_focused(window)
                && !app.stories.strip.story_compact_focus.is_focused(window)
                && !app.focus_sidebar.is_focused(window)
        }),
        "unmounting focused story-compact on Archived view must move focus to focus_chat_list"
    );
}

#[gpui_kit::test]
fn story_tray_nav_prerender_scroll_replay_actions_menu_and_scroll_collapse(
    cx: &mut TestAppContext,
) {
    let _prefs = own_appearance_prefs("quill-m4-story-tray");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    // 12 peer posters -> 13 tiles including "My Story", overflowing `#story-tray`.
    let posters: Vec<(i64, i32, i32, bool, bool)> = (0..12)
        .map(|i| {
            let chat_id = 301 + i as i64;
            let unread_stories = if i == 0 { 2 } else { 1 };
            let close_friends = i == 0;
            let live = i == 1;
            (chat_id, 0, unread_stories, close_friends, live)
        })
        .collect();
    seed_stories(&app, vcx, &posters);

    // Expand via keyboard from `story-compact`.
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.stories.strip.story_compact_focus, cx);
    });
    frames(vcx);
    press_key(vcx, "enter");

    let tree = draw_a11y_tree(vcx);
    let tray = find_node(&tree, |n| {
        n.role == Role::ListBox && n.label.as_deref() == Some("Stories")
    })
    .expect("horizontal Stories ListBox");
    let total_tiles = app.read_with(vcx, |app, _| app.stories.strip.tiles.len());
    assert_eq!(total_tiles, 13);
    assert_eq!(tray.size_of_set, Some(total_tiles));
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));

    // Verify no nested Role::Button overlay inside ListBoxOption tiles.
    let tray_options: Vec<&A11yNodeSnapshot> = tree
        .nodes
        .iter()
        .filter(|n| n.role == Role::ListBoxOption && tray.children.contains(&n.id))
        .collect();
    assert!(!tray_options.is_empty());
    for opt in &tray_options {
        assert!(
            !tree
                .nodes
                .iter()
                .any(|n| opt.children.contains(&n.id) && n.role == Role::Button),
            "mouse-only story overlays must not expose nested Role::Button inside ListBoxOption"
        );
    }
    assert_eq!(
        tray_options.first().and_then(|n| n.label.as_deref()),
        Some("My Story, add story")
    );
    assert_eq!(
        tray_options.first().and_then(|n| n.position_in_set),
        Some(0),
        "1-based aria_position_in_set(1) maps to 0-based AccessKit position_in_set(0)"
    );
    assert_eq!(
        tree.active_descendant,
        tray_options.first().map(|n| n.id),
        "first tile is active_descendant when tray receives focus"
    );

    // Verify tile labels carry unseen count, Close friends, Live story, and upload status.
    assert!(
        tray_options
            .iter()
            .any(|n| n.label.as_deref() == Some("Story from Poster 301, 2 unseen, Close friends"))
    );
    assert!(
        tray_options
            .iter()
            .any(|n| n.label.as_deref() == Some("Story from Poster 302, unseen, Live story"))
    );

    // Seed an active upload (`Uploading`) on own tile, verify `"uploading"`
    // surfaces in the live AccessKit tree, then transition to `Failed` and
    // verify `"Failed"` surfaces as well.
    let my_id = app.read_with(vcx, |app, _| app.stories.strip.tiles[0].chat_id);
    let upload_id = app.update_in(vcx, |app, _, cx| {
        let id = app.demo_session.as_mut().map(|session| {
            let id =
                session
                    .stories
                    .uploads
                    .begin(ChatId(my_id), serde_json::json!({}), RequestId(99));
            session.stories.uploads.made(RequestId(99), 5001);
            id
        });
        app.notify_sidebar(cx);
        cx.notify();
        id.expect("upload id")
    });
    frames(vcx);
    let uploading_tree = draw_a11y_tree(vcx);
    assert!(
        uploading_tree.nodes.iter().any(|n| {
            n.role == Role::ListBoxOption
                && n.label.as_deref() == Some("My Story, add story, uploading")
        }),
        "active upload should surface in own tile label"
    );
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session
                .stories
                .uploads
                .lost(upload_id, "network error".to_string());
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    let failed_tree = draw_a11y_tree(vcx);
    assert!(
        failed_tree.nodes.iter().any(|n| {
            n.role == Role::ListBoxOption
                && n.label.as_deref() == Some("My Story, add story, Failed")
        }),
        "failed upload should surface in own tile label"
    );
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.stories.uploads.remove(upload_id);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    // `End` jumps to the last off-screen tile: pre-render scroll MUST shift
    // `stories.strip.scroll > 0` so the last tile renders and claims `active_descendant`.
    vcx.simulate_keystrokes("end");
    frames(vcx);
    let end_scroll = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        end_scroll > 1.,
        "End must pre-render scroll off-screen last tile into view (scroll={end_scroll})"
    );
    let end_tree = draw_a11y_tree(vcx);
    let active_id = end_tree
        .active_descendant
        .expect("off-screen last tile must be rendered and claim active_descendant");
    let active_node = find_node(&end_tree, |n| n.id == active_id).expect("active tile node");
    assert_eq!(active_node.position_in_set, Some(total_tiles - 1));
    assert_eq!(
        active_node.label.as_deref(),
        Some("Story from Poster 312, unseen")
    );

    // `Shift+F10` opens `story_menu` for active tile (312), and `Escape` dismisses
    // the menu and restores focus to `focus_story_tray` without collapsing the tray.
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.global.story_menu.map(|m| m.0)),
        Some(312),
        "Shift+F10 opens story_menu for active tile"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_list.global.story_menu.is_none()));
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));

    // `Home` scrolls back to tile 0. Verify Principle 6 horizontal mouse wheel
    // scrolling AND AccessKit `ScrollIntoView` on a non-active tile persist
    // across frames while `focus_story_tray` holds focus (never snapping back).
    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(app.read_with(vcx, |app, _| app.stories.strip.scroll), 0.);
    let tray_center = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get().center());
    for (phase, dx) in [
        (TouchPhase::Started, 0.),
        (TouchPhase::Moved, -140.),
        (TouchPhase::Ended, 0.),
    ] {
        vcx.simulate_event(ScrollEvent {
            position: tray_center,
            delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
            modifiers: Modifiers::default(),
            touch_phase: phase,
            source: gpui_kit::ScrollSource::Pointer,
        });
    }
    frames(vcx);
    let wheel_scroll = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        wheel_scroll > 1.,
        "horizontal wheel scroll over focused #story-tray must persist across frames (scroll={wheel_scroll})"
    );
    // Subsequent arrow key (`Right`) moves to Poster 301 and reveals it back into view.
    vcx.simulate_keystrokes("right");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.stories.strip.active_tile),
        Some(301)
    );
    let right_tree = draw_a11y_tree(vcx);
    assert!(
        right_tree.active_descendant.is_some(),
        "arrow key after horizontal wheel scroll must reveal the active tile"
    );

    // `Home` returns to tile 0 (`scroll == 0`), then `AccessibleAction::ScrollIntoView`
    // on the partially clipped right-edge non-active tile scrolls and stays scrolled.
    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(app.read_with(vcx, |app, _| app.stories.strip.scroll), 0.);
    let home_tree = draw_a11y_tree(vcx);
    let home_tray = find_node(&home_tree, |n| {
        n.role == Role::ListBox && n.label.as_deref() == Some("Stories")
    })
    .expect("Stories ListBox at home");
    let edge_tile = home_tree
        .nodes
        .iter()
        .filter(|n| n.role == Role::ListBoxOption && home_tray.children.contains(&n.id))
        .max_by_key(|n| n.position_in_set.unwrap_or(0))
        .expect("right-edge rendered story tile")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(edge_tile, AccessibleAction::ScrollIntoView, None, cx);
    });
    frames(vcx);
    let siv_scroll = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        siv_scroll > 1.,
        "AccessKit ScrollIntoView on a non-active tile must stay scrolled while focused (scroll={siv_scroll})"
    );
    // Reset to Home + Right (Poster 301) so tile 301 is rendered for later assertions.
    vcx.simulate_keystrokes("home right");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.stories.strip.active_tile),
        Some(301)
    );

    // True cached-sidebar replay safety: draw tree while `#story-tray` holds
    // `active_descendant`, then blur to composer WITHOUT calling `cx.notify()`
    // (relying purely on `on_focus_out` -> `notify_sidebar(cx)`), and redraw
    // ONLY the conversation slice so `AppSlice::Sidebar` replays from cache
    // and must NOT resurrect a stale `active_descendant`.
    assert!(
        draw_a11y_tree(vcx).active_descendant.is_some(),
        "focused #story-tray must hold active_descendant before blur"
    );
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
    frames(vcx);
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
    assert!(renders.contains_key("conversation"), "{renders:?}");
    assert!(
        !renders.contains_key("sidebar"),
        "sidebar must replay from cache during conversation-only draw: {renders:?}"
    );
    let composer_tree = vcx.update(|window, _| {
        window
            .a11y_tree_snapshot()
            .expect("cached-sidebar replay snapshot")
    });
    assert_eq!(
        composer_tree.active_descendant, None,
        "blurring #story-tray must clear active_descendant across cached sidebar replay"
    );

    // AccessKit `Action::Focus` on a story tile focuses `#story-tray` and updates
    // `active_tile` (from `composer_tree`, while `#story-tray` is expanded at top).
    let tile_301 = find_node(&composer_tree, |n| {
        n.role == Role::ListBoxOption
            && n.label.as_deref() == Some("Story from Poster 301, 2 unseen, Close friends")
    })
    .expect("Poster 301 tile")
    .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(tile_301, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));
    assert_eq!(
        app.read_with(vcx, |app, _| app.stories.strip.active_tile),
        Some(301)
    );

    // Double-claim safety: move focus from `#story-tray` to ancestor `#chat-rows`
    // while `#story-tray` remains expanded, and verify `#chat-rows` claims
    // `active_descendant` without double-claim panic.
    app.update_in(vcx, |app, window, cx| {
        app.focus_chat_list(window, cx);
    });
    frames(vcx);
    vcx.simulate_keystrokes("down");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()),
        "#story-tray must remain expanded during double-claim check"
    );
    let chat_list_tree = draw_a11y_tree(vcx);
    assert!(
        chat_list_tree.active_descendant.is_some(),
        "focusing #chat-rows while #story-tray is expanded must not double-claim or panic"
    );

    // Return focus to `#story-tray` and verify scroll-collapse focus transfer:
    // scrolling `#chat-rows` past `FULL_HEIGHT` while `focus_story_tray` holds
    // focus collapses the strip AND transfers focus synchronously to `focus_chat_list`.
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.stories.strip.focus_story_tray, cx);
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));

    app.update_in(vcx, |app, _, cx| {
        let mut offset = app.chat_list.scroll.offset();
        offset.y = px(-140.);
        app.chat_list.scroll.set_offset(offset);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(
        vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "scroll-collapsing a focused #story-tray must transfer focus to focus_chat_list"
    );
    let collapsed_tree = draw_a11y_tree(vcx);
    assert!(
        !collapsed_tree
            .nodes
            .iter()
            .any(|n| { n.role == Role::ListBox && n.label.as_deref() == Some("Stories") }),
        "collapsed #story-tray must not linger in AccessKit tree"
    );

    // Re-expand and verify keyboard `Enter` (`StoryTrayOpen`) AND AccessKit
    // `Action::Click` open the story viewer.
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
    });
    frames(vcx);
    vcx.simulate_keystrokes("enter");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.stories.viewer.is_open()),
        "Enter (StoryTrayOpen) on focused #story-tray opens the story viewer"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.viewer.is_open()));

    let reopened_tree = draw_a11y_tree(vcx);
    let tile_301 = find_node(&reopened_tree, |n| {
        n.role == Role::ListBoxOption
            && n.label.as_deref() == Some("Story from Poster 301, 2 unseen, Close friends")
    })
    .expect("Poster 301 tile after reopen")
    .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(tile_301, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.stories.viewer.is_open()),
        "AccessKit Action::Click on a story tile opens the story viewer"
    );
}

#[gpui_kit::test]
fn story_tray_mouse_click_on_active_tile_still_opens_story_viewer(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-story-mouse-click");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    let posters: Vec<(i64, i32, i32, bool, bool)> = (0..12)
        .map(|i| (301 + i as i64, 0, 1, false, false))
        .collect();
    seed_stories(&app, vcx, &posters);
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
    });
    frames(vcx);
    let tile_bounds = vcx
        .update(|window, cx| {
            window.set_a11y_forced(true);
            window.draw(cx).clear(cx);
            let tree = window.a11y_tree_snapshot().expect("snapshot");
            find_node(&tree, |n| {
                n.role == Role::ListBoxOption
                    && n.label.as_deref() == Some("Story from Poster 301, unseen")
            })
            .expect("Poster 301 tile")
            .bounds
        })
        .expect("tile bounds");
    vcx.simulate_mouse_down(tile_bounds.center(), MouseButton::Left, Default::default());
    vcx.simulate_mouse_up(tile_bounds.center(), MouseButton::Left, Default::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.viewer.is_open()));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.viewer.is_open()));

    // Regression: with `#story-tray` unfocused (composer focused) and wheel-scrolled
    // so tile 0 / `active_tile` is off-screen to the left, mouse `MouseDown` (right or
    // multi-frame left) on a visible right-side tile must NOT trigger keyboard-style
    // `reveal_story_tile` scroll snap-back in `story_tray_focus_in`.
    app.update_in(vcx, |app, window, cx| {
        app.stories.strip.active_tile = app.stories.strip.tiles.first().map(|t| t.chat_id);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        !app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));

    let tray_bounds = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get());
    for (phase, dx) in [
        (TouchPhase::Started, 0.),
        (TouchPhase::Moved, -320.),
        (TouchPhase::Ended, 0.),
    ] {
        vcx.simulate_event(ScrollEvent {
            position: tray_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
            modifiers: Modifiers::default(),
            touch_phase: phase,
            source: gpui_kit::ScrollSource::Pointer,
        });
    }
    frames(vcx);
    let scrolled = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        scrolled > 1.,
        "horizontal wheel scroll over unfocused #story-tray must advance scroll (scroll={scrolled})"
    );

    let scrolled_tree = draw_a11y_tree(vcx);
    let tray_node = find_node(&scrolled_tree, |n| {
        n.role == Role::ListBox && n.label.as_deref() == Some("Stories")
    })
    .expect("Stories ListBox after wheel scroll");
    let (target_pos, target_center) = scrolled_tree
        .nodes
        .iter()
        .filter(|n| n.role == Role::ListBoxOption && tray_node.children.contains(&n.id))
        .filter_map(|n| {
            let pos = n.position_in_set?;
            let center = n.bounds?.center();
            (pos >= 4 && tray_bounds.contains(&center)).then_some((pos, center))
        })
        .max_by_key(|(pos, _)| *pos)
        .expect("visible right-side story tile after horizontal wheel scroll");
    let target_chat_id = 300 + target_pos as i64;

    // 1. Right-click opens `story_menu` for the clicked right-side tile and keeps
    //    `stories.strip.scroll > 1.` across subsequent frames (no snap back to 0.0).
    vcx.simulate_mouse_down(target_center, MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(target_center, MouseButton::Right, Modifiers::default());
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.global.story_menu.map(|m| m.0)),
        Some(target_chat_id),
        "right-clicking scrolled-to story tile must open its story_menu"
    );
    let scroll_after_right_click = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        scroll_after_right_click > 1.,
        "right-clicking unfocused scrolled #story-tray must not snap scroll back to tile 0 (scroll={scroll_after_right_click})"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_list.global.story_menu.is_none()));
    let scroll_after_escape = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        scroll_after_escape > 1.,
        "dismissing right-clicked story_menu with Escape must not snap scroll back to tile 0 (scroll={scroll_after_escape})"
    );

    // 2. Multi-frame left-click (`MouseDown` -> intermediate frames -> `MouseUp`)
    //    from unfocused `#story-tray` with off-screen `active_tile` keeps `scroll > 1.`
    //    so the tile stays mounted and `MouseUp` opens `stories.viewer`.
    app.update_in(vcx, |app, window, cx| {
        app.stories.strip.active_tile = app.stories.strip.tiles.first().map(|t| t.chat_id);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        !app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    }));
    assert!(
        app.read_with(vcx, |app, _| app.stories.strip.scroll) > 1.,
        "strip must still be scrolled before multi-frame left MouseDown"
    );
    vcx.simulate_mouse_down(target_center, MouseButton::Left, Modifiers::default());
    frames(vcx);
    let scroll_mid_click = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        scroll_mid_click > 1.,
        "multi-frame left MouseDown on scrolled-to story tile must not snap scroll back to tile 0 (scroll={scroll_mid_click})"
    );
    vcx.simulate_mouse_up(target_center, MouseButton::Left, Modifiers::default());
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.stories.viewer.is_open()),
        "multi-frame left click on scrolled-to story tile must keep tile mounted and open stories.viewer"
    );
}
