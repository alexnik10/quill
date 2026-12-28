//! The narrow chat list of pictures (issue 1743), with real drags on its
//! edge. Over demos; nothing reaches Telegram.

use super::{ListForm, mark_scale, two_spots_fit};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::column_resize::tests::{double_click, drag, frames, open};
use crate::ui::navigation::NavigationAction;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Entity, ExternalPaths, FileDropEvent, Modifiers, MouseButton, Pixels,
    PlatformInput, TestAppContext, VisualTestContext, px, size,
};
use quill::ids::ChatId;
use quill::settings::{DEFAULT_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH, WindowState};

fn form(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> ListForm {
    app.read_with(vcx, |app, _| app.frame.list_column.form())
}

fn shown(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> f32 {
    app.read_with(vcx, |app, _| f32::from(app.list_width()))
}

fn pictures(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
    app.read_with(vcx, |app, _| app.list_is_pictures())
}

/// A chat in the list other than the open one.
fn listed(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> ChatId {
    app.read_with(vcx, |app, _| {
        let open = app.session().and_then(|s| s.open_chat_id());
        app.chat_list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::ui::chat_row::ChatListItem::Chat { id, .. } => Some(*id),
                _ => None,
            })
            .find(|id| Some(*id) != open)
            .expect("another chat")
    })
}

/// The window with the list dragged down to its pictures.
fn narrowed(cx: &mut TestAppContext, width: f32) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = open(cx, width);
    // Motion is measured by its own test.
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    drag(&mut vcx, "sidebar-resize-hit", -900.);
    assert!(pictures(&app, &mut vcx));
    (app, vcx)
}

#[gpui_kit::test]
fn the_edge_snaps_below_half_and_comes_back(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-snap");
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    assert_eq!(form(&app, vcx), ListForm::Full);
    assert_eq!(shown(&app, vcx), DEFAULT_SIDEBAR_WIDTH);
    // Under the smallest width, still over half of it: it stays.
    drag(vcx, "sidebar-resize-hit", 130. - DEFAULT_SIDEBAR_WIDTH);
    assert_eq!(form(&app, vcx), ListForm::Full);
    assert_eq!(shown(&app, vcx), MIN_SIDEBAR_WIDTH);
    drag(vcx, "sidebar-resize-hit", 100. - MIN_SIDEBAR_WIDTH);
    assert_eq!(form(&app, vcx), ListForm::Pictures);
    let narrow = shown(&app, vcx);
    assert!(narrow < 100., "a column of pictures: {narrow}");
    assert!(pictures(&app, vcx));
    // Out past half the smallest width: the list at its smallest.
    drag(vcx, "sidebar-resize-hit", 130. - narrow);
    assert_eq!(form(&app, vcx), ListForm::Full);
    assert_eq!(shown(&app, vcx), MIN_SIDEBAR_WIDTH);
    drag(vcx, "sidebar-resize-hit", -900.);
    drag(vcx, "sidebar-resize-hit", 320. - narrow);
    assert_eq!(shown(&app, vcx), 320.);
    drag(vcx, "sidebar-resize-hit", -900.);
    double_click(vcx, "sidebar-resize-hit");
    assert_eq!(form(&app, vcx), ListForm::Full);
    assert_eq!(shown(&app, vcx), DEFAULT_SIDEBAR_WIDTH);
}

#[gpui_kit::test]
fn a_restart_keeps_the_pictures_and_an_older_quill_reads_the_state(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-saved");
    let (app, mut vcx) = narrowed(cx, 1400.);
    let vcx = &mut vcx;
    let state = app.update_in(vcx, |app, window, _| app.window_state(window));
    assert!(state.sidebar_narrow);
    assert_eq!(state.sidebar_width, MIN_SIDEBAR_WIDTH);
    let json = serde_json::to_string(&state).expect("json");
    app.update(vcx, |app, cx| {
        app.frame.restore_columns(None);
        cx.notify();
    });
    frames(vcx);
    assert!(!pictures(&app, vcx));
    let stored: WindowState = serde_json::from_str(&json).expect("read back");
    app.update(vcx, |app, cx| {
        app.frame.restore_columns(Some(stored));
        cx.notify();
    });
    frames(vcx);
    assert!(pictures(&app, vcx));
    // A state from before the column has no such field, and a Quill from
    // before it skips one it does not know.
    let old = r#"{"x":0,"y":0,"width":800,"height":600,"sidebar_width":300}"#;
    let old: WindowState = serde_json::from_str(old).expect("an old state");
    assert!(!old.sidebar_narrow);
    #[derive(serde::Deserialize)]
    struct Before {
        sidebar_width: f32,
    }
    let before: Before = serde_json::from_str(&json).expect("skips the new field");
    assert_eq!(before.sidebar_width, MIN_SIDEBAR_WIDTH);
}

