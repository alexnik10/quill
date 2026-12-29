//! Headless GPUI behavioral tests for folder tabs, vertical folder rail, and
//! stories strip accessibility:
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
use crate::ui::media_panel::PanelTab;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::accesskit::{HasPopup, Role};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    A11yNodeSnapshot, A11yTreeSnapshot, AccessibleAction, AppContext, Entity, Focusable, Modifiers,
    MouseButton, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, point,
    px, size,
};
use quill::folder_icons::{FolderTabsMode, FolderTabsView};
use quill::ids::{ChatId, RequestId};
use quill::telegram::OwnedEnvelope;
use quill::telegram::envelope::parse_envelope;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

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
            if let Some(open_id) = session.open_chat_id() {
                apply_json(
                    session,
                    &seq,
                    &format!(
                        r#"{{"@type":"updateChatPosition","chat_id":{},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"2000000","is_pinned":true}}}}"#,
                        open_id.0
                    ),
                );
            }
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

fn swipe(
    vcx: &mut VisualTestContext,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    dx: f32,
    dy: f32,
) {
    for (phase, sx, sy) in [
        (TouchPhase::Started, 0., 0.),
        (TouchPhase::Moved, dx, dy),
        (TouchPhase::Ended, 0., 0.),
    ] {
        vcx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(sx), px(sy))),
            modifiers: Modifiers::default(),
            touch_phase: phase,
            source: gpui_kit::ScrollSource::Pointer,
        });
    }
    frames(vcx);
}

fn tray_focused(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    vcx.update(|window, cx| {
        app.read(cx)
            .stories
            .strip
            .focus_story_tray
            .is_focused(window)
    })
}

