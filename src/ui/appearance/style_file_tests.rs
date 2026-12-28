//! A style file through the window: what it sets is drawn, an edit is
//! picked up when the window comes to the front and keeps the place in the
//! lists, and nothing in the file can stop the app.

use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::chat_list_keys::ListRow;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::{ActiveTheme, Root};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use quill::density::Density;
use quill::ids::ChatId;
use quill::style::FILE_LIMIT;
use std::path::PathBuf;

/// A file of this test's own, gone with it.
pub(in crate::ui) struct Named(PathBuf);

impl Named {
    pub(in crate::ui) fn new(test: &str) -> Self {
        let dir = quill::scratch::process_dir(&format!("quill-style-{test}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        Self(dir.join("mine.quill-style"))
    }

    pub(in crate::ui) fn write(&self, body: &str) {
        self.write_bytes(format!("format: 1;\n{body}").as_bytes());
    }

    fn write_bytes(&self, bytes: &[u8]) {
        std::fs::write(&self.0, bytes).expect("write");
    }
}

impl Drop for Named {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

pub(in crate::ui) fn open(
    cx: &mut TestAppContext,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    open_demo(cx, "ready-pin", height)
}

pub(in crate::ui) fn open_demo(
    cx: &mut TestAppContext,
    demo: &str,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-style-ui"));
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named(demo);
    let handle = cx.open_window(size(px(1100.), px(height)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    (app, vcx)
}

pub(in crate::ui) fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

pub(in crate::ui) fn follow(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, file: &Named) {
    let path = file.0.clone();
    app.update(vcx, |app, cx| app.follow_named_file(path, cx));
    frames(vcx);
}

/// Another app in front, then Quill again.
pub(in crate::ui) fn come_back(vcx: &mut VisualTestContext) {
    vcx.deactivate_window();
    frames(vcx);
    vcx.update(|window, _| window.activate_window());
    frames(vcx);
}

pub(in crate::ui) fn bounds(
    vcx: &mut VisualTestContext,
    id: impl Into<gpui_kit::ElementId>,
) -> Bounds<Pixels> {
    let id = id.into();
    vcx.update(|window, _| {
        let target = window.find(id.clone());
        assert!(target.visible(), "{id:?} is not visible");
        target.bounds()
    })
}

pub(in crate::ui) fn chat_row(chat: i64) -> (&'static str, u64) {
    ("chat-row", chat as u64)
}

fn row_height(vcx: &mut VisualTestContext) -> f32 {
    f32::from(bounds(vcx, chat_row(11)).size.height)
}

/// The height the list declared for the row, which the virtual list, the
/// pin drag and the keyboard reckon with.
pub(in crate::ui) fn declared(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> f32 {
    app.read_with(vcx, |app, _| {
        app.chat_list
            .items
            .iter()
            .find(|item| item.list_row() == Some(ListRow::Chat(ChatId(11))))
            .map(|item| f32::from(item.height()))
            .expect("the chat is listed")
    })
}

#[gpui_kit::test]
fn a_file_sets_what_the_window_draws(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-draws");
    let file = Named::new("draws");
    file.write(
        "chat_list.side_padding: 3; sidebar.side_padding: 9; chat_row.height: 70; chat_row.photo: 58;
        header.vertical_padding: 14; composer.height: 46; pinned_bar.height: 49;
        title_bar.height: 40;",
    );
    let (app, mut vcx) = open(cx, 760.);
    let vcx = &mut vcx;
    let header = |vcx: &mut VisualTestContext| {
        let header = vcx.debug_bounds("conversation-header").expect("a header");
        f32::from(header.size.height)
    };
    let composer = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| f32::from(app.slices.window.pill_heights().1))
    };
    let pinned = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            f32::from(app.frame.surfaces.pinned_bar_size.height.get())
        })
    };
    assert_eq!(row_height(vcx), 64.);
    let (header_before, composer_before) = (header(vcx), composer(&app, vcx));
    assert_eq!(pinned(&app, vcx), 55.);

    follow(&app, vcx, &file);
    let window = bounds(vcx, "title-bar");
    assert_eq!(f32::from(window.size.height), 40.);
    assert_eq!(vcx.update(|_, cx| cx.theme().title_bar_height), px(40.));
    let row = bounds(vcx, chat_row(11));
    assert_eq!(f32::from(row.size.height), 70.);
    assert_eq!(declared(&app, vcx), 70.);
    assert_eq!(row.left() - window.left(), px(3.));
    // The rows reach further out than the header over them.
    let menu = bounds(vcx, "main-menu");
    assert_eq!(menu.left() - window.left(), px(9.));
    let list = app.read_with(vcx, |app, _| app.list_width());
    assert!((f32::from(row.size.width) - (f32::from(list) - 6.)).abs() <= 1.);
    app.read_with(vcx, |app, _| assert_eq!(app.shape().chat_row_photo, 58.));
    assert_eq!(header(vcx) - header_before, 12.);
    // 56 before, 46 now.
    assert_eq!(composer(&app, vcx) - composer_before, -10.);
    assert_eq!(pinned(&app, vcx), 49.);

    // Compact is the smaller of the file's value and Classic's Compact.
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.density = Density::Compact);
    });
    frames(vcx);
    assert_eq!(row_height(vcx), 40.);
    assert_eq!(declared(&app, vcx), 40.);
}

