//! The shared scrollbar (`scroll_bar`), on its own and on one list of each
//! kind, read from what the frame painted and taken with real pointer
//! events (issue 1768).

use super::{ScrollBarred as _, scroll_bar};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{Root, Theme, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement, IntoElement, Modifiers,
    MouseButton, ParentElement, Pixels, Render, ScrollHandle, StatefulInteractiveElement, Styled,
    TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use quill::density::Density;
use quill::layout_style::LayoutStyle;

/// `gpui_kit::init` with the bar's mode chosen by the test, before any
/// frame. The kit's own choice is the system's: Windows starts `Always`, and
/// a bar already shown then fades out on a clock these tests hold still.
pub(in crate::ui) fn init_with_bars(cx: &mut TestAppContext, mode: ScrollbarMode) {
    cx.update(gpui_kit::init);
    cx.update(|cx| Theme::set_scrollbar_mode(mode, cx));
}

/// The bar always shown, so what is painted does not depend on time.
pub(in crate::ui) fn show_bars(vcx: &mut VisualTestContext) {
    vcx.update(|_, cx| Theme::set_scrollbar_mode(ScrollbarMode::Always, cx));
    frames(vcx);
}

pub(in crate::ui) fn bounds(vcx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    vcx.debug_bounds(name).expect(name)
}

pub(in crate::ui) fn frames(vcx: &mut VisualTestContext) {
    for _ in 0..3 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

/// The scrollbar's thumb over `area`: the tallest narrow thing painted in
/// the strip at its right edge.
pub(in crate::ui) fn thumb(
    vcx: &mut VisualTestContext,
    area: Bounds<Pixels>,
) -> Option<Bounds<f32>> {
    vcx.update(|window, _| {
        let scale = window.scale_factor();
        let (left, right) = (f32::from(area.right()) - 24., f32::from(area.right()) + 0.5);
        let (top, bottom) = (f32::from(area.top()) - 0.5, f32::from(area.bottom()) + 0.5);
        window
            .painted_quads()
            .iter()
            .filter(|quad| quad.background.as_solid().is_some_and(|c| c.a > 0.))
            .map(|quad| Bounds {
                origin: point(
                    quad.bounds.origin.x.0 / scale,
                    quad.bounds.origin.y.0 / scale,
                ),
                size: size(
                    quad.bounds.size.width.0 / scale,
                    quad.bounds.size.height.0 / scale,
                ),
            })
            .filter(|b| {
                (2. ..=14.).contains(&b.size.width)
                    && b.size.height >= 20.
                    && b.origin.x >= left
                    && b.origin.x + b.size.width <= right
                    && b.origin.y >= top
                    && b.origin.y + b.size.height <= bottom
            })
            .max_by(|a, b| a.size.height.total_cmp(&b.size.height))
    })
}

/// Take the thumb over `name` and pull it down; it must follow.
pub(in crate::ui) fn drag_scrolls(vcx: &mut VisualTestContext, name: &'static str, case: &str) {
    let area = bounds(vcx, name);
    let before = thumb(vcx, area).unwrap_or_else(|| panic!("{case}: no scrollbar"));
    let at = point(
        px(before.origin.x + before.size.width / 2.),
        px(before.origin.y + before.size.height / 2.),
    );
    let to = point(at.x, at.y + px(40.));
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(area.center(), None, Modifiers::default());
    frames(vcx);
    let after = thumb(vcx, area).unwrap_or_else(|| panic!("{case}: the bar went"));
    assert!(
        // A page that only just runs over leaves the thumb little room.
        after.origin.y > before.origin.y + 4.,
        "{case}: dragged from {} to {}",
        before.origin.y,
        after.origin.y
    );
    assert_eq!(bounds(vcx, name), area, "{case}: the area stays put");
}

/// A padded box of rows, at most 200 high, with or without the bar.
struct Rows {
    rows: usize,
    barred: bool,
    pad: f32,
    scroll: ScrollHandle,
    clicked: Option<usize>,
}

impl Render for Rows {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |ix: usize, cx: &mut Context<Self>| {
            div()
                .id(("row", ix))
                .debug_selector(move || format!("row-{ix}"))
                .h(px(20.))
                .flex_none()
                .on_click(cx.listener(move |this, _, _, _| this.clicked = Some(ix)))
        };
        let area = div()
            .id("area")
            .debug_selector(|| "area".into())
            .w(px(200.))
            .max_h(px(200.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(self.pad))
            .overflow_y_scroll();
        let count = self.rows;
        if self.barred {
            // The bar is asked for before the rows are in: it still lies
            // over them.
            let mut area = area.scrollbar_for(&self.scroll);
            for ix in 0..count {
                area = area.child(row(ix, cx));
            }
            area.into_any_element()
        } else {
            let mut area = area.track_scroll(&self.scroll);
            for ix in 0..count {
                area = area.child(row(ix, cx));
            }
            area.into_any_element()
        }
    }
}

fn rows(cx: &mut TestAppContext, rows: usize, barred: bool) -> (Entity<Rows>, VisualTestContext) {
    rows_in(cx, ScrollbarMode::Always, rows, barred)
}

fn rows_in(
    cx: &mut TestAppContext,
    mode: ScrollbarMode,
    rows: usize,
    barred: bool,
) -> (Entity<Rows>, VisualTestContext) {
    init_with_bars(cx, mode);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(400.), px(400.)), move |window, cx| {
        let view = cx.new(|_| Rows {
            rows,
            barred,
            pad: 20.,
            scroll: ScrollHandle::new(),
            clicked: None,
        });
        *slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view: Entity<Rows> = slot.borrow().clone().expect("view");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (view, vcx)
}

/// The box, its first row, and how far it can scroll.
fn layout(
    view: &Entity<Rows>,
    vcx: &mut VisualTestContext,
) -> (Bounds<Pixels>, Bounds<Pixels>, f32) {
    let max = view.read_with(vcx, |view, _| f32::from(view.scroll.max_offset().y));
    (bounds(vcx, "area"), bounds(vcx, "row-0"), max)
}

#[gpui_kit::test]
fn the_bar_changes_no_layout(cx: &mut TestAppContext) {
    for count in [3, 40] {
        let (plain, mut vcx) = rows(cx, count, false);
        let want = layout(&plain, &mut vcx);
        let (barred, mut vcx) = rows(cx, count, true);
        show_bars(&mut vcx);
        assert_eq!(layout(&barred, &mut vcx), want, "{count} rows");
    }
}

#[gpui_kit::test]
fn it_shows_only_when_the_content_does_not_fit(cx: &mut TestAppContext) {
    // Seven rows, their gaps and the padding take 192 of the 200; an eighth
    // runs over.
    for (count, long) in [(3, false), (7, false), (8, true), (40, true)] {
        let (view, mut vcx) = rows(cx, count, true);
        show_bars(&mut vcx);
        let area = bounds(&mut vcx, "area");
        assert_eq!(thumb(&mut vcx, area).is_some(), long, "{count} rows");
        let max = view.read_with(&vcx, |view, _| f32::from(view.scroll.max_offset().y));
        assert_eq!(max > 0., long, "{count} rows: room to scroll {max}");
    }
}

#[gpui_kit::test]
fn it_drags_and_leaves_the_rows_to_the_pointer(cx: &mut TestAppContext) {
    let (view, mut vcx) = rows(cx, 40, true);
    let vcx = &mut vcx;
    show_bars(vcx);
    drag_scrolls(vcx, "area", "the box");
    view.read_with(vcx, |view, _| assert_eq!(view.clicked, None));
    view.update(vcx, |view, cx| {
        view.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    });
    frames(vcx);
    let row = bounds(vcx, "row-1");
    vcx.simulate_click(
        point(row.right() - px(3.), row.center().y),
        Modifiers::default(),
    );
    frames(vcx);
    view.read_with(vcx, |view, _| assert_eq!(view.clicked, Some(1)));
}

/// A row that reaches under the bar keeps its clicks while the bar is not
/// showing.
#[gpui_kit::test]
fn a_hidden_bar_takes_no_click(cx: &mut TestAppContext) {
    let (view, mut vcx) = rows_in(cx, ScrollbarMode::Scrolling, 40, true);
    let vcx = &mut vcx;
    let area = bounds(vcx, "area");
    assert_eq!(thumb(vcx, area), None, "nothing scrolled: no bar");
    // Rows to the very edge, under where the track would be.
    view.update(vcx, |view, cx| {
        view.pad = 0.;
        cx.notify();
    });
    frames(vcx);
    let row = bounds(vcx, "row-1");
    assert_eq!(row.right(), area.right());
    vcx.simulate_click(
        point(row.right() - px(4.), row.center().y),
        Modifiers::default(),
    );
    frames(vcx);
    view.read_with(vcx, |view, _| assert_eq!(view.clicked, Some(1)));
}

/// A bar beside a list draws over the list's own viewport wherever it is
/// put.
#[gpui_kit::test]
fn a_bar_put_beside_draws_over_its_list(cx: &mut TestAppContext) {
    struct Beside(ScrollHandle);
    impl Render for Beside {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().h(px(30.)))
                .child(
                    div()
                        .id("list")
                        .debug_selector(|| "list".into())
                        .w(px(150.))
                        .h(px(120.))
                        .overflow_y_scroll()
                        .track_scroll(&self.0)
                        .child(div().h(px(600.))),
                )
                .child(div().h(px(30.)))
                .child(scroll_bar(&self.0))
        }
    }
    init_with_bars(cx, ScrollbarMode::Always);
    let handle = cx.open_window(size(px(400.), px(400.)), |window, cx| {
        let view = cx.new(|_| Beside(ScrollHandle::new()));
        Root::new(view, window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    show_bars(&mut vcx);
    drag_scrolls(&mut vcx, "list", "beside");
}

fn open(cx: &mut TestAppContext, demo: &'static str) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir("quill-scroll-bar-kinds");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    init_with_bars(cx, ScrollbarMode::Always);
    cx.update(crate::ui::bind_keys);
    // A dialog enters on the wall clock.
    cx.update(|cx| cx.set_reduce_motion(true));
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo))));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (app, vcx)
}