#[gpui_kit::test]
fn folder_tabs_a11y_labels_overflow_scroll_and_context_menu(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-folder-tabs");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    seed_folders_and_badges(&app, vcx, 10);

    // Verify TabList and unread/muted labels across Text, Icons, and TextAndIcons modes.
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
    }

    // Verify PART_FOLDERS group, folder-tabs-more button, then focus "All" to
    // test overflow scroll (`End` / `Home`) + `Shift+F10` context menu.
    let tree = draw_a11y_tree(vcx);
    let group = find_node(&tree, |n| {
        n.tag.as_deref() == Some(quill::agent::ui_driver::redact::PART_FOLDERS)
    })
    .expect("PART_FOLDERS group");
    assert_eq!(group.role, Role::Group);

    let more = find_node(&tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("All folders")
    })
    .expect("folder-tabs-more button");
    assert_eq!(more.description, None, "matching tooltip must not echo");
    assert_eq!(more.has_popup, Some(HasPopup::Menu));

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
        ChatListFilter::All,
        "roving arrow/End focus must not activate tab before Enter"
    );

    // `Shift+F10` on focused "Archived" (`menu_target == None`) must be a
    // graceful no-op and never open a folder menu or chat menu.
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "shift-f10 on Archived tab must not open folder menu or chat menu"
    );

    // `Home` returns to "All" (`offset.x` scrolls back toward 0), then `Right`
    // past "Newsfeed" to "Work" (Folder(1)); verify `Shift+F10` anchor lies
    // inside the strip viewport and `Escape` restores focus to Work.
    vcx.simulate_keystrokes("home");
    settle_spring(vcx);
    let back_x = app.read_with(vcx, |app, _| f32::from(app.folders.tabs_scroll.offset().x));
    assert!(
        back_x > scrolled_x,
        "Home must scroll back toward start ({back_x} vs {scrolled_x})"
    );

    vcx.simulate_keystrokes("right right");
    frames(vcx);
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    let menu = app
        .read_with(vcx, |app, _| app.message_ui.menu.folder_tab())
        .expect("FolderTabMenu opened via Shift+F10");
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

    // Regression: while `story-composer` (hand-drawn overlay) is open with focus
    // on an unselected folder tab (News / Folder(2)), arrows/`End`, `Enter`, and
    // `Shift+F10` must all be blocked while `Escape` closes `story-composer`.
    vcx.simulate_keystrokes("right");
    frames(vcx);
    let focus_before_overlay = draw_a11y_tree(vcx).focus;
    let scroll_before_overlay = app.read_with(vcx, |app, _| app.folders.tabs_scroll.offset().x);
    app.update_in(vcx, |app, window, cx| {
        let my_id = app.session().and_then(|s| s.my_user_id).unwrap_or(1);
        app.start_new_story(ChatId(my_id), None, window, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.composer.is_open()));
    vcx.simulate_keystrokes("right end");
    frames(vcx);
    press_key(vcx, "enter");
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert_eq!(
        draw_a11y_tree(vcx).focus,
        focus_before_overlay,
        "arrows/End on folder-tabs must be blocked while story-composer is open"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.folders.tabs_scroll.offset().x),
        scroll_before_overlay,
        "blocked folder-tabs keys must not scroll under story-composer"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(1),
        "Enter on unselected folder tab must not switch folders under story-composer"
    );
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "Shift+F10 on folder-tabs must not open a context menu under story-composer"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.stories.composer.is_open()),
        "Escape must close story-composer even while a folder tab holds focus"
    );

    // Regression: right-column conversation/composer panels (`pinned-messages`,
    // `gif-panel`) leave the sidebar uncovered and must NOT block folder tabs,
    // while `main_menu_grid` covers the sidebar and MUST block keyboard and
    // `Shift+F10` actions on folder tabs.
    let pinned_chat = app.update_in(vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let open_id = session.open_chat_id().expect("demo opens a chat");
        let msg_id = session
            .histories
            .get(&open_id.0)
            .and_then(|h| h.messages.keys().next().copied())
            .expect("open chat has history message to pin");
        let seq = AtomicU64::new(73_000);
        apply_json(
            session,
            &seq,
            &format!(
                r#"{{"@type":"updateMessageIsPinned","chat_id":{},"message_id":{msg_id},"is_pinned":true}}"#,
                open_id.0
            ),
        );
        app.open_pinned_messages_view(open_id, cx);
        open_id
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.open_pinned_view_chat()),
        Some(pinned_chat),
        "pinned-messages view should be open"
    );
    press_key(vcx, "enter");
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(2),
        "pinned-messages panel must not block activating a folder tab"
    );
    app.update_in(vcx, |app, _, cx| app.close_pinned_messages_view(cx));
    frames(vcx);

    app.update_in(vcx, |app, _, cx| {
        app.open_media_panel(PanelTab::Gifs, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.gif_panel_open()),
        "gif-panel should be open"
    );
    vcx.simulate_keystrokes("left");
    frames(vcx);
    press_key(vcx, "enter");
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(1),
        "gif-panel must not block keyboard navigation or activation on folder-tabs"
    );
    app.update_in(vcx, |app, _, cx| {
        app.close_media_panel(cx);
    });
    frames(vcx);

    vcx.simulate_keystrokes("right");
    frames(vcx);
    let news_tab = draw_a11y_tree(vcx)
        .focus
        .expect("News tab should be focused before opening main_menu_grid");
    app.update_in(vcx, |app, window, cx| {
        app.set_main_menu_open(true, window, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.main_menu_grid_open()),
        "main_menu_grid should be open"
    );
    // `BasePopover` moves focus into the main-menu filter input on open; move
    // focus back onto the unselected News tab (as a screen reader can) to
    // verify `sidebar_overlay_blocked` blocks folder-tabs keys underneath it.
    vcx.update(|window, cx| {
        window.simulate_a11y_action(news_tab, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert_eq!(
        draw_a11y_tree(vcx).focus,
        Some(news_tab),
        "News tab should hold focus underneath open main_menu_grid"
    );
    vcx.simulate_keystrokes("right");
    frames(vcx);
    press_key(vcx, "enter");
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert_eq!(
        draw_a11y_tree(vcx).focus,
        Some(news_tab),
        "arrows on folder-tabs must be blocked while main_menu_grid is open"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(1),
        "Enter on unselected folder tab must not switch folders under main_menu_grid"
    );
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "Shift+F10 on folder-tabs must not open a context menu under main_menu_grid"
    );
    app.update_in(vcx, |app, window, cx| {
        app.set_main_menu_open(false, window, cx);
    });
    frames(vcx);

    // RTL check for `QuillApp::folder_tabs()`: overflow scroll (`End`/`Home`),
    // logical `Left` navigation, and `Shift+F10` menu anchor inside the strip
    // viewport, always restoring `LayoutDirection::Ltr` afterward.
    vcx.update(|_, cx| gpui_kit::base::LayoutDirection::Rtl.set_global(cx));
    app.update_in(vcx, |app, _, cx| {
        app.open_folder_tab(None, cx);
        app.folders.tabs_revealed.set(None);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    settle_spring(vcx);
    let rtl_tree = draw_a11y_tree(vcx);
    let rtl_tablist = find_node(&rtl_tree, |n| {
        n.role == Role::TabList && n.label.as_deref() == Some("Chat folders")
    })
    .expect("RTL Chat folders TabList");
    let rtl_all_tab = rtl_tree
        .nodes
        .iter()
        .find(|n| {
            n.role == Role::Tab
                && rtl_tablist.children.contains(&n.id)
                && n.label.as_deref().is_some_and(|l| l.starts_with("All"))
        })
        .expect("RTL All tab")
        .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(rtl_all_tab, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    settle_spring(vcx);
    let rtl_start_x = app.read_with(vcx, |app, _| f32::from(app.folders.tabs_scroll.offset().x));
    vcx.simulate_keystrokes("end");
    settle_spring(vcx);
    let rtl_end_x = app.read_with(vcx, |app, _| f32::from(app.folders.tabs_scroll.offset().x));
    vcx.simulate_keystrokes("home");
    settle_spring(vcx);
    let rtl_home_x = app.read_with(vcx, |app, _| f32::from(app.folders.tabs_scroll.offset().x));
    vcx.simulate_keystrokes("left left");
    settle_spring(vcx);
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    let rtl_menu = app.read_with(vcx, |app, _| app.message_ui.menu.folder_tab());
    let rtl_strip_bounds = app.read_with(vcx, |app, _| app.folders.tabs_scroll.bounds());
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    vcx.update(|_, cx| gpui_kit::base::LayoutDirection::Ltr.set_global(cx));

    assert!(
        rtl_end_x > rtl_start_x + 1.,
        "RTL End must scroll overflowing folder-tabs toward physical left ({rtl_end_x} vs {rtl_start_x})"
    );
    assert!(
        rtl_home_x < rtl_end_x - 1.,
        "RTL Home must scroll overflowing folder-tabs back toward physical right ({rtl_home_x} vs {rtl_end_x})"
    );
    let rtl_menu = rtl_menu.expect("RTL FolderTabMenu opened via Shift+F10");
    assert_eq!(rtl_menu.target, FolderTabTarget::Folder(1));
    assert!(
        rtl_menu.position.x >= rtl_strip_bounds.left()
            && rtl_menu.position.x <= rtl_strip_bounds.right(),
        "RTL menu anchor {:?} should lie inside strip viewport {:?}",
        rtl_menu.position,
        rtl_strip_bounds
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
    // 12 folders + All + Newsfeed + Unread + Archived = 16 slots.
    assert_eq!(tablist.size_of_set, Some(16));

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
        ChatListFilter::All
    );

    // `Shift+F10` on focused "Archived" rail tab is a graceful no-op.
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "Shift+F10 on Archived rail tab must not open folder or chat menu"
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
        app.chat_ui.focus.set_focus(A11yFocus::Row(first));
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

    // Select an off-screen tab (Folder 12), scroll rail back to top, focus
    // `folder-manage`, then `Shift+Tab` into `folder-rail`: entering on the
    // off-screen selected tab must reveal it.
    app.update_in(vcx, |app, _, cx| {
        app.open_folder_tab(Some(12), cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    app.update_in(vcx, |app, _, cx| {
        app.folders.rail_scroll.set_offset(point(px(0.), px(0.)));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.folders.rail_scroll.offset().y),
        px(0.),
        "rail must stay at top before Shift+Tab re-entry"
    );
    let tree_before_tab = draw_a11y_tree(vcx);
    let manage_id = find_node(&tree_before_tab, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Manage chat folders")
    })
    .expect("folder-manage button")
    .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(manage_id, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    vcx.simulate_keystrokes("shift-tab");
    frames(vcx);
    let revealed_y = app.read_with(vcx, |app, _| f32::from(app.folders.rail_scroll.offset().y));
    assert!(
        revealed_y < -1.,
        "Shift+Tab entering folder-rail on off-screen selected Folder 12 must reveal it (offset.y = {revealed_y})"
    );

    // Regression: while `story-composer` is open with focus on an unselected
    // vertical rail tab (Folder 11), arrows/`Home`, `Enter`, and `Shift+F10`
    // must be blocked, while `Escape` closes `story-composer`.
    vcx.simulate_keystrokes("up");
    frames(vcx);
    let rail_focus_before_overlay = draw_a11y_tree(vcx).focus;
    let rail_scroll_before_overlay =
        app.read_with(vcx, |app, _| app.folders.rail_scroll.offset().y);
    app.update_in(vcx, |app, window, cx| {
        let my_id = app.session().and_then(|s| s.my_user_id).unwrap_or(1);
        app.start_new_story(ChatId(my_id), None, window, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.composer.is_open()));
    vcx.simulate_keystrokes("up home");
    frames(vcx);
    press_key(vcx, "enter");
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert_eq!(
        draw_a11y_tree(vcx).focus,
        rail_focus_before_overlay,
        "arrows/Home on folder-rail must be blocked while story-composer is open"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.folders.rail_scroll.offset().y),
        rail_scroll_before_overlay,
        "blocked folder-rail keys must not scroll under story-composer"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.view.folder()),
        Some(12),
        "Enter on unselected folder-rail tab must not switch folders under story-composer"
    );
    assert!(
        app.read_with(vcx, |app, _| !app.context_menu_open()),
        "Shift+F10 on folder-rail must not open a context menu under story-composer"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.stories.composer.is_open()),
        "Escape must close story-composer even while a folder-rail tab holds focus"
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
    let compact_id = find_node(&tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Stories, 12, 2 unseen")
    })
    .expect("story-compact button with total & unseen counts")
    .id;

    // `story-compact` keyboard activation (`Enter`) and AccessKit
    // `Action::Click` must both be blocked while a blocking overlay
    // (`story-composer`) is open, and resume once it closes.
    app.update_in(vcx, |app, window, cx| {
        let my_id = app.session().and_then(|s| s.my_user_id).unwrap_or(1);
        app.start_new_story(ChatId(my_id), None, window, cx);
        window.focus(&app.stories.strip.story_compact_focus, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.composer.is_open()));
    press_key(vcx, "enter");
    assert!(
        !app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()),
        "Enter on story-compact must be ignored while story-composer overlay is open"
    );
    let blocked_tree = draw_a11y_tree(vcx);
    let blocked_compact_id = find_node(&blocked_tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Stories, 12, 2 unseen")
    })
    .map_or(compact_id, |n| n.id);
    vcx.update(|window, cx| {
        window.simulate_a11y_action(blocked_compact_id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()),
        "AccessKit Action::Click on story-compact must be ignored while story-composer overlay is open"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.composer.is_open()));

    // Once the overlay closes, AccessKit `Action::Click` on `story-compact`
    // expands `#story-tray` in place and transfers focus to `#story-tray`.
    let unblocked_tree = draw_a11y_tree(vcx);
    let unblocked_compact_id = find_node(&unblocked_tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Stories, 12, 2 unseen")
    })
    .expect("story-compact button after closing story-composer")
    .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(unblocked_compact_id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()),
        "AccessKit Action::Click on story-compact must expand #story-tray once overlay closes"
    );
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.revealing()));
    assert_eq!(app.read_with(vcx, |app, _| app.chat_list_scroll_top()), 0.);
    assert!(tray_focused(&app, vcx));

    // Collapse back to `story-compact` and verify keyboard `Enter` activation.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    press_key(vcx, "enter");
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.revealing()));
    assert_eq!(app.read_with(vcx, |app, _| app.chat_list_scroll_top()), 0.);
    assert!(tray_focused(&app, vcx));

    // Regression (`End` -> `Escape` -> `Enter`): remembered off-screen tile
    // must be revealed immediately on Frame 0 (before deferred focus-in runs).
    vcx.simulate_keystrokes("end");
    frames(vcx);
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
    let frame0_focus = frame0_tree
        .gpui_focus
        .expect("frame0 gpui_focus on active tile");
    assert_eq!(frame0_tree.focus, Some(frame0_focus));
    let frame0_node = find_node(&frame0_tree, |n| n.id == frame0_focus).expect("frame0 tile");
    assert_eq!(frame0_node.role, Role::Button);
    assert_eq!(frame0_node.label.as_deref(), Some("Poster 22"));
    frames(vcx);

    // `Escape` collapses `#story-tray` and returns focus to `story-compact`;
    // `Space` also expands in place and focuses `#story-tray` (not swallowed
    // by global ViewerQuickLook).
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    press_key(vcx, "space");
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(tray_focused(&app, vcx));

    // Collapse back and verify mouse click with normal motion preserves the
    // 200ms slide reveal (Principle 6) and, once it settles, leaves the
    // keyboard with the composer: only a keyboard or screen-reader open moves
    // it into `#story-tray`.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        let composer = app.composer.read(cx).focus_handle(cx);
        window.focus(&composer, cx);
    });
    let compact_tree = draw_a11y_tree(vcx);
    let compact_bounds = find_node(&compact_tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Stories, 12, 2 unseen")
    })
    .expect("story-compact")
    .bounds
    .expect("story-compact bounds");
    vcx.simulate_click(compact_bounds.center(), Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(
        app.read_with(vcx, |app, _| app.stories.strip.pull.revealing()),
        "mouse click with normal motion preserves animated slide reveal"
    );
    assert!(
        vcx.update(|window, cx| {
            app.read(cx)
                .composer
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        }),
        "the composer must keep the keyboard while the strip slides in"
    );
    settle_spring(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.revealing()));
    assert!(
        !tray_focused(&app, vcx),
        "a mouse click must not move the keyboard into the story tray"
    );
    assert!(
        vcx.update(|window, cx| {
            app.read(cx)
                .composer
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        }),
        "a mouse click must leave the keyboard with the composer"
    );
    vcx.simulate_input("hi");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.composer.read(cx).value().to_string()),
        "hi"
    );

    // Regression: switching to Archived while `story_compact_focus` is focused
    // unmounts `story-compact` and transfers focus to `focus_chat_list`.
    app.update_in(vcx, |app, window, cx| {
        app.stories.strip.pull.collapse();
        app.set_chat_list_scroll_top(0.);
        window.focus(&app.stories.strip.story_compact_focus, cx);
        app.notify_sidebar(cx);
    });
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
fn story_tray_nav_prerender_scroll_replay_actions_and_menu(cx: &mut TestAppContext) {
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
        n.role == Role::Toolbar && n.label.as_deref() == Some("Stories")
    })
    .expect("horizontal Stories Toolbar");
    let chat_rows = find_node(&tree, |n| {
        n.tag.as_deref() == Some(quill::agent::ui_driver::redact::PART_ROWS)
    })
    .expect("#chat-rows node");
    let common_parent = tree
        .nodes
        .iter()
        .find(|n| n.children.contains(&tray.id) && n.children.contains(&chat_rows.id))
        .expect("#story-tray and #chat-rows must share a common AccessKit parent");
    let tray_child_pos = common_parent
        .children
        .iter()
        .position(|&id| id == tray.id)
        .expect("tray in parent children");
    let rows_child_pos = common_parent
        .children
        .iter()
        .position(|&id| id == chat_rows.id)
        .expect("chat_rows in parent children");
    assert!(
        tray_child_pos < rows_child_pos,
        "#story-tray (pos {tray_child_pos}) must precede #chat-rows (pos {rows_child_pos}) in AccessKit sibling order"
    );
    assert!(tray_focused(&app, vcx));

    // Natural top-to-bottom Tab order: Tab from #story-tray lands on #chat-rows
    // (not Conversation), and Shift+Tab returns to #story-tray.
    vcx.update(|window, cx| window.focus_next(cx));
    frames(vcx);
    assert!(
        vcx.update(|window, cx| app.read(cx).chat_list.focus_chat_list.is_focused(window)),
        "Tab from #story-tray must land on #chat-rows"
    );
    vcx.update(|window, cx| window.focus_prev(cx));
    frames(vcx);
    assert!(
        tray_focused(&app, vcx),
        "Shift+Tab from #chat-rows must return to #story-tray"
    );

    // Verify Role::Button tiles (no nested Role::Button).
    let tray_buttons: Vec<&A11yNodeSnapshot> = tree
        .nodes
        .iter()
        .filter(|n| n.role == Role::Button && tray.children.contains(&n.id))
        .collect();
    assert!(!tray_buttons.is_empty());
    for btn in &tray_buttons {
        assert!(
            !tree
                .nodes
                .iter()
                .any(|n| btn.children.contains(&n.id) && n.role == Role::Button),
            "mouse-only story overlays must not expose nested Role::Button inside tile Button"
        );
    }
    // Only some tiles are drawn, so each says where it sits among all of
    // them ("3 of 13").
    let total = app.read_with(vcx, |app, _| app.stories.strip.tiles.len());
    assert!(tray_buttons.len() < total);
    assert_eq!(tray.size_of_set, Some(total));
    let mut positions: Vec<Option<usize>> =
        tray_buttons.iter().map(|n| n.position_in_set).collect();
    positions.sort();
    assert_eq!(
        positions,
        (0..tray_buttons.len()).map(Some).collect::<Vec<_>>()
    );
    let first_tile = tray_buttons.first().expect("first story tile button");
    assert_eq!(first_tile.label.as_deref(), Some("Add Story"));
    assert_eq!(
        tree.gpui_focus,
        Some(first_tile.id),
        "first tile holds real GPUI focus when tray receives focus"
    );
    assert_eq!(tree.focus, Some(first_tile.id));

    // Verify tile labels carry unseen count, Close friends, Live story, and live upload wiring.
    assert!(
        tray_buttons
            .iter()
            .any(|n| n.label.as_deref() == Some("Poster 301, 2 unseen, Close friends"))
    );
    assert!(
        tray_buttons
            .iter()
            .any(|n| n.label.as_deref() == Some("Poster 302, unseen, Live story"))
    );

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
            n.role == Role::Button && n.label.as_deref() == Some("My Story, uploading")
        }),
        "active upload should surface in own tile label"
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
    // `stories.strip.scroll > 0` so the last tile renders and takes real GPUI focus.
    vcx.simulate_keystrokes("end");
    frames(vcx);
    let end_scroll = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        end_scroll > 1.,
        "End must pre-render scroll off-screen last tile into view (scroll={end_scroll})"
    );
    let end_tree = draw_a11y_tree(vcx);
    let active_id = end_tree
        .gpui_focus
        .expect("off-screen last tile must be rendered and hold real GPUI focus");
    assert_eq!(end_tree.focus, Some(active_id));
    let active_node = find_node(&end_tree, |n| n.id == active_id).expect("active tile node");
    assert_eq!(active_node.role, Role::Button);
    assert_eq!(active_node.label.as_deref(), Some("Poster 312, unseen"));
    assert_eq!(active_node.position_in_set, Some(total - 1));

    // `Shift+F10` opens `story_menu` for active tile (312), AccessKit Click is
    // blocked while the menu is open, and `Escape` restores focus to `#story-tray`.
    vcx.simulate_keystrokes("shift-f10");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list.global.story_menu.map(|m| m.0)),
        Some(312),
        "Shift+F10 opens story_menu for active tile"
    );
    vcx.update(|window, cx| {
        window.simulate_a11y_action(active_node.id, AccessibleAction::Click, None, cx);
    });
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.stories.viewer.is_open()),
        "AccessKit Click on story tile must be ignored while story_menu is open"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_list.global.story_menu.is_none()));
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(tray_focused(&app, vcx));

    // `Home` scrolls back to tile 0. Horizontal wheel scroll over focused
    // `#story-tray` persists across frames without scrolling `#chat-rows`, and
    // keeps the active tile mounted so arrow keys still dispatch.
    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(app.read_with(vcx, |app, _| app.stories.strip.scroll), 0.);
    assert_eq!(app.read_with(vcx, |app, _| app.chat_list_scroll_top()), 0.);
    let tray_center = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get().center());
    swipe(vcx, tray_center, -140., 0.);
    let wheel_scroll = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        wheel_scroll > 1.,
        "horizontal wheel scroll over focused #story-tray must persist across frames (scroll={wheel_scroll})"
    );
    assert_eq!(
        app.read_with(vcx, |app, _| app.chat_list_scroll_top()),
        0.,
        "horizontal scroll over #story-tray must NOT scroll chat_list.scroll"
    );
    vcx.simulate_keystrokes("right");
    frames(vcx);
    let right_tree = draw_a11y_tree(vcx);
    let right_focus = right_tree
        .gpui_focus
        .expect("arrow key after horizontal wheel scroll keeps real GPUI focus on tile");
    assert_eq!(right_tree.focus, Some(right_focus));
    assert_eq!(
        find_node(&right_tree, |n| n.id == right_focus).and_then(|n| n.label.as_deref()),
        Some("Poster 301, 2 unseen, Close friends")
    );

    // `Home` returns to tile 0 (`scroll == 0`), then `AccessibleAction::ScrollIntoView`
    // on the partially clipped right-edge non-active tile scrolls and stays scrolled.
    vcx.simulate_keystrokes("home");
    frames(vcx);
    assert_eq!(app.read_with(vcx, |app, _| app.stories.strip.scroll), 0.);
    let home_tree = draw_a11y_tree(vcx);
    let home_tray = find_node(&home_tree, |n| {
        n.role == Role::Toolbar && n.label.as_deref() == Some("Stories")
    })
    .expect("Stories Toolbar at home");
    let edge_tile = home_tree
        .nodes
        .iter()
        .filter(|n| n.role == Role::Button && home_tray.children.contains(&n.id))
        .filter_map(|n| n.bounds.map(|b| (f32::from(b.origin.x), n.id)))
        .max_by(|(a, _), (b, _)| a.total_cmp(b))
        .expect("right-edge rendered story tile")
        .1;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(edge_tile, AccessibleAction::ScrollIntoView, None, cx);
    });
    frames(vcx);
    let siv_scroll = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        siv_scroll > 1.,
        "AccessKit ScrollIntoView on a non-active tile must stay scrolled while focused (scroll={siv_scroll})"
    );
    // Reset to Home + Right (Poster 301) so tile 301 is rendered for replay + focus checks.
    vcx.simulate_keystrokes("home right");
    frames(vcx);

    // True cached-sidebar replay safety: draw tree while `#story-tray` active
    // tile holds real GPUI focus, then blur to composer WITHOUT notifying the
    // sidebar, and redraw ONLY the conversation slice so `AppSlice::Sidebar`
    // replays from cache without keeping focus on the tile.
    let before_blur = draw_a11y_tree(vcx);
    let tile_301_before_blur = before_blur
        .gpui_focus
        .expect("focused #story-tray tile must hold gpui_focus before blur");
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
    assert_ne!(composer_tree.focus, Some(tile_301_before_blur));

    // AccessKit `Action::Focus` on a story tile focuses `#story-tray` and updates
    // `active_tile` (from `composer_tree`, while `#story-tray` is expanded at top).
    let tile_301 = find_node(&composer_tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Poster 301, 2 unseen, Close friends")
    })
    .expect("Poster 301 tile")
    .id;
    vcx.update(|window, cx| {
        window.simulate_a11y_action(tile_301, AccessibleAction::Focus, None, cx);
    });
    frames(vcx);
    assert!(tray_focused(&app, vcx));
    assert_eq!(
        app.read_with(vcx, |app, _| app.stories.strip.active_tile),
        Some(301)
    );

    // Keyboard activation (`Space` on peer tile -> story viewer, `Enter` on own
    // tile -> `story-composer`), overlay blocking (`Right` / `Escape` under
    // `story-composer`), AccessKit `Action::Click`, and focus handoff when
    // leaving `SidebarTab::Chats`.
    press_key(vcx, "space");
    assert!(
        app.read_with(vcx, |app, _| app.stories.viewer.is_open()),
        "Space on focused story tile button opens the story viewer"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.viewer.is_open()));

    // Regression: opening `story-composer` (hand-drawn overlay in `ESC_LAYERS`)
    // from tile 0 ("Add Story") leaves `focus_story_tray` focused;
    // `Right` must not move `active_tile` under the composer and `Escape` must
    // close `story-composer` without collapsing `#story-tray`.
    vcx.simulate_keystrokes("home");
    frames(vcx);
    let own_tile = app.read_with(vcx, |app, _| app.stories.strip.active_tile);
    press_key(vcx, "enter");
    assert!(
        app.read_with(vcx, |app, _| app.stories.composer.is_open()),
        "Enter on My Story placeholder opens story-composer"
    );
    vcx.simulate_keystrokes("right");
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.stories.strip.active_tile),
        own_tile,
        "Right must not move #story-tray active_tile while story-composer is open"
    );
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(
        !app.read_with(vcx, |app, _| app.stories.composer.is_open()),
        "Escape must close story-composer before collapsing #story-tray"
    );
    assert!(
        app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()),
        "closing story-composer with Escape must keep #story-tray expanded"
    );

    let reopened_tree = draw_a11y_tree(vcx);
    let tile_301 = find_node(&reopened_tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Poster 301, 2 unseen, Close friends")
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
    vcx.simulate_keystrokes("escape");
    frames(vcx);

    // Regression: switching sidebar away from `Chats` while `focus_story_tray`
    // holds focus must hand focus off instead of stranding on unmounted handle.
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.stories.strip.focus_story_tray, cx);
        app.open_contacts_tab(cx);
    });
    frames(vcx);
    assert!(
        vcx.update(|window, cx| app.read(cx).focus_sidebar.is_focused(window)),
        "leaving Chats while focus_story_tray is focused must hand off to focus_sidebar"
    );
}