#[gpui_kit::test]
fn search_has_the_full_width_while_it_is_open(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-search");
    let (app, mut vcx) = narrowed(cx, 1400.);
    let vcx = &mut vcx;
    let narrow = shown(&app, vcx);
    let at = vcx
        .debug_bounds("chat-list-pictures-search")
        .expect("the search button")
        .center();
    vcx.simulate_click(at, Modifiers::default());
    frames(vcx);
    app.read_with(vcx, |app, _| assert!(app.search_is_open()));
    assert!(!pictures(&app, vcx));
    assert_eq!(shown(&app, vcx), MIN_SIDEBAR_WIDTH);
    app.update_in(vcx, |app, window, cx| app.close_search_ui(window, cx));
    frames(vcx);
    assert_eq!(shown(&app, vcx), narrow);
    assert!(pictures(&app, vcx));
}

#[gpui_kit::test]
fn a_drag_below_the_limit_during_a_search_shows_when_it_ends(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-search-drag");
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    app.update_in(vcx, |app, window, cx| app.open_search_ui(window, cx));
    frames(vcx);
    drag(vcx, "sidebar-resize-hit", -900.);
    // The search holds the column at its smallest width.
    assert_eq!(form(&app, vcx), ListForm::Pictures);
    assert_eq!(shown(&app, vcx), MIN_SIDEBAR_WIDTH);
    app.update_in(vcx, |app, window, cx| app.close_search_ui(window, cx));
    frames(vcx);
    assert!(pictures(&app, vcx));
}

#[gpui_kit::test]
fn what_needs_the_width_has_it(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-wide");
    let (app, mut vcx) = narrowed(cx, 1400.);
    let vcx = &mut vcx;
    let narrow = shown(&app, vcx);
    app.update(vcx, |app, cx| app.open_contacts_tab(cx));
    frames(vcx);
    assert_eq!(shown(&app, vcx), MIN_SIDEBAR_WIDTH, "contacts");
    app.update(vcx, |app, cx| app.open_chats_tab(cx));
    frames(vcx);
    assert_eq!(shown(&app, vcx), narrow);
    let chat = listed(&app, vcx);
    app.update(vcx, |app, cx| app.enter_select_mode(chat, cx));
    frames(vcx);
    assert_eq!(shown(&app, vcx), MIN_SIDEBAR_WIDTH, "multi-select");
    app.update(vcx, |app, cx| app.exit_select_mode(cx));
    frames(vcx);
    assert_eq!(shown(&app, vcx), narrow);
}

#[gpui_kit::test]
fn one_column_keeps_the_full_list(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-one-column");
    let (app, mut vcx) = narrowed(cx, 1400.);
    let vcx = &mut vcx;
    vcx.simulate_resize(size(px(500.), px(800.)));
    app.update_in(vcx, |app, window, cx| app.back_to_chat_list(window, cx));
    frames(vcx);
    assert!(!pictures(&app, vcx));
    assert_eq!(form(&app, vcx), ListForm::Pictures, "the choice stays");
}

#[gpui_kit::test]
fn a_row_still_opens_its_chat_and_its_menu(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-rows");
    let (app, mut vcx) = narrowed(cx, 1400.);
    let vcx = &mut vcx;
    let column = shown(&app, vcx);
    let chat = listed(&app, vcx);
    let rows = vcx.debug_bounds("chat-list-rows").expect("rows");
    let row = vcx.update(|window, _| {
        gpui_kit::test::TestWindowExt::find(window, ("chat-row", chat.0 as u64)).bounds()
    });
    assert!(f32::from(row.size.width) <= column, "{row:?}");
    assert!(row.left() >= rows.left());
    vcx.simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::default());
    vcx.simulate_mouse_up(row.center(), MouseButton::Right, Modifiers::default());
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.message_ui.menu.row().is_some()));
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    vcx.simulate_click(row.center(), Modifiers::default());
    frames(vcx);
    let open = app.read_with(vcx, |app, _| app.session().and_then(|s| s.open_chat_id()));
    assert_eq!(open, Some(chat));
}

