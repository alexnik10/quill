//! The gallery's search field: what the panel shows for a query, and that
//! leaving the tab empties both (needs the `demo-capture` feature for
//! gpui-kit's test support).
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::component::input::InputEvent;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use quill::state::{SharedMediaTab, SharedMediaTabStatus};

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-shared-media-search")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let Some(app) = slot.borrow().clone() else {
        panic!("the window opened");
    };
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn frame(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.render_frame(cx));
}

fn seed(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        app.demo_shared_media_search(window, cx);
    });
    frame(vcx);
}

fn type_into_field(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, text: &'static str) {
    app.update_in(vcx, |app, window, cx| {
        if let Some(input) = app.media_search.input() {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        // A programmatic value raises no edit event; hand the text to the
        // handler the field's edit event calls.
        app.shared_media_search_typed(text, cx);
    });
    frame(vcx);
}

fn query(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> String {
    app.read_with(vcx, |app, _| {
        app.session()
            .map(|s| s.media.shared_media.active_query().to_string())
            .unwrap_or_default()
    })
}

fn field_text(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> String {
    app.read_with(vcx, |app, cx| {
        app.media_search
            .input()
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn the_files_tab_shows_its_search_field_and_the_results(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    assert!(vcx.debug_bounds("shared-media-search").is_some());
    assert!(vcx.debug_bounds("shared-media-search-empty").is_none());
    assert_eq!(query(&app, vcx), "report");
    assert_eq!(field_text(&app, vcx), "report");
}

#[gpui_kit::test]
fn a_query_without_results_shows_the_search_empty_state(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    app.update_in(vcx, |app, _, cx| {
        let tab = SharedMediaTab::Files.index();
        if let Some(session) = app.demo_session.as_mut()
            && let Some(state) = session.media.shared_media.tabs.get_mut(tab)
        {
            state.items.clear();
            state.status = SharedMediaTabStatus::Empty;
            state.query = "zzz".into();
        }
        cx.notify();
    });
    frame(vcx);
    assert!(vcx.debug_bounds("shared-media-search-empty").is_some());
    assert!(vcx.debug_bounds("shared-media-search").is_some());
}

#[gpui_kit::test]
fn typing_sets_the_tab_query(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    type_into_field(&app, vcx, "budget");
    assert_eq!(query(&app, vcx), "budget");
}

/// The info panel's media rows change the tab without the tab strip.
#[gpui_kit::test]
fn a_tab_change_from_anywhere_leaves_the_field_empty_and_searches_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    type_into_field(&app, vcx, "budget");
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session
                .media
                .shared_media
                .select_tab_dropping_search(SharedMediaTab::Links);
        }
        // Text typed for Files, arriving after the tab changed.
        app.shared_media_search_typed("budgetx", cx);
        cx.notify();
    });
    frame(vcx);
    assert_eq!(field_text(&app, vcx), "");
    assert_eq!(query(&app, vcx), "");
    let files_query = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.media.shared_media.tab_at(SharedMediaTab::Files))
            .map(|state| state.query.clone())
    });
    assert_eq!(files_query.as_deref(), Some(""));
}

#[gpui_kit::test]
fn a_tab_without_search_has_no_field_and_the_text_is_dropped(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    type_into_field(&app, vcx, "budget");
    app.update_in(vcx, |app, _, cx| {
        app.select_shared_media_tab_ui(SharedMediaTab::Voice, cx);
    });
    frame(vcx);
    assert!(vcx.debug_bounds("shared-media-search").is_none());
    assert_eq!(field_text(&app, vcx), "");
}

fn change_tab_in_state(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, tab: SharedMediaTab) {
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.media.shared_media.select_tab_dropping_search(tab);
        }
        cx.notify();
    });
    frame(vcx);
}

#[gpui_kit::test]
fn an_edit_from_a_replaced_field_is_ignored(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    type_into_field(&app, vcx, "budget");
    let old = app.read_with(vcx, |app, _| {
        app.media_search.input().cloned().expect("the field")
    });
    change_tab_in_state(&app, vcx, SharedMediaTab::Links);
    assert_ne!(
        old.entity_id(),
        app.read_with(vcx, |app, _| app
            .media_search
            .input()
            .map(Entity::entity_id)
            .expect("the field"))
    );
    // The old field still holds "budget"; a late edit from it must not
    // search the tab that is open now.
    vcx.update(|_, cx| {
        old.update(cx, |_, cx| cx.emit(InputEvent::Change));
    });
    frame(vcx);
    assert_eq!(query(&app, vcx), "");
}

#[gpui_kit::test]
fn typing_focus_moves_to_the_new_field_when_the_tab_changes(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    set_links_count(&app, vcx, 24);
    let old = app.read_with(vcx, |app, _| {
        app.media_search.input().cloned().expect("the field")
    });
    vcx.update(|window, cx| old.update(cx, |input, cx| input.focus(window, cx)));
    change_tab_in_state(&app, vcx, SharedMediaTab::Links);
    let focused = vcx.update(|window, cx| {
        app.read(cx)
            .media_search
            .input()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
    });
    assert!(focused, "the cursor follows the user to the new field");
}

fn set_links_count(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, count: i32) {
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut()
            && let Some(chat) = session.open_chat_id()
        {
            session
                .media
                .chat_media_counts
                .entry((chat.0, quill::ids::TopicId::None))
                .or_default()
                .insert(4, count);
        }
        cx.notify();
    });
}

#[gpui_kit::test]
fn a_tab_without_a_drawn_field_takes_no_focus(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    seed(&app, vcx);
    set_links_count(&app, vcx, 3);
    let old = app.read_with(vcx, |app, _| {
        app.media_search.input().cloned().expect("the field")
    });
    vcx.update(|window, cx| old.update(cx, |input, cx| input.focus(window, cx)));
    change_tab_in_state(&app, vcx, SharedMediaTab::Links);
    assert!(vcx.debug_bounds("shared-media-search").is_none());
    let focused = vcx.update(|window, cx| {
        app.read(cx)
            .media_search
            .input()
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
    });
    assert!(
        !focused,
        "a field that is not drawn must not hold the cursor"
    );
}