/// Both layouts, a wide window and a 380 wide compact one.
const LOOKS: [(LayoutStyle, f32, Density); 4] = [
    (LayoutStyle::Classic, 1100., Density::Standard),
    (LayoutStyle::Floating, 1100., Density::Standard),
    (LayoutStyle::Classic, 380., Density::Compact),
    (LayoutStyle::Floating, 380., Density::Compact),
];

fn dress(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    (layout, width, density): (LayoutStyle, f32, Density),
    height: f32,
) {
    vcx.simulate_resize(size(px(width), px(height)));
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |a| {
            a.layout = layout;
            a.density = density;
        });
    });
    show_bars(vcx);
}

/// In a kit dialog, whose painting the test hook does not list: take the
/// thumb where it starts and pull; the rows must move up under it.
fn drag_in_dialog(vcx: &mut VisualTestContext, area: &'static str, row: &'static str, case: &str) {
    let list = bounds(vcx, area);
    let before = bounds(vcx, row).top();
    let at = point(list.right() - px(5.), list.top() + px(10.));
    let to = point(at.x, at.y + px(40.));
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    frames(vcx);
    vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    frames(vcx);
    let after = bounds(vcx, row).top();
    assert!(after < before - px(20.), "{case}: {before:?} to {after:?}");
    assert_eq!(bounds(vcx, area), list, "{case}: the list stays put");
}