#[gpui_kit::test]
fn story_tray_mouse_clicks_on_scrolled_unfocused_tray_do_not_snap_scroll(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-story-mouse-click");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    // As on Windows, where the chat list's scrollbar is always there.
    crate::ui::scroll_bar::tests::show_bars(vcx);
    let posters: Vec<(i64, i32, i32, bool, bool)> = (0..12)
        .map(|i| (301 + i as i64, 0, 1, false, false))
        .collect();
    seed_stories(&app, vcx, &posters);

    // With `#story-tray` unfocused (composer focused) and wheel-scrolled so
    // tile 0 / `active_tile` is off-screen to the left, mouse `MouseDown`
    // (right or multi-frame left) on a visible right-side tile must NOT
    // trigger keyboard-style `reveal_story_tile` scroll snap-back.
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
        app.stories.strip.active_tile = app.stories.strip.tiles.first().map(|t| t.chat_id);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert!(!tray_focused(&app, vcx));

    let tray_bounds = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get());
    swipe(vcx, tray_bounds.center(), -320., 0.);
    let scrolled = app.read_with(vcx, |app, _| app.stories.strip.scroll);
    assert!(
        scrolled > 1.,
        "horizontal wheel scroll over unfocused #story-tray must advance scroll (scroll={scrolled})"
    );

    let scrolled_tree = draw_a11y_tree(vcx);
    let tray_node = find_node(&scrolled_tree, |n| {
        n.role == Role::Toolbar && n.label.as_deref() == Some("Stories")
    })
    .expect("Stories Toolbar after wheel scroll");
    let (target_chat_id, target_center) = scrolled_tree
        .nodes
        .iter()
        .filter(|n| n.role == Role::Button && tray_node.children.contains(&n.id))
        .filter_map(|n| {
            let label = n.label.as_deref()?;
            let id: i64 = label
                .strip_prefix("Poster ")?
                .split(',')
                .next()?
                .parse()
                .ok()?;
            let center = n.bounds?.center();
            (id >= 304 && tray_bounds.contains(&center)).then_some((id, center))
        })
        .max_by_key(|(id, _)| *id)
        .expect("visible right-side story tile after horizontal wheel scroll");

    // 1. Right-click opens `story_menu` for the clicked right-side tile without
    //    snapping scroll back to tile 0 or stealing focus away from composer.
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
    assert!(vcx.update(|window, cx| {
        let app = app.read(cx);
        !app.chat_list.focus_chat_list.is_focused(window)
            && !app.stories.strip.focus_story_tray.is_focused(window)
    }));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_list.global.story_menu.is_none()));
    assert!(
        vcx.update(|window, cx| {
            app.read(cx)
                .composer
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        }),
        "right-click must keep composer as the focused owner when story_menu dismisses"
    );

    // 2. Multi-frame left-click (`MouseDown` -> intermediate frames -> `MouseUp`)
    //    from unfocused `#story-tray` with off-screen `active_tile` AND active
    //    screen reader (`force_screen_reader = true`) keeps `scroll > 1.` so
    //    the tile stays mounted and `MouseUp` opens `stories.viewer`.
    app.update_in(vcx, |app, window, cx| {
        app.message_ui.a11y.force_screen_reader = true;
        app.stories.strip.active_tile = app.stories.strip.tiles.first().map(|t| t.chat_id);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert!(!tray_focused(&app, vcx));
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

#[gpui_kit::test]
fn the_chat_lists_scrollbar_keeps_off_the_stories(cx: &mut TestAppContext) {
    use crate::ui::scroll_bar::tests::{show_bars, thumb};
    let _prefs = own_appearance_prefs("quill-bar-under-stories");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    show_bars(vcx);
    let posters: Vec<(i64, i32, i32, bool, bool)> = (0..12)
        .map(|i| (301 + i as i64, 0, 1, false, false))
        .collect();
    seed_stories(&app, vcx, &posters);
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    let tray = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get());
    let list = vcx.debug_bounds("chat-list-rows").expect("the rows");
    let bar = thumb(vcx, list).expect("a long list has a bar");
    assert!(
        bar.origin.y >= f32::from(tray.bottom()) - 0.5,
        "the thumb at {} lies over the stories, which end at {:?}",
        bar.origin.y,
        tray.bottom()
    );

    // Below the stories the thumb still drags the list, and by the pointer:
    // no jump as the stories scroll out from over the track.
    let grab = gpui_kit::point(
        px(bar.origin.x + bar.size.width / 2.),
        px(bar.origin.y + bar.size.height / 2.),
    );
    vcx.simulate_mouse_move(grab, None, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::default());
    // Where the list stands, counting the strip once it has folded away.
    let top = |app: &QuillApp| f32::from(app.chat_list.scroll.offset().y);
    let stands = |app: &QuillApp| {
        let folded = match app.stories.strip.pull.expanded() {
            true => 0.,
            false => quill::stories_strip::FULL_HEIGHT,
        };
        folded - top(app)
    };
    let mut at = vec![0.];
    for step in 1..=6 {
        let to = gpui_kit::point(grab.x, grab.y + px(10. * step as f32));
        vcx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        frames(vcx);
        at.push(app.read_with(vcx, |app, _| stands(app)));
    }
    assert!(
        !app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()),
        "the drag ran past the stories"
    );
    // The same way for the same pull, through the folding of the strip.
    let steps: Vec<f32> = at.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let (least, most) = steps
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), step| {
            (low.min(*step), high.max(*step))
        });
    assert!(least > 0. && most - least < 8., "{steps:?}");
    vcx.simulate_mouse_up(grab, MouseButton::Left, Modifiers::default());
    frames(vcx);

    // Back at the top with the stories open again: a press at the tray's
    // right end, where the track lay, is the tray's and moves no list.
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert_eq!(app.read_with(vcx, |app, _| top(app)), 0.);
    let at = gpui_kit::point(tray.right() - px(4.), tray.center().y);
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        gpui_kit::point(at.x, at.y + px(60.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    frames(vcx);
    vcx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| top(app)),
        0.,
        "the list did not move"
    );
}