#[gpui_kit::test]
fn the_width_glides_and_reduced_motion_does_not(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-motion");
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        app.set_list_form(ListForm::Pictures, window, cx)
    });
    frames(vcx);
    let start = shown(&app, vcx);
    vcx.executor()
        .advance_clock(crate::ui::motion::REVEAL_DURATION / 2);
    app.update(vcx, |_, cx| cx.notify());
    frames(vcx);
    let half = shown(&app, vcx);
    vcx.executor()
        .advance_clock(crate::ui::motion::REVEAL_DURATION);
    app.update(vcx, |_, cx| cx.notify());
    frames(vcx);
    let end = shown(&app, vcx);
    assert!(start > half && half > end, "{start} {half} {end}");
}

/// Pin reordering reckons with the rows as drawn: in the column of pictures
/// there are no tag strips, though the chats have tags.
#[gpui_kit::test]
fn a_pinned_picture_is_dragged_by_its_own_height(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-pin");
    let (app, mut vcx) = narrowed(cx, 1400.);
    let vcx = &mut vcx;
    vcx.update(|window, _| window.activate_window());
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        let folder = r#"{"@type":"updateChatFolders","chat_folders":[{"@type":"chatFolderInfo","id":1,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Work","entities":[]},"animate_custom_emoji":true},"icon":{"@type":"chatFolderIcon","name":"Custom"},"color_id":1,"is_shareable":false,"has_my_invite_links":false}],"main_chat_list_position":0,"are_tags_enabled":true}"#;
        let envelope = quill::telegram::envelope::parse_envelope(folder).expect("folders");
        session.apply(quill::telegram::client::OwnedEnvelope {
            seq: session.last_seq + 1,
            client_id: None,
            envelope,
        });
        let mut ids: Vec<i64> = session
            .chats
            .values()
            .filter(|chat| chat.in_main_list())
            .map(|chat| chat.id.0)
            .collect();
        ids.sort_unstable();
        ids.truncate(2);
        for (order, id) in ids.iter().enumerate() {
            if let Some(chat) = session.chats.get_mut(id) {
                chat.folder_positions.insert(1, Default::default());
                let position = chat.main.get_or_insert_with(Default::default);
                position.is_pinned = true;
                position.order = i64::MAX - order as i64;
            }
        }
        cx.notify();
    });
    app.update(vcx, |app, cx| app.notify_chat_list(cx));
    frames(vcx);
    let pinned = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            app.session().map(|s| s.pinned_chat_ids(false))
        })
        .expect("a session")
    };
    let was = pinned(&app, vcx);
    let row = |vcx: &mut VisualTestContext, id: i64| {
        vcx.update(|window, _| {
            gpui_kit::test::TestWindowExt::find(window, ("chat-row", id as u64)).bounds()
        })
    };
    let [first, second] = [was[0], was[1]].map(|id| row(vcx, id));
    // Past half a row, short of half a row with a tag strip.
    let from = second.center();
    let to = gpui_kit::point(from.x, from.y - first.size.height * 0.6);
    vcx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        gpui_kit::point(from.x, from.y - px(12.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    frames(vcx);
    vcx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    frames(vcx);
    assert_eq!(pinned(&app, vcx), [was[1], was[0]]);
}

/// `demo` in a window, its list dragged down to the pictures.
fn narrow_demo(
    cx: &mut TestAppContext,
    demo: &'static str,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        window.set_test_snapshots_supported(true);
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo))));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, cx| {
        window.activate_window();
        cx.set_reduce_motion(true);
    });
    app.update(&mut vcx, |app, cx| {
        app.frame.restore_columns(None);
        app.frame.window_active.set(true);
        cx.notify();
    });
    frames(&mut vcx);
    drag(&mut vcx, "sidebar-resize-hit", -900.);
    assert!(pictures(&app, &mut vcx));
    (app, vcx)
}

fn wait(vcx: &mut VisualTestContext, seconds: u64) {
    vcx.executor()
        .advance_clock(std::time::Duration::from_secs(seconds));
    frames(vcx);
}