#[gpui_kit::test]
fn an_edit_shows_when_the_window_comes_to_the_front(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-edit");
    let file = Named::new("edit");
    file.write("chat_row.height: 70;");
    let (app, mut vcx) = open(cx, 760.);
    let vcx = &mut vcx;
    follow(&app, vcx, &file);
    assert_eq!(row_height(vcx), 70.);

    file.write("chat_row.height: 50;");
    frames(vcx);
    assert_eq!(row_height(vcx), 70., "nobody looked yet");
    come_back(vcx);
    assert_eq!(row_height(vcx), 50.);

    // The same file again is not another style.
    let number = |vcx: &mut VisualTestContext| app.read_with(vcx, |app, _| app.style().number());
    let before = number(vcx);
    come_back(vcx);
    assert_eq!(number(vcx), before);
    // Nor is one that only gained a comment.
    file.write("chat_row.height: 50; // as before");
    come_back(vcx);
    assert_eq!(number(vcx), before);
}

#[gpui_kit::test]
fn a_broken_or_missing_file_keeps_the_last_good_style(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-broken");
    let file = Named::new("broken");
    file.write("chat_row.height: 70;");
    let (app, mut vcx) = open(cx, 760.);
    let vcx = &mut vcx;
    follow(&app, vcx, &file);
    let broken: [&[u8]; 5] = [
        b"",
        b"format: 1;\nchat_row.height: 5",
        b"format: 2; chat_row.height: 50;",
        b"\0\x01\x02\xFF",
        b"chat_row.height: 50;",
    ];
    for bytes in broken {
        file.write_bytes(bytes);
        come_back(vcx);
        assert_eq!(row_height(vcx), 70.);
    }
    std::fs::remove_file(&file.0).expect("removed");
    come_back(vcx);
    assert_eq!(row_height(vcx), 70.);
    // And back.
    file.write("chat_row.height: 50;");
    come_back(vcx);
    assert_eq!(row_height(vcx), 50.);
}

#[gpui_kit::test]
fn the_app_starts_whatever_the_file_is(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-start");
    let file = Named::new("start");
    let (app, mut vcx) = open(cx, 760.);
    let vcx = &mut vcx;
    let folder = Named(file.0.with_file_name("folder").join("inside"));
    std::fs::create_dir_all(&folder.0).expect("dir");
    let mut dice = 7u32;
    let binary: Vec<u8> = (0..50_000)
        .map(|_| {
            dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (dice >> 16) as u8
        })
        .collect();
    let contents: [Option<Vec<u8>>; 4] = [
        None,
        Some(Vec::new()),
        Some(vec![b'a'; FILE_LIMIT * 4]),
        Some(binary),
    ];
    for bytes in contents {
        match bytes {
            None => assert!(!file.0.exists()),
            Some(bytes) => file.write_bytes(&bytes),
        }
        follow(&app, vcx, &file);
        assert_eq!(row_height(vcx), 64.);
        app.read_with(vcx, |app, _| assert!(app.appearance.style.is_none()));
    }
    follow(&app, vcx, &folder);
    assert_eq!(row_height(vcx), 64.);
}

/// The drawn row, the declared row and the shape are one number, whole on
/// the device, at a scale where the file's own number is not.
#[gpui_kit::test]
fn a_row_is_a_whole_number_of_device_pixels_everywhere(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-pixels");
    let file = Named::new("pixels");
    file.write("chat_row.height: 62.3; sidebar.side_padding: 5.1;");
    let (app, mut vcx) = open(cx, 760.);
    let vcx = &mut vcx;
    follow(&app, vcx, &file);
    let scale = vcx.update(|window, _| window.scale_factor());
    let wanted = (62.3 * scale).round() / scale;
    assert!(wanted != 62.3, "the scale {scale} rounds");
    assert_eq!(declared(&app, vcx), wanted);
    assert_eq!(row_height(vcx), wanted);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.shape().chat_row_height, wanted)
    });

    // The interface scale counts.
    crate::ui::interface_zoom::set_initial_zoom(1.);
    app.update(vcx, |app, _| app.slices.window.scale.set(1.25));
    app.read_with(vcx, |app, _| {
        assert_eq!(app.shape().chat_row_height * 1.25, 78.);
        // A second read is the same object, not another one.
        assert!(std::sync::Arc::ptr_eq(&app.shape(), &app.shape()));
    });
}