/// A thumb held while its bar goes off screen never hears the release: the
/// next bar starts afresh, not with the cover the old one was taken with.
#[gpui_kit::test]
fn an_abandoned_drag_leaves_the_next_bar_off_the_stories(cx: &mut TestAppContext) {
    use crate::ui::scroll_bar::tests::{show_bars, thumb};
    let _prefs = own_appearance_prefs("quill-bar-abandoned-drag");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    show_bars(vcx);
    let posters: Vec<(i64, i32, i32, bool, bool)> = (0..12)
        .map(|i| (301 + i as i64, 0, 1, false, false))
        .collect();
    seed_stories(&app, vcx, &posters);
    // Taken with the stories folded away: nothing covers the track.
    let list = vcx.debug_bounds("chat-list-rows").expect("the rows");
    let bar = thumb(vcx, list).expect("a long list has a bar");
    let grab = gpui_kit::point(
        px(bar.origin.x + bar.size.width / 2.),
        px(bar.origin.y + bar.size.height / 2.),
    );
    vcx.simulate_mouse_move(grab, None, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::default());
    // The window turns into one column with the chat: no list, and so no
    // bar to hear the release.
    vcx.simulate_resize(size(px(500.), px(800.)));
    frames(vcx);
    assert!(vcx.debug_bounds("chat-list-rows").is_none(), "no list");
    vcx.simulate_mouse_up(grab, MouseButton::Left, Modifiers::default());
    vcx.simulate_resize(size(px(1100.), px(800.)));
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);
    let tray = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get());
    let list = vcx.debug_bounds("chat-list-rows").expect("the rows");
    let bar = thumb(vcx, list).expect("the bar again");
    assert!(
        bar.origin.y >= f32::from(tray.bottom()) - 0.5,
        "the thumb at {} lies over the stories, which end at {:?}",
        bar.origin.y,
        tray.bottom()
    );
}