fn row_bounds(vcx: &mut VisualTestContext, id: i64) -> Option<Bounds<Pixels>> {
    vcx.update(|window, _| {
        window
            .try_find(("chat-row", id as u64))
            .map(|row| row.bounds())
    })
}

#[gpui_kit::test]
fn a_lost_connection_is_said_in_the_header(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-connection");
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = narrow_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    wait(vcx, 10);
    app.update(vcx, |app, cx| {
        app.demo_session.as_mut().expect("demo").connection =
            quill::telegram::envelope::ConnectionState::Connecting;
        cx.notify();
    });
    frames(vcx);
    wait(vcx, 10);
    assert!(vcx.debug_bounds("header-connection").is_some());
    assert!(vcx.update(|window, _| window.try_find("connection-pill").is_none()));
}

#[gpui_kit::test]
fn contacts_and_calls_open_the_list_wide(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-menu");
    let (app, mut vcx) = narrow_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    let narrow = shown(&app, vcx);
    for action in [NavigationAction::Calls, NavigationAction::Contacts] {
        app.update_in(vcx, |app, window, cx| app.navigate(action, window, cx));
        frames(vcx);
        assert_eq!(shown(&app, vcx), MIN_SIDEBAR_WIDTH);
    }
    app.update(vcx, |app, cx| app.open_chats_tab(cx));
    frames(vcx);
    assert_eq!(shown(&app, vcx), narrow);
}

/// The narrow rows are shorter than the full ones: a change between them
/// keeps the row at the top, so what was on screen stays there.
#[gpui_kit::test]
fn the_list_keeps_its_place_when_the_rows_change_form(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-place");
    let (app, mut vcx) = narrow_demo(cx, "ready-forum-row-topics");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        crate::ui::demo::add_stress_chats(session, 40);
        app.notify_chat_list(cx);
    });
    frames(vcx);
    app.update(vcx, |app, cx| {
        let mut offset = app.chat_list.scroll.offset();
        offset.y = px(-600.);
        app.chat_list.scroll.set_offset(offset);
        app.notify_chat_list(cx);
    });
    frames(vcx);
    let list = vcx.debug_bounds("chat-list-rows").expect("rows");
    let ids: Vec<i64> = app.read_with(vcx, |app, _| {
        app.chat_list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::ui::chat_row::ChatListItem::Chat { id, .. } => Some(id.0),
                _ => None,
            })
            .collect()
    });
    let chat = ids
        .into_iter()
        .find(|id| row_bounds(vcx, *id).is_some_and(|row| row.top() >= list.top() + px(20.)))
        .expect("a row in view");
    // Where the row stands under the list's top: the same in every form,
    // as the rows that differ in height are all above it.
    let under_top = |vcx: &mut VisualTestContext, when: &str| {
        let list = vcx.debug_bounds("chat-list-rows").expect("rows");
        let row = row_bounds(vcx, chat).unwrap_or_else(|| panic!("{when}: the row is gone"));
        f32::from(row.top() - list.top())
    };
    let was = under_top(vcx, "narrow");
    let on_screen = |vcx: &mut VisualTestContext, when: &str| {
        let now = under_top(vcx, when);
        assert!((now - was).abs() < 8., "{when}: {was} to {now}");
    };
    app.update(vcx, |app, cx| app.enter_select_mode(ChatId(chat), cx));
    frames(vcx);
    assert!(!pictures(&app, vcx));
    on_screen(vcx, "multi-select");
    app.update(vcx, |app, cx| app.exit_select_mode(cx));
    frames(vcx);
    on_screen(vcx, "narrow again");
    app.update_in(vcx, |app, window, cx| app.open_search_ui(window, cx));
    frames(vcx);
    app.update_in(vcx, |app, window, cx| {
        app.set_list_form(ListForm::Full, window, cx);
        app.close_search_ui(window, cx);
    });
    frames(vcx);
    on_screen(vcx, "back from search, full");
}

