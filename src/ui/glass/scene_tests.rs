//! Glass in a drawn window: with the look solid no lens is ever painted;
//! with glass effects on, an open menu is exactly one lens, and a steady
//! main window stays inside the budget (at most eight lenses in two
//! bands). Counted from the frame's scene (`Window::rendered_glass`).

use crate::ui::app::QuillApp;
use crate::ui::chat_list_keys::ListRow;
use crate::ui::chat_row::ChatListItem;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, point, px, size};
use quill::glass::{GlassCoverage, GlassLook, Glassiness, Material, Motion};
use quill::ids::ChatId;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot
        .borrow()
        .clone()
        .expect("the window builder fills the slot");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn glass(vcx: &mut VisualTestContext) -> (usize, usize) {
    vcx.update(|window, _| window.rendered_glass())
}

fn set_material(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, material: Material) {
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.material = material);
    });
    frames(vcx);
}

/// The Glassiness slider on `notch`.
fn set_notch(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, notch: Glassiness) {
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.glassiness = GlassCoverage::Notch(notch);
        });
    });
    frames(vcx);
}

fn open_archive_menu(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, _, cx| {
        app.message_ui.menu.open_archive(point(px(40.), px(80.)));
        cx.notify();
    });
    frames(vcx);
}

#[gpui_kit::test]
fn the_solid_look_paints_no_glass(cx: &mut TestAppContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-glass-solid"));
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    set_material(&app, vcx, Material::Solid);
    open_archive_menu(&app, vcx);
    assert_eq!(glass(vcx), (0, 0), "switch off: no lens anywhere");
    let look = vcx.update(|_, cx| crate::ui::glass::look(cx));
    assert!(!look.is_glass());
}

#[gpui_kit::test]
fn an_open_menu_is_one_lens_with_glass_on(cx: &mut TestAppContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-glass-menu"));
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    set_material(&app, vcx, Material::Glass);
    let look = vcx.update(|_, cx| crate::ui::glass::look(cx));
    assert_eq!(look, GlassLook::Glass(Motion::Full));
    let (steady, bands) = glass(vcx);
    assert!(steady <= 8, "steady main window: {steady} lenses");
    assert!(bands <= 2, "steady main window: {bands} bands");
    open_archive_menu(&app, vcx);
    let (with_menu, _) = glass(vcx);
    assert_eq!(with_menu, steady + 1, "the open menu adds one lens");
    set_material(&app, vcx, Material::Solid);
    assert_eq!(glass(vcx), (0, 0), "switching off removes every lens");
}

/// The highlighted chat in the list.
fn highlighted(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<ChatId> {
    app.update(vcx, |app, _| {
        app.chat_list.items.iter().find_map(|item| match item {
            ChatListItem::Chat { id, .. }
                if app.chat_list.keys.list_highlighted(ListRow::Chat(*id)) =>
            {
                Some(*id)
            }
            _ => None,
        })
    })
}

/// Clicks just below `top` (the rows' top edge) and says which chat
/// opened.
fn click_below(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    top: gpui_kit::Bounds<gpui_kit::Pixels>,
) -> Option<ChatId> {
    vcx.simulate_click(
        point(top.left() + px(120.), top.top() + px(3.)),
        gpui_kit::Modifiers::default(),
    );
    frames(vcx);
    app.update(vcx, |app, _| app.session().and_then(|s| s.open_chat_id()))
}

#[gpui_kit::test]
fn the_glass_header_stays_above_the_rows_on_every_tab(cx: &mut TestAppContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-glass-bar"));
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            crate::ui::demo::add_stress_chats(session, 40);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    set_material(&app, vcx, Material::Solid);
    assert!(
        vcx.debug_bounds("chat-list-glass-bar").is_none(),
        "solid: no bar"
    );
    set_notch(&app, vcx, Glassiness::Full);
    set_material(&app, vcx, Material::Glass);
    let Some(bar) = vcx.debug_bounds("chat-list-glass-bar") else {
        panic!("glass on: the header is a glass bar");
    };
    let Some(rows) = vcx.debug_bounds("chat-list-rows") else {
        panic!("the rows are drawn");
    };
    assert!(rows.top() >= bar.bottom(), "the rows start below the bar");
    let first = app.update(vcx, |app, _| {
        app.chat_list.items.iter().find_map(|item| match item {
            ChatListItem::Chat { id, .. } => Some(*id),
            _ => None,
        })
    });
    assert_eq!(click_below(&app, vcx, rows), first);
    // Walking up from the end, the highlight scrolls in at the rows' top,
    // just under the bar.
    app.update_in(vcx, |app, window, cx| app.focus_chat_list(window, cx));
    frames(vcx);
    vcx.simulate_keystrokes("end");
    frames(vcx);
    for _ in 0..30 {
        vcx.simulate_keystrokes("up");
        frames(vcx);
    }
    let Some(target) = highlighted(&app, vcx) else {
        panic!("a row is highlighted");
    };
    assert_eq!(click_below(&app, vcx, rows), Some(target));
    let Some(scrolled) = vcx.debug_bounds("chat-list-rows") else {
        panic!("the rows are drawn");
    };
    assert_eq!(scrolled.origin, rows.origin, "scrolled, the rows stay put");
    // Contacts and Calls keep the same bar at the same place.
    for open in [QuillApp::open_contacts_tab, QuillApp::open_calls_tab] {
        app.update(vcx, open);
        frames(vcx);
        let Some(tab_bar) = vcx.debug_bounds("chat-list-glass-bar") else {
            panic!("every tab has the glass bar");
        };
        assert_eq!(tab_bar.origin, bar.origin, "the bar keeps its place");
    }
}

#[gpui_kit::test]
fn floating_cards_are_glass_only_at_everything_with_the_look_glass(cx: &mut TestAppContext) {
    // Its own appearance file: the layout it saves never reaches the
    // other tests' shared app root.
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-glass-floating"));
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-glass-floating-prefs");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.layout = quill::layout_style::LayoutStyle::Floating;
        });
    });
    set_material(&app, vcx, Material::Solid);
    assert_eq!(glass(vcx), (0, 0), "solid: the cards are opaque");
    set_material(&app, vcx, Material::Glass);
    // The default notch (Menus) keeps the cards solid.
    let (below_cards, _) = glass(vcx);
    set_notch(&app, vcx, Glassiness::Full);
    let (lenses, bands) = glass(vcx);
    assert!(
        lenses >= below_cards + 3,
        "Everything adds the cards: {below_cards} -> {lenses} lenses"
    );
    // The list card and the conversation's two cards, at least.
    assert!(lenses >= 3, "glass on: {lenses} lenses");
    assert!(lenses <= 8, "steady floating window: {lenses} lenses");
    assert!(bands <= 2, "steady floating window: {bands} bands");
    assert!(
        vcx.debug_bounds("chat-list-glass-bar").is_none(),
        "the list card is the glass: no header bar over it"
    );
    set_material(&app, vcx, Material::Solid);
    assert_eq!(glass(vcx), (0, 0), "switching off removes every lens");
}