#[gpui_kit::test]
fn story_tray_scroll_culls_on_frame0_and_hands_focus_to_chat_rows(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-story-scroll-collapse");
    let (app, mut vcx) = open_demo(cx, 1100., 600.);
    let vcx = &mut vcx;
    seed_stories(
        &app,
        vcx,
        &[(301, 0, 1, false, false), (302, 0, 1, false, false)],
    );

    // 1. Pressing `End` in `#chat-rows` resolves `scroll_to_item` during
    //    prepaint so `ScrollFollowTop::paint` suppresses painting `#story-tray`
    //    and schedules the follow-up frame that finishes collapsing it.
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
        app.focus_chat_list(window, cx);
    });
    frames(vcx);
    vcx.simulate_keystrokes("down");
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    let before_tree = draw_a11y_tree(vcx);
    assert!(
        find_node(&before_tree, |n| {
            n.role == Role::Toolbar && n.label.as_deref() == Some("Stories")
        })
        .is_some(),
        "#story-tray must be visible before pressing End in #chat-rows"
    );
    assert!(
        vcx.debug_bounds("story-tray").is_some(),
        "#story-tray must paint before pressing End in #chat-rows"
    );

    vcx.update(|window, cx| {
        window.dispatch_keystroke(
            gpui_kit::Keystroke::parse_with_os("end", crate::ui::host_os::HOST_OS)
                .expect("valid key"),
            cx,
        );
    });
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(
        vcx.debug_bounds("story-tray").is_none(),
        "ScrollFollowTop::paint must suppress painting #story-tray on Frame 0 after End"
    );
    assert!(
        app.read_with(vcx, |app, _| {
            app.chat_list_scroll_top() >= quill::stories_strip::FULL_HEIGHT
        }),
        "End in #chat-rows must scroll past FULL_HEIGHT on Frame 0"
    );
    // On the very next frame scheduled by `ScrollFollowTop::paint` (no manual
    // `cx.notify()`), `follow_story_pull` collapses `#story-tray` cleanly and
    // removes it from AccessKit.
    vcx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.set_a11y_forced(true);
        window.draw(cx).clear(cx);
    });
    assert!(
        !app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()),
        "#story-tray must finish collapsing on the next frame after End"
    );
    let after_tree = vcx.update(|window, _| {
        window
            .a11y_tree_snapshot()
            .expect("next-frame snapshot after End")
    });
    assert!(
        find_node(&after_tree, |n| {
            n.role == Role::Toolbar && n.label.as_deref() == Some("Stories")
        })
        .is_none(),
        "#story-tray must be gone from AccessKit on the follow-up frame after End"
    );

    // 2. Deferred `scroll_to_item` to a distant chat row while `focus_story_tray`
    //    holds focus must collapse `#story-tray` cleanly, transfer focus to
    //    `focus_chat_list` (never leaking to composer via `on_focus_lost`),
    //    preserve the distant scroll position, and expose `active_descendant`
    //    on the highlighted visible row while removing the Stories `Toolbar`.
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.stories.strip.story_compact_focus, cx);
    });
    frames(vcx);
    press_key(vcx, "enter");
    assert!(tray_focused(&app, vcx));

    app.update_in(vcx, |app, _, cx| {
        app.chat_list
            .scroll
            .scroll_to_item(25, gpui_kit::ScrollStrategy::Top);
        app.notify_sidebar(cx);
    });
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(
        tray_focused(&app, vcx),
        "Frame 0 must not drop focus_story_tray onto composer before Frame 1 handoff"
    );
    vcx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    frames(vcx);
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(
        vcx.update(|window, cx| {
            let app = app.read(cx);
            app.chat_list.focus_chat_list.is_focused(window)
                && !app.composer.read(cx).focus_handle(cx).is_focused(window)
        }),
        "deferred scroll past FULL_HEIGHT while #story-tray focused must hand focus to #chat-rows, not composer"
    );
    assert!(
        app.read_with(vcx, |app, _| app.chat_list_scroll_top()) > 500.,
        "scroll-collapse handoff must preserve the distant scroll position"
    );
    assert!(app.read_with(vcx, |app, _| app.chat_list.keys.list_keyboard().is_some()));
    let collapsed_tree = draw_a11y_tree(vcx);
    let active_id = collapsed_tree.active_descendant.expect(
        "scroll-collapse focus handoff must expose active_descendant on the highlighted visible row",
    );
    let active_bounds = find_node(&collapsed_tree, |n| n.id == active_id)
        .and_then(|n| n.bounds)
        .expect("highlighted active_descendant row bounds");
    let list_bounds = app.read_with(vcx, |app, _| app.chat_list.scroll.bounds());
    assert!(
        active_bounds.intersects(&list_bounds),
        "active_descendant row bounds {active_bounds:?} must intersect visible chat-list viewport {list_bounds:?}"
    );
    assert!(
        find_node(&collapsed_tree, |n| {
            n.role == Role::Toolbar && n.label.as_deref() == Some("Stories")
        })
        .is_none(),
        "collapsed #story-tray must not linger in AccessKit tree"
    );

    // 3. Vertical wheel scroll past `FULL_HEIGHT` directly over focused
    //    `#story-tray` falls through to `chat_list.scroll`, preserves focus
    //    through `prepaint`, and transfers cleanly to `focus_chat_list`.
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
    });
    frames(vcx);
    let tray_center = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get().center());
    swipe(vcx, tray_center, 0., -220.);
    assert!(!app.read_with(vcx, |app, _| app.stories.strip.pull.expanded()));
    assert!(
        vcx.update(|window, cx| {
            let app = app.read(cx);
            app.chat_list.focus_chat_list.is_focused(window)
                && !app.composer.read(cx).focus_handle(cx).is_focused(window)
        }),
        "vertical wheel collapse while #story-tray focused must hand focus to #chat-rows, not composer"
    );
    assert!(
        app.read_with(vcx, |app, _| app.chat_list_scroll_top()) > 100.,
        "vertical wheel collapse must preserve the wheel scroll position"
    );
}

