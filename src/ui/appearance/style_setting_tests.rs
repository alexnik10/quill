//! Styles through Settings: import, choose, notes, removal, starting with
//! Classic and what is left at the next start, in the drawn window.

use super::style_file::Said;
use super::style_store::StyleWork;
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::density::Density;
use quill::layout_style::LayoutStyle;
use quill::settings_catalog::Page;
use quill::style::Refused;
use quill::style::start::StartWith;
use quill::style::store;
use std::path::PathBuf;

const BASES: [(&str, LayoutStyle); 2] = [
    ("classic", LayoutStyle::Classic),
    ("floating", LayoutStyle::Floating),
];

/// A window with Settings › Appearance open.
fn open(cx: &mut TestAppContext, width: f32) -> (Entity<QuillApp>, VisualTestContext) {
    quill::settings::use_isolated_app_root(quill::scratch::process_dir("quill-style-setting"));
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    crate::ui::interface_zoom::set_initial_zoom(1.);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(
        size(px(width), px(if width < 600. { 9000. } else { 3200. })),
        move |window, cx| {
            let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
            *slot_in.borrow_mut() = Some(view.clone());
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        },
    );
    let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    app.update(&mut vcx, |app, cx| {
        app.open_settings(Some(Page::Appearance), cx);
    });
    frames(&mut vcx);
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

/// A file outside Quill's folder.
fn file(test: &str, body: &str) -> PathBuf {
    let dir = quill::scratch::process_dir(&format!("quill-style-in-{test}"));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("in.quill-style");
    std::fs::write(&path, format!("format: 1;\n{body}")).expect("written");
    path
}

fn press(vcx: &mut VisualTestContext, id: &'static str) {
    vcx.update(|window, cx| window.click(id, cx));
    frames(vcx);
}

/// Press Import and choose `path` in the system's dialog.
fn import(vcx: &mut VisualTestContext, path: PathBuf) {
    press(vcx, "style-import");
    vcx.simulate_path_prompt_response(|_| Some(vec![path]));
    frames(vcx);
}

fn click(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx.debug_bounds(selector).expect(selector);
    vcx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
    frames(vcx);
}

fn row_height(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> f32 {
    app.read_with(vcx, |app, _| app.shape().chat_row_height)
}

fn chosen(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (Option<String>, LayoutStyle) {
    app.read_with(vcx, |app, _| {
        (app.appearance.style_name.clone(), app.appearance.layout)
    })
}

/// What another start of Quill finds stored.
fn stored() -> (Option<String>, LayoutStyle) {
    let prefs = QuillApp::load_appearance();
    (prefs.style_name, prefs.layout)
}

fn failed(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<String> {
    app.read_with(vcx, |app, _| match &app.preferences.styles.work {
        StyleWork::Failed(why) => Some(why.to_string()),
        _ => None,
    })
}

#[gpui_kit::test]
fn an_imported_style_is_chosen_drawn_and_removed_on_both_bases(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-import");
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    for (base, layout) in BASES {
        let source = file(
            &format!("import-{base}"),
            &format!("name: \"Flat\"; base: {base}; chat_row.height: 90;"),
        );
        import(vcx, source.clone());
        assert_eq!(chosen(&app, vcx), (Some("Flat".into()), layout));
        assert_eq!(stored(), (Some("Flat".into()), layout));
        assert_eq!(row_height(&app, vcx), 90.);
        assert!(vcx.debug_bounds("style-option-Flat").is_some());

        // To a built-in layout and back.
        click(vcx, "layout-option-classic");
        assert_eq!(chosen(&app, vcx), (None, LayoutStyle::Classic));
        assert_eq!(row_height(&app, vcx), 64.);
        click(vcx, "style-option-Flat");
        assert_eq!(chosen(&app, vcx), (Some("Flat".into()), layout));
        assert_eq!(row_height(&app, vcx), 90.);

        // Asked first; Cancel keeps it.
        press(vcx, "style-remove");
        press(vcx, "confirm-box-cancel");
        assert_eq!(chosen(&app, vcx).0.as_deref(), Some("Flat"));
        press(vcx, "style-remove");
        press(vcx, "confirm-box-ok");
        assert_eq!(chosen(&app, vcx), (None, layout));
        assert_eq!(stored(), (None, layout));
        let rows = quill::style::built_in(layout.widest_look(), Density::Standard);
        assert_eq!(row_height(&app, vcx), rows.chat_row_height);
        assert!(vcx.debug_bounds("style-option-Flat").is_none());
        assert!(source.exists(), "the file it came from stays");
    }
}

#[gpui_kit::test]
fn a_refused_file_changes_nothing_and_says_why(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-refused");
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    let source = file("refused", "name: \"Broken\"; chat_row.height 90;");
    import(vcx, source);
    let why = failed(&app, vcx).expect("a reason");
    assert!(
        why.contains("in.quill-style") && why.contains("line 2"),
        "{why}"
    );
    assert!(vcx.debug_bounds("style-failed").is_some());
    assert_eq!(chosen(&app, vcx), (None, LayoutStyle::Classic));
    assert!(store::list(&QuillApp::styles_folder()).is_empty());

    // The dialog dismissed: nothing at all, and the old reason goes.
    press(vcx, "style-import");
    vcx.simulate_path_prompt_response(|_| None);
    frames(vcx);
    assert_eq!(failed(&app, vcx), None);
    assert_eq!(chosen(&app, vcx), (None, LayoutStyle::Classic));

    // A folder that takes no file.
    std::fs::write(QuillApp::styles_folder(), "").expect("in the way");
    import(vcx, file("refused", "name: \"Good\";"));
    assert!(failed(&app, vcx).is_some());
    assert_eq!(chosen(&app, vcx), (None, LayoutStyle::Classic));
}

#[gpui_kit::test]
fn many_notes_stand_in_a_box_that_scrolls(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-notes");
    let (app, mut vcx) = open(cx, 380.);
    let vcx = &mut vcx;
    for density in [Density::Standard, Density::Compact] {
        app.update(vcx, |app, cx| {
            app.set_appearance(cx, |appearance| appearance.density = density);
        });
        import(vcx, file("notes", "name: \"One\"; not.known: 1;"));
        let one = vcx.debug_bounds("style-notes").expect("a note");
        let body: String = (0..200).map(|n| format!("not.known{n}: 1;\n")).collect();
        import(vcx, file("notes", &format!("name: \"Many\";\n{body}")));
        let many = vcx.debug_bounds("style-notes").expect("notes");
        assert!(one.size.height < many.size.height);
        assert!(many.size.height <= px(133.), "{many:?}");
        assert!(many.right() <= px(380.), "{many:?}");
        let tile = vcx.debug_bounds("layout-option-classic").expect("a tile");
        assert!(tile.right() <= px(380.), "{tile:?}");
        // A file without notes has no box.
        import(vcx, file("notes", "name: \"None\";"));
        assert!(vcx.debug_bounds("style-notes").is_none());
    }
}

#[gpui_kit::test]
fn an_edited_file_is_taken_without_a_second_import(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-edit");
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    import(vcx, file("edit", "name: \"Mine\"; chat_row.height: 90;"));
    let kept = store::path(&QuillApp::styles_folder(), "Mine");
    let edit = |vcx: &mut VisualTestContext, text: &str| {
        std::fs::write(&kept, text).expect("written");
        vcx.deactivate_window();
        frames(vcx);
        vcx.update(|window, _| window.activate_window());
        frames(vcx);
    };
    edit(vcx, "format: 1; name: \"Mine\"; chat_row.height: 100;");
    assert_eq!(row_height(&app, vcx), 100.);
    assert_eq!(store::list(&QuillApp::styles_folder()).len(), 1);
    // Half written: the last good one stays, with the reason.
    edit(vcx, "format: 1; chat_row.height");
    assert_eq!(row_height(&app, vcx), 100.);
    assert!(vcx.debug_bounds("style-refused").is_some());
    // The other base: what is stored under the style goes with it.
    edit(vcx, "format: 1; base: floating; chat_row.height: 90;");
    assert_eq!(row_height(&app, vcx), 90.);
    assert_eq!(stored(), (Some("Mine".into()), LayoutStyle::Floating));
    assert!(vcx.debug_bounds("style-refused").is_none());
}

#[gpui_kit::test]
fn a_new_style_begins_as_its_layout(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-new");
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    for (id, layout, name) in [
        ("style-new-classic", LayoutStyle::Classic, "My style"),
        ("style-new-floating", LayoutStyle::Floating, "My style 2"),
    ] {
        press(vcx, id);
        assert_eq!(chosen(&app, vcx), (Some(name.into()), layout));
        let same = quill::style::built_in(layout.widest_look(), Density::Standard);
        app.read_with(vcx, |app, _| {
            assert_eq!(app.shape(), *same);
            assert_eq!(app.style_said(), Some(&Said::Notes(Vec::new())));
        });
        let path = store::path(&QuillApp::styles_folder(), name);
        let text = std::fs::read_to_string(path).expect("a file");
        assert!(text.contains(&format!("name: \"{name}\";")), "{text:.200}");
    }
}

/// Everything a start can find instead of the chosen file: the layout under
/// it, a note, and the choice still stored.
#[gpui_kit::test]
fn a_file_that_cannot_be_used_at_start_leaves_its_base(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-start");
    let folder = QuillApp::styles_folder();
    std::fs::create_dir_all(&folder).expect("dir");
    for (name, text) in [
        ("Damaged", "format: 1; chat_row.height"),
        ("Newer", "format: 2;"),
        ("Binary", "format: 1;\0"),
    ] {
        std::fs::write(store::path(&folder, name), text).expect("written");
    }
    let mut prefs = quill::settings::AppearancePrefs {
        layout: LayoutStyle::Floating,
        style_name: Some("Gone".into()),
        ..Default::default()
    };
    quill::settings::save_appearance_prefs(&QuillApp::appearance_paths(), &prefs);
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    for name in ["Gone", "Damaged", "Newer", "Binary"] {
        if name != "Gone" {
            prefs.style_name = Some(name.into());
            app.update(vcx, |app, cx| app.choose_style(name.into(), cx));
            frames(vcx);
        }
        assert_eq!(row_height(&app, vcx), 72., "{name}: Floating's rows");
        app.read_with(vcx, |app, _| match (name, app.style_said()) {
            ("Gone", Some(Said::Refused(Refused::Gone)))
            | ("Damaged", Some(Said::Refused(Refused::Syntax { .. })))
            | ("Newer", Some(Said::Refused(Refused::NewerFormat)))
            | ("Binary", Some(Said::Refused(Refused::NotText))) => {}
            (_, said) => panic!("{name}: {said:?}"),
        });
        assert!(vcx.debug_bounds("style-refused").is_some(), "{name}");
        assert_eq!(stored(), (Some(name.into()), LayoutStyle::Floating));
    }
    // Any other setting keeps the choice.
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| appearance.font_size_px = 16);
    });
    assert_eq!(stored().0.as_deref(), Some("Binary"));
    // The file is back: it counts again.
    std::fs::write(
        store::path(&folder, "Binary"),
        "format: 1; chat_row.height: 90;",
    )
    .expect("written");
    quill::wake::STYLE_FILE.poke();
    frames(vcx);
    assert_eq!(row_height(&app, vcx), 90.);
}

#[gpui_kit::test]
fn the_variable_wins_and_the_choice_waits(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-variable");
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    import(
        vcx,
        file("variable", "name: \"Chosen\"; chat_row.height: 90;"),
    );
    let named = file("variable-named", "chat_row.height: 100; not.known: 1;");
    app.update(vcx, |app, cx| app.follow_named_file(named, cx));
    frames(vcx);
    assert_eq!(row_height(&app, vcx), 100.);
    assert!(vcx.debug_bounds("style-variable").is_some());
    assert!(vcx.debug_bounds("style-notes").is_some());
    assert_eq!(stored().0.as_deref(), Some("Chosen"));
    // Another choice is stored and changes nothing on screen.
    click(vcx, "layout-option-floating");
    assert_eq!(stored(), (None, LayoutStyle::Floating));
    assert_eq!(row_height(&app, vcx), 100.);
    app.update(vcx, |app, cx| {
        app.preferences.styles.named = None;
        app.set_appearance(cx, |_| {});
    });
    frames(vcx);
    assert_eq!(row_height(&app, vcx), 72.);
    assert!(vcx.debug_bounds("style-variable").is_none());
}

#[gpui_kit::test]
fn started_with_classic_the_choice_stays_stored(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-classic");
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    import(
        vcx,
        file(
            "classic",
            "name: \"Wild\"; base: floating; chat_row.height: 90;",
        ),
    );
    let classic = |vcx: &mut VisualTestContext| {
        app.update(vcx, |app, cx| app.start_with_classic(cx));
        frames(vcx);
        assert_eq!(row_height(&app, vcx), 64.);
        app.read_with(vcx, |app, _| {
            assert_eq!(app.layout_choice(), LayoutStyle::Classic);
        });
        assert_eq!(stored(), (Some("Wild".into()), LayoutStyle::Floating));
        assert!(vcx.debug_bounds("style-started-with-classic").is_some());
    };
    classic(vcx);
    press(vcx, "style-use-again");
    assert_eq!(row_height(&app, vcx), 90.);
    assert!(vcx.debug_bounds("style-started-with-classic").is_none());
    // Its tile does the same.
    classic(vcx);
    click(vcx, "style-option-Wild");
    assert_eq!(row_height(&app, vcx), 90.);
    // Or Classic for good.
    classic(vcx);
    press(vcx, "style-stay-classic");
    assert_eq!(stored(), (None, LayoutStyle::Classic));
    assert!(vcx.debug_bounds("style-started-with-classic").is_none());
    app.read_with(vcx, |app, _| {
        assert_eq!(app.appearance.start_with, StartWith::Stored);
    });
}

/// Choosing another tile meanwhile stops neither the dialog that is open nor
/// a removal that was confirmed.
#[gpui_kit::test]
fn another_choice_leaves_a_dialog_and_a_removal_alone(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-meanwhile");
    let (app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    import(vcx, file("meanwhile", "name: \"First\";"));
    press(vcx, "style-import");
    click(vcx, "layout-option-floating");
    click(vcx, "style-option-First");
    let second = file("meanwhile", "name: \"Second\";");
    vcx.simulate_path_prompt_response(|_| Some(vec![second]));
    frames(vcx);
    assert_eq!(chosen(&app, vcx).0.as_deref(), Some("Second"));

    // Confirmed, and another tile pressed before the file is gone.
    app.update(vcx, |app, cx| {
        app.ask_remove_style("Second".into(), cx);
        app.remove_style(cx);
        app.choose_style("First".into(), cx);
        app.choose_layout(LayoutStyle::Floating, cx);
    });
    frames(vcx);
    let left = store::list(&QuillApp::styles_folder());
    let left: Vec<&str> = left.iter().map(|style| style.name.as_str()).collect();
    assert_eq!(left, ["First"]);
    assert!(vcx.debug_bounds("style-option-Second").is_none());
    assert_eq!(chosen(&app, vcx), (None, LayoutStyle::Floating));

    // An old reason still goes with the next choice.
    import(vcx, file("meanwhile", "nothing"));
    assert!(failed(&app, vcx).is_some());
    click(vcx, "layout-option-classic");
    assert_eq!(failed(&app, vcx), None);
}

/// Tab goes through the picker once and then through what can be done; the
/// arrows move the choice.
#[gpui_kit::test]
fn the_keyboard_reaches_every_control_in_order(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-setting-keys");
    let (_app, mut vcx) = open(cx, 1200.);
    let vcx = &mut vcx;
    import(vcx, file("keys", "name: \"Mine\";"));
    let focused = |vcx: &mut VisualTestContext, id: &'static str| {
        vcx.update(|window, _| window.try_find(id).and_then(|found| found.focused())) == Some(true)
    };
    let tab = |vcx: &mut VisualTestContext| {
        vcx.simulate_keystrokes("tab");
        frames(vcx);
    };
    let steps = (0..200).take_while(|_| {
        tab(vcx);
        !focused(vcx, "style-show-file")
    });
    assert!(steps.count() < 200, "Tab gets there");
    for next in [
        "style-remove",
        "style-import",
        "style-new-classic",
        "style-new-floating",
    ] {
        tab(vcx);
        assert!(focused(vcx, next), "{next}");
    }
}