fn leak(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn dialog_up(vcx: &mut VisualTestContext) -> bool {
    vcx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui_kit::test]
fn the_forward_box(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bar-forward");
    for look in LOOKS {
        let (app, mut vcx) = open(cx, "ready-forward-box");
        let vcx = &mut vcx;
        dress(&app, vcx, look, 600.);
        let case = format!("{look:?}");
        let first = app.read_with(vcx, |app, _| {
            app.chooser_rows("").first().expect("a chat").id.0
        });
        let row = leak(format!("chooser-row-{first}"));
        drag_in_dialog(vcx, "forward-dest-list", row, &case);
        assert!(dialog_up(vcx), "{case}: the drag keeps the box");
        // A click on the bar's track, not on the thumb.
        let list = bounds(vcx, "forward-dest-list");
        vcx.simulate_click(
            point(list.right() - px(5.), list.bottom() - px(3.)),
            Modifiers::default(),
        );
        frames(vcx);
        assert!(dialog_up(vcx), "{case}: a click on the bar keeps the box");
    }
}

#[gpui_kit::test]
fn the_country_box(cx: &mut TestAppContext) {
    use crate::ui::country_box::CountryHost;
    let _prefs = own_appearance_prefs("quill-bar-country");
    for look in LOOKS {
        let (app, mut vcx) = open(cx, "ready-country-payment");
        let vcx = &mut vcx;
        dress(&app, vcx, look, 800.);
        app.update_in(vcx, |app, window, cx| {
            app.open_country_box(CountryHost::Payment, window, cx)
        });
        frames(vcx);
        let case = format!("{look:?}");
        let first = app.read_with(vcx, |app, _| {
            let countries = app.country_box_countries();
            quill::phone::search_countries(&countries, "")
                .first()
                .expect("a country")
                .iso
                .clone()
        });
        let row = leak(format!("country-row-{first}"));
        drag_in_dialog(vcx, "country-list", row, &case);
        assert!(dialog_up(vcx), "{case}");
    }
}

#[gpui_kit::test]
fn the_members_side_panel(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bar-members");
    for look in LOOKS {
        let (app, mut vcx) = open(cx, "ready-info-group");
        let vcx = &mut vcx;
        dress(&app, vcx, look, 420.);
        drag_scrolls(vcx, "info-panel-body", &format!("{look:?}"));
    }
}

#[gpui_kit::test]
fn the_sticker_panel(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bar-stickers");
    for look in LOOKS {
        let (app, mut vcx) = open(cx, "ready-stickers");
        let vcx = &mut vcx;
        dress(&app, vcx, look, 800.);
        app.update(vcx, |app, cx| {
            app.open_media_panel(crate::ui::media_panel::PanelTab::Emoji, cx)
        });
        frames(vcx);
        let panel = vcx.update(|window, _| window.find("media-panel").bounds());
        let case = format!("{look:?}");
        let before = thumb(vcx, panel).unwrap_or_else(|| panic!("{case}: no scrollbar"));
        let at = point(
            px(before.origin.x + before.size.width / 2.),
            px(before.origin.y + before.size.height / 2.),
        );
        vcx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        let to = point(at.x, at.y + px(60.));
        vcx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        frames(vcx);
        vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        frames(vcx);
        let after = thumb(vcx, panel).unwrap_or_else(|| panic!("{case}: the bar went"));
        assert!(
            after.origin.y > before.origin.y + 4.,
            "{case}: {before:?} {after:?}"
        );
        assert!(
            app.read_with(vcx, |app, _| app.pickers.media_panel.is_open()),
            "{case}: the panel stays"
        );
    }
}

/// The keys walk the chat list; the row they reach is scrolled into view,
/// and the bar follows.
#[gpui_kit::test]
fn the_chat_lists_selection_still_scrolls_into_view(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bar-chat-list");
    let (app, mut vcx) = open(cx, "ready-forward-box");
    let vcx = &mut vcx;
    vcx.update(|window, cx| window.close_all_dialogs(cx));
    app.update_in(vcx, |app, window, cx| app.close_forward_picker(window, cx));
    dress(&app, vcx, LOOKS[0], 300.);
    app.update_in(vcx, |app, window, cx| {
        window.focus(&app.chat_list.focus_chat_list.clone(), cx)
    });
    frames(vcx);
    let area = bounds(vcx, "chat-list-rows");
    let before = thumb(vcx, area).expect("a bar");
    for _ in 0..12 {
        vcx.simulate_keystrokes("down");
    }
    frames(vcx);
    let after = thumb(vcx, area).expect("a bar");
    assert!(after.origin.y > before.origin.y, "{before:?} {after:?}");
}

/// Two areas made by one function under one parent: a long one and one that
/// fits. The long one's id can change.
struct Pair {
    long_id: &'static str,
}

fn area(id: &'static str, tag: &'static str, rows: usize) -> impl IntoElement {
    let mut area = div()
        .id(id)
        .debug_selector(move || format!("{tag}-area"))
        .w(px(200.))
        .h(px(100.))
        .overflow_y_scroll()
        .with_scrollbar();
    for ix in 0..rows {
        area = area.child(
            div()
                .debug_selector(move || format!("{tag}-row-{ix}"))
                .h(px(20.))
                .flex_none(),
        );
    }
    area
}

impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(area(self.long_id, "long", 40))
            .child(area("short", "short", 3))
    }
}