#[gpui_kit::test]
fn story_tray_blank_click_and_middle_click_do_not_steal_focus(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-m4-story-no-focus-steal");
    let (app, mut vcx) = open_demo(cx, 1100., 800.);
    let vcx = &mut vcx;
    // Only 1 peer poster (+ My Story = 2 tiles), leaving blank space on the right
    // side of `#story-tray`.
    seed_stories(&app, vcx, &[(301, 0, 1, false, false)]);
    app.update_in(vcx, |app, window, cx| {
        app.expand_story_strip_keyboard(window, cx);
        app.composer.update(cx, |input, cx| input.focus(window, cx));
        app.notify_sidebar(cx);
    });
    frames(vcx);

    let tray_bounds = app.read_with(vcx, |app, _| app.stories.strip.tray_bounds.get());
    assert!(tray_bounds.size.width > px(160.));
    let blank_point = point(tray_bounds.right() - px(8.), tray_bounds.center().y);

    // Left-click blank space in `#story-tray`: must NOT steal focus to `#chat-rows`.
    vcx.simulate_click(blank_point, Modifiers::default());
    frames(vcx);
    assert!(vcx.update(|window, cx| {
        let app = app.read(cx);
        !app.chat_list.focus_chat_list.is_focused(window)
            && !app.focus_sidebar.is_focused(window)
            && !app.stories.strip.focus_story_tray.is_focused(window)
            && app.composer.read(cx).focus_handle(cx).is_focused(window)
    }));

    // Middle-click on the active story tile (which holds `.track_focus(&focus_story_tray)`)
    // must NOT steal focus to `focus_story_tray` or `focus_chat_list`.
    let tree = draw_a11y_tree(vcx);
    let active_tile_center = find_node(&tree, |n| {
        n.role == Role::Button && n.label.as_deref() == Some("Add Story")
    })
    .and_then(|n| n.bounds)
    .expect("active My Story tile bounds")
    .center();
    vcx.simulate_mouse_down(
        active_tile_center,
        MouseButton::Middle,
        Modifiers::default(),
    );
    vcx.simulate_mouse_up(
        active_tile_center,
        MouseButton::Middle,
        Modifiers::default(),
    );
    frames(vcx);
    assert!(
        vcx.update(|window, cx| {
            let app = app.read(cx);
            !app.chat_list.focus_chat_list.is_focused(window)
                && !app.stories.strip.focus_story_tray.is_focused(window)
                && app.composer.read(cx).focus_handle(cx).is_focused(window)
        }),
        "middle-click on active story tile must not steal focus"
    );
}