#[gpui_kit::test]
fn a_new_style_keeps_the_place_in_the_list_and_the_history(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-place");
    let file = Named::new("place");
    file.write("");
    let (app, mut vcx) = open(cx, 420.);
    let vcx = &mut vcx;
    follow(&app, vcx, &file);
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            crate::ui::demo::add_stress_chats(session, 60);
        }
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);
    // A quarter into the twentieth item.
    let (row, offset) = app.read_with(vcx, |app, _| {
        let items = &app.chat_list.items;
        let above: f32 = items.iter().take(19).map(|i| f32::from(i.height())).sum();
        let item = items.get(19).expect("twenty items");
        (item.list_row(), above + f32::from(item.height()) / 4.)
    });
    let Some(ListRow::Chat(chat)) = row else {
        panic!("the twentieth item is a chat: {row:?}");
    };
    app.update(vcx, |app, cx| {
        app.chat_list
            .scroll
            .set_offset(gpui_kit::point(px(0.), px(-offset)));
        // One message up from the end.
        app.history
            .scroller
            .update(cx, |state, cx| state.scroll_by(px(-40.), cx));
    });
    frames(vcx);
    let list_top = |vcx: &mut VisualTestContext| {
        let list = app.read_with(vcx, |app, _| app.chat_list.scroll.bounds());
        let row = bounds(vcx, chat_row(chat.0));
        (list.top() - row.top()) / row.size.height
    };
    let history_top = |vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, cx| {
            app.history.scroller.read(cx).logical_scroll_top().item_ix
        })
    };
    let (list, history) = (list_top(vcx), history_top(vcx));
    assert!((list - 0.25).abs() < 0.01, "{list}");

    file.write("chat_row.height: 90; message.gap: 12; message.run_gap: 20;");
    come_back(vcx);
    assert_eq!(row_height_of(vcx, chat.0), 90.);
    assert!((list_top(vcx) - list).abs() < 0.01, "{}", list_top(vcx));
    assert_eq!(history_top(vcx), history);
}

/// Another scale stands in for a window that went to another monitor: the
/// rows are other whole pixels there, and the list and the history stay
/// where they were read.
#[gpui_kit::test]
fn another_scale_keeps_the_place_in_the_list_and_the_history(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-scale");
    let file = Named::new("scale");
    // 88.5 at 2 and 88.8 at 1.25: a little more in every row above.
    file.write("chat_row.height: 88.7; message.gap: 5.3;");
    let (app, mut vcx) = open(cx, 420.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            crate::ui::demo::add_stress_chats(session, 400);
        }
        app.notify_sidebar(cx);
    });
    follow(&app, vcx, &file);
    // A tenth into the row a long way down.
    let (row, offset) = app.read_with(vcx, |app, _| {
        let items = &app.chat_list.items;
        let above: f32 = items.iter().take(350).map(|i| f32::from(i.height())).sum();
        let item = items.get(350).expect("many items");
        (item.list_row(), above + f32::from(item.height()) / 10.)
    });
    let Some(ListRow::Chat(chat)) = row else {
        panic!("the item is a chat: {row:?}");
    };
    app.update(vcx, |app, cx| {
        app.chat_list
            .scroll
            .set_offset(gpui_kit::point(px(0.), px(-offset)));
        app.history
            .scroller
            .update(cx, |state, cx| state.scroll_by(px(-40.), cx));
    });
    frames(vcx);
    let list_top = |vcx: &mut VisualTestContext| {
        let list = app.read_with(vcx, |app, _| app.chat_list.scroll.bounds());
        let row = bounds(vcx, chat_row(chat.0));
        (list.top() - row.top()) / row.size.height
    };
    let history_top = |vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, cx| {
            app.history.scroller.read(cx).logical_scroll_top().item_ix
        })
    };
    let (list, history) = (list_top(vcx), history_top(vcx));
    assert!((list - 0.1).abs() < 0.02, "{list}");
    let before = declared(&app, vcx);
    for scale in [1.25, 1.5, 2.] {
        vcx.simulate_scale_factor_change(scale);
        frames(vcx);
        let height = declared(&app, vcx);
        assert!((height * scale - (height * scale).round()).abs() < 1e-3);
        let now = list_top(vcx);
        assert!((now - list).abs() < 0.02, "at {scale}: {now} vs {list}");
        assert_eq!(history_top(vcx), history, "at {scale}");
        if scale == 1.25 {
            assert!(height != before, "the rows are of another height");
        }
    }
}

/// A style from a file is no setting: applying one leaves the settings file
/// alone, a damaged one too, which a save would replace with defaults.
#[gpui_kit::test]
fn a_style_from_a_file_saves_no_settings(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-unsaved");
    let settings = QuillApp::appearance_paths()
        .root
        .join("appearance_prefs.json");
    std::fs::create_dir_all(settings.parent().expect("a folder")).expect("dir");
    let damaged = "{ \"density\": \"compact\", ";
    std::fs::write(&settings, damaged).expect("write");
    let file = Named::new("unsaved");
    file.write("chat_row.height: 70;");
    let (app, mut vcx) = open(cx, 760.);
    let vcx = &mut vcx;
    follow(&app, vcx, &file);
    assert_eq!(row_height(vcx), 70.);
    file.write("chat_row.height: 50;");
    come_back(vcx);
    assert_eq!(row_height(vcx), 50.);
    quill::settings::flush_deferred_writes();
    let now = std::fs::read_to_string(&settings).expect("still there");
    assert_eq!(now, damaged);
}

fn row_height_of(vcx: &mut VisualTestContext, chat: i64) -> f32 {
    f32::from(bounds(vcx, chat_row(chat)).size.height)
}