fn pair(cx: &mut TestAppContext) -> (Entity<Pair>, VisualTestContext) {
    init_with_bars(cx, ScrollbarMode::Always);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(400.), px(400.)), move |window, cx| {
        let view = cx.new(|_| Pair { long_id: "first" });
        *slot_in.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view: Entity<Pair> = slot.borrow().clone().expect("view");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    show_bars(&mut vcx);
    (view, vcx)
}

fn top(vcx: &mut VisualTestContext, name: &'static str) -> f32 {
    f32::from(bounds(vcx, name).origin.y)
}

#[gpui_kit::test]
fn two_areas_from_one_place_scroll_on_their_own(cx: &mut TestAppContext) {
    let (_, mut vcx) = pair(cx);
    let (long, short) = (top(&mut vcx, "long-row-0"), top(&mut vcx, "short-row-0"));
    drag_scrolls(&mut vcx, "long-area", "the long one of two");
    assert!(top(&mut vcx, "long-row-0") < long, "the long one moved");
    assert_eq!(top(&mut vcx, "short-row-0"), short, "the other stayed");
}

#[gpui_kit::test]
fn an_area_with_a_new_id_starts_at_the_top(cx: &mut TestAppContext) {
    let (view, mut vcx) = pair(cx);
    let start = top(&mut vcx, "long-row-0");
    drag_scrolls(&mut vcx, "long-area", "before the id changes");
    view.update(&mut vcx, |view, cx| {
        view.long_id = "second";
        cx.notify();
    });
    frames(&mut vcx);
    assert_eq!(top(&mut vcx, "long-row-0"), start);
}