#[gpui_kit::test]
fn a_pinned_picture_of_a_forum_is_dragged_by_its_own_height(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-pin-forum");
    let (app, mut vcx) = narrow_demo(cx, "ready-forum-row-topics");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        for chat in session.chats.values_mut() {
            if let Some(position) = chat.main.as_mut() {
                position.is_pinned = false;
            }
        }
        for (order, id) in [71_i64, 72].iter().enumerate() {
            let chat = session.chats.get_mut(id).expect("a forum chat");
            let position = chat.main.get_or_insert_with(Default::default);
            position.is_pinned = true;
            position.order = i64::MAX - order as i64;
        }
        app.notify_chat_list(cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| {
        app.session()
            .is_some_and(|s| s.chat_shown_as_forum(ChatId(72)))
    }));
    let pinned = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            app.session().map(|s| s.pinned_chat_ids(false))
        })
        .expect("a session")
    };
    assert_eq!(pinned(&app, vcx), [71, 72]);
    let first = row_bounds(vcx, 71).expect("row");
    let from = row_bounds(vcx, 72).expect("row").center();
    let to = gpui_kit::point(from.x, from.y - first.size.height * 0.6);
    vcx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(
        gpui_kit::point(from.x, from.y - px(12.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    frames(vcx);
    vcx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    frames(vcx);
    assert_eq!(pinned(&app, vcx), [72, 71]);
}

#[gpui_kit::test]
fn a_file_dropped_on_a_picture_attaches_it(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-drop");
    let (app, mut vcx) = narrow_demo(cx, "ready-forum-row-topics");
    let vcx = &mut vcx;
    let dir = quill::scratch::process_dir("quill-drop-on-picture");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("sent.txt");
    let _ = std::fs::write(&path, b"hello");
    let before = app.update(vcx, |app, _| app.pending_attachments().len());
    let at = row_bounds(vcx, 12).expect("its row").center();
    for event in [
        FileDropEvent::Entered {
            position: at,
            paths: ExternalPaths([path].into_iter().collect()),
        },
        FileDropEvent::Pending { position: at },
        FileDropEvent::Submit { position: at },
    ] {
        vcx.update(|window, cx| {
            window.dispatch_event(PlatformInput::FileDrop(event), cx);
        });
        frames(vcx);
    }
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.session().and_then(|s| s.open_chat_id()),
            Some(ChatId(12))
        );
        assert_eq!(app.pending_attachments().len(), before + 1);
    });
}

#[gpui_kit::test]
fn the_agent_mark_asks_before_it_revokes(cx: &mut TestAppContext) {
    use crate::ui::agent_state::{TEST_LOCK, reset_for_test};
    let _guard = quill::locks::lock_or_recover(&TEST_LOCK);
    let _prefs = own_appearance_prefs("quill-pictures-agent");
    let (_app, mut vcx) = narrow_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    reset_for_test(&quill::ids::AccountKey::primary());
    quill::agent::access::set_enabled(true);
    let agent = quill::agent::activity::connect("Claude Code");
    wait(vcx, 1);
    let mark = vcx.debug_bounds("agent-connected").expect("the mark");
    vcx.simulate_click(mark.center(), Modifiers::default());
    frames(vcx);
    assert!(quill::agent::access::enabled(), "a press cuts nobody off");
    drop(agent);
    quill::agent::access::set_enabled(false);
}

#[gpui_kit::test]
fn the_story_trays_focus_moves_to_the_list(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-focus");
    let (app, mut vcx) = narrow_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.stories.strip.focus_story_tray, cx);
        app.notify_sidebar(cx);
    });
    frames(vcx);
    assert!(vcx.update(|window, cx| { app.read(cx).chat_list.focus_chat_list.is_focused(window) }));
}

#[gpui_kit::test]
fn an_empty_list_keeps_its_reason_as_a_mark(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-pictures-empty");
    let (app, mut vcx) = narrow_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    assert!(vcx.debug_bounds("chat-list-empty-mark").is_none());
    app.update(vcx, |app, cx| {
        app.set_chat_list_view(crate::ui::app::ChatListFilter::Archived, None);
        app.notify_chat_list(cx);
    });
    frames(vcx);
    assert!(vcx.debug_bounds("chat-list-empty-mark").is_some());
}

#[test]
fn a_mention_and_a_reaction_share_the_bottom_only_where_both_fit() {
    // The usual picture: both, unless the call mark has the other corner.
    assert!(two_spots_fit(46., 17., 0.));
    assert!(!two_spots_fit(46., 18., 18.));
    assert!(!two_spots_fit(32., 14., 14.));
    assert_eq!(mark_scale(46.), 1.);
    assert!(mark_scale(32.) < 1.);
}