#[gpui_kit::test]
fn a_shown_bar_takes_presses_on_its_thumb_only(cx: &mut TestAppContext) {
    let (view, mut vcx) = rows(cx, 40, true);
    view.update(&mut vcx, |view, cx| {
        view.pad = 0.;
        cx.notify();
    });
    show_bars(&mut vcx);
    let area = bounds(&mut vcx, "area");
    let bar = thumb(&mut vcx, area).expect("shown");
    // The last row wholly in view, well under the thumb, at its very end.
    let row = bounds(&mut vcx, "row-8");
    assert!(f32::from(row.center().y) > bar.origin.y + bar.size.height);
    let at = point(area.right() - px(3.), row.center().y);
    vcx.simulate_mouse_move(at, None, Modifiers::default());
    frames(&mut vcx);
    vcx.simulate_click(at, Modifiers::default());
    frames(&mut vcx);
    assert_eq!(view.read_with(&vcx, |view, _| view.clicked), Some(8));
    let offset = view.read_with(&vcx, |view, _| view.scroll.offset().y);
    assert_eq!(offset, px(0.), "the list did not jump");
    drag_scrolls(&mut vcx, "area", "the thumb");
}

/// The Contacts letters lie along the list's right edge and take their own
/// presses: the bar stands left of them.
#[gpui_kit::test]
fn the_contacts_letters_keep_their_edge(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-bar-contacts");
    let (app, mut vcx) = open(cx, "ready-chat-row-marks");
    let vcx = &mut vcx;
    vcx.simulate_resize(size(px(1100.), px(360.)));
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let ids: Vec<i64> = (9001..9015).collect();
            for (n, (id, letter)) in ids.iter().zip('A'..).enumerate() {
                let json = format!(
                    r#"{{"@type":"updateUser","user":{{"@type":"user","id":{id},"first_name":"{letter}ddie","last_name":"","phone_number":"","status":{{"@type":"userStatusRecently"}},"is_contact":true,"type":{{"@type":"userTypeRegular"}}}}}}"#
                );
                let envelope = quill::telegram::envelope::parse_envelope(&json).expect("a user");
                session.apply(quill::telegram::client::OwnedEnvelope {
                    seq: 80_000 + n as u64,
                    client_id: None,
                    envelope,
                });
            }
            session.users_state.contacts = quill::state::fetch::Fetch::Ready(ids);
        }
        app.chat_list.global.contacts_sort = quill::contacts_index::SortMode::Alphabet;
        app.chat_list.tab = crate::ui::chat_list_state::SidebarTab::Contacts;
        cx.notify();
    });
    show_bars(vcx);
    assert!(
        vcx.debug_bounds("contacts-index").is_some(),
        "letters shown"
    );
    let list = bounds(vcx, "contacts-scroll");
    let mut left_of = list;
    left_of.size.width -= px(quill::contacts_index::BAR_WIDTH);
    let bar = thumb(vcx, left_of).expect("a bar left of the letters");
    let edge = f32::from(left_of.right()) + 0.5;
    assert!(bar.origin.x + bar.size.width <= edge, "{bar:?} past {edge}");
}
