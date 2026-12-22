//! The What's New window opens from the settings sidebar in a window of its
//! own, comes forward instead of opening twice, and Esc closes it.

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Entity, Pixels, PlatformInput, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use quill::updater::Fetch;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir("quill-whats-new");
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app view");
    (app, VisualTestContext::from_window(handle.into(), cx))
}

fn scroll_down(window: &mut VisualTestContext, by: f32) {
    window.simulate_event(ScrollEvent {
        position: point(px(300.), px(400.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
        ..Default::default()
    });
    frames(window);
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

#[gpui_kit::test]
fn whats_new_opens_once_from_settings_and_esc_closes_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.demo_release_notes();
        app.open_settings(None, cx);
        cx.notify();
    });
    frames(vcx);
    vcx.update(|window, cx| window.click("settings-whats-new", cx));
    frames(vcx);
    let handle = app
        .read_with(vcx, |app, _| app.whats_new_window())
        .expect("the What's New window opened");
    assert_eq!(vcx.update(|_, cx| cx.windows().len()), 2);

    let mut notes = VisualTestContext::from_window(handle, vcx);
    frames(&mut notes);
    let listed = |notes: &mut VisualTestContext, version: &str| {
        let selector: &'static str =
            Box::leak(format!("whats-new-release-{version}").into_boxed_str());
        notes.debug_bounds(selector).is_some()
    };
    for version in ["2099.1.1", quill::version::APP] {
        assert!(listed(&mut notes, version), "{version} is listed");
    }
    assert!(notes.debug_bounds("whats-new-installed").is_some());
    // The oldest is further down; only the rows near the screen are drawn.
    scroll_down(&mut notes, 4000.);
    assert!(listed(&mut notes, "2026.1018.3075"), "the oldest is listed");

    // Asking again brings the same window forward.
    app.update(vcx, |app, cx| app.open_whats_new(cx));
    frames(vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.whats_new_window()),
        Some(handle)
    );
    assert_eq!(vcx.update(|_, cx| cx.windows().len()), 2);

    notes.simulate_keystrokes("escape");
    frames(vcx);
    assert_eq!(app.read_with(vcx, |app, _| app.whats_new_window()), None);
    assert_eq!(vcx.update(|_, cx| cx.windows().len()), 1);
}

fn loaded_versions(app: &QuillApp) -> Option<Vec<String>> {
    match &app.preferences.whats_new.notes {
        crate::ui::whats_new::Notes::Loaded(notes, _) => {
            Some(notes.iter().map(|n| n.version.clone()).collect())
        }
        _ => None,
    }
}

#[gpui_kit::test]
fn a_refresh_replaces_the_notes_and_a_failed_one_keeps_them(cx: &mut TestAppContext) {
    use crate::ui::whats_new::Notes;
    use quill::release_notes::{Fetched, NotesError};
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.demo_release_notes();
        let Notes::Loaded(shown, _) = std::mem::take(&mut app.preferences.whats_new.notes) else {
            panic!("the demo notes are loaded");
        };
        let before = shown.len();
        // A refresh that fails goes back to what was shown.
        app.preferences.whats_new.notes = Notes::Loading {
            shown: Some(shown.clone()),
            _fetch: gpui_kit::Task::ready(()),
        };
        app.finish_release_notes(Err(NotesError::Unreachable), cx);
        assert_eq!(loaded_versions(app).map(|v| v.len()), Some(before));
        // One that lands replaces them.
        app.preferences.whats_new.notes = Notes::Loading {
            shown: Some(shown),
            _fetch: gpui_kit::Task::ready(()),
        };
        app.finish_release_notes(Ok(Fetched::All(Vec::new())), cx);
        assert_eq!(loaded_versions(app), Some(Vec::new()));
        // A first load that fails is a failure with Retry.
        app.preferences.whats_new.notes = Notes::Loading {
            shown: None,
            _fetch: gpui_kit::Task::ready(()),
        };
        app.finish_release_notes(Err(NotesError::Unavailable), cx);
        assert!(matches!(
            app.preferences.whats_new.notes,
            Notes::Failed(NotesError::Unavailable)
        ));
        // An answer with nothing loading is dropped.
        app.finish_release_notes(Ok(Fetched::All(Vec::new())), cx);
        assert!(matches!(app.preferences.whats_new.notes, Notes::Failed(_)));
    });
}

/// A stand-in for GitHub: `total` releases `v2026.1.1` up, newest first.
#[derive(Clone, Default)]
struct Github {
    total: Arc<AtomicUsize>,
    asked: Arc<AtomicUsize>,
    /// The page that cannot be reached; 0 for none.
    down: Arc<AtomicUsize>,
    /// Lines in each release's notes.
    lines: Arc<AtomicUsize>,
}

impl Github {
    fn answer(&self, url: &str) -> Result<(u16, Vec<u8>), Fetch> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let query = |name: &str| {
            url.split(['?', '&'])
                .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
                .and_then(|value| value.parse::<usize>().ok())
        };
        let (per_page, page) = (query("per_page").unwrap(), query("page").unwrap());
        if page == self.down.load(Ordering::Relaxed) {
            return Err(Fetch::Unreachable);
        }
        let list: Vec<_> = (1..=self.total.load(Ordering::Relaxed))
            .rev()
            .skip((page - 1) * per_page)
            .take(per_page)
            .map(|number| {
                let tag = format!("v2026.1.{number}");
                let body: String = (0..self.lines.load(Ordering::Relaxed).max(2))
                    .map(|line| format!("- change number {line:03}\n"))
                    .collect();
                serde_json::json!({
                    "tag_name": tag,
                    "html_url": format!("{}/tag/{tag}", quill::updater::RELEASES_URL),
                    "body": body,
                    "draft": false,
                    "prerelease": false,
                })
            })
            .collect();
        Ok((200, serde_json::to_vec(&list).unwrap()))
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }
}

fn with_github(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, total: usize) -> Github {
    let github = Github::default();
    github.total.store(total, Ordering::Relaxed);
    let source = github.clone();
    app.update(vcx, |app, _| {
        app.preferences.whats_new.source = Arc::new(move |url: &str| source.answer(url));
    });
    github
}

/// Ask for the window the way the settings button does (a demo session never
/// loads, so it is set aside for the call).
fn open(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let demo = app.demo_session.take();
        app.open_whats_new(cx);
        app.demo_session = demo;
    });
    frames(vcx);
}

fn shown(app: &QuillApp) -> usize {
    use crate::ui::whats_new::Notes;
    match &app.preferences.whats_new.notes {
        Notes::Loaded(notes, _) => notes.len(),
        Notes::Loading {
            shown: Some(notes), ..
        } => notes.len(),
        _ => 0,
    }
}

#[gpui_kit::test]
fn each_page_shows_as_it_arrives(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    with_github(&app, vcx, 20);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let _watch = vcx.update(|_, cx| {
        cx.observe(&app, move |app, cx| {
            let count = shown(app.read(cx));
            let mut log = log.borrow_mut();
            if count > 0 && log.last() != Some(&count) {
                log.push(count);
            }
        })
    });
    open(&app, vcx);
    assert_eq!(*seen.borrow(), [8, 16, 20]);
}

#[gpui_kit::test]
fn opening_again_soon_after_a_whole_load_does_not_ask(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let github = with_github(&app, vcx, 20);
    open(&app, vcx);
    assert_eq!(github.asked(), 3);
    vcx.executor().advance_clock(Duration::from_secs(4 * 60));
    open(&app, vcx);
    assert_eq!(github.asked(), 3, "still recent");
    vcx.executor().advance_clock(Duration::from_secs(61));
    open(&app, vcx);
    assert_eq!(github.asked(), 6, "old enough to ask again");
}

#[gpui_kit::test]
fn a_failed_or_partial_load_is_not_recent(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let github = with_github(&app, vcx, 20);
    github.down.store(1, Ordering::Relaxed);
    open(&app, vcx);
    assert_eq!(github.asked(), 1);
    github.down.store(2, Ordering::Relaxed);
    open(&app, vcx);
    assert_eq!(github.asked(), 3, "a failure is asked again");
    assert_eq!(app.read_with(vcx, |app, _| shown(app)), 8);
    github.down.store(0, Ordering::Relaxed);
    open(&app, vcx);
    assert_eq!(github.asked(), 6, "so is a part");
    assert_eq!(app.read_with(vcx, |app, _| shown(app)), 20);
}

#[gpui_kit::test]
fn a_newer_version_found_by_the_update_check_loads_again(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let github = with_github(&app, vcx, 5);
    open(&app, vcx);
    let found = |vcx: &mut VisualTestContext, version: &str| {
        let release = quill::updater::ReleaseInfo {
            version: version.into(),
            notes: String::new(),
            url: String::new(),
            asset: None,
        };
        app.update(vcx, |app, _| {
            app.preferences.update_state = quill::updater::UpdateState::Available(release);
        });
    };
    found(vcx, "2026.1.5");
    open(&app, vcx);
    assert_eq!(github.asked(), 1, "the newest held is that one");
    found(vcx, "2026.1.6");
    github.total.store(6, Ordering::Relaxed);
    open(&app, vcx);
    assert_eq!(github.asked(), 2);
    assert_eq!(app.read_with(vcx, |app, _| shown(app)), 6);
}

#[gpui_kit::test]
fn a_release_added_above_does_not_move_a_scrolled_reader(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let github = with_github(&app, vcx, 20);
    open(&app, vcx);
    let handle = app
        .read_with(vcx, |app, _| app.whats_new_window())
        .expect("the window opened");
    let mut notes = VisualTestContext::from_window(handle, vcx);
    frames(&mut notes);
    scroll_down(&mut notes, 700.);
    let (selector, before) = (1..=20)
        .rev()
        .find_map(|number| {
            let selector: &'static str =
                Box::leak(format!("whats-new-release-2026.1.{number}").into_boxed_str());
            let bounds = notes.debug_bounds(selector)?;
            (bounds.origin.y > px(100.)).then_some((selector, bounds))
        })
        .expect("a release on screen");
    github.total.store(21, Ordering::Relaxed);
    vcx.executor().advance_clock(Duration::from_secs(10 * 60));
    open(&app, vcx);
    frames(&mut notes);
    assert_eq!(app.read_with(vcx, |app, _| shown(app)), 21);
    assert_eq!(notes.debug_bounds(selector), Some(before));
}

/// Scroll and draw one frame, with no background work in between: what the
/// reader sees first.
fn scroll_one_frame(window: &mut VisualTestContext, by: f32) {
    window.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(px(300.), px(400.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
                ..Default::default()
            }),
            cx,
        );
        window.render_frame(cx);
    });
}

/// The releases the last frame drew, newest first, with their places.
fn drawn(window: &mut VisualTestContext) -> Vec<(usize, Bounds<Pixels>)> {
    (1..=20)
        .rev()
        .filter_map(|number| {
            let selector: &'static str =
                Box::leak(format!("whats-new-release-2026.1.{number}").into_boxed_str());
            Some((number, window.debug_bounds(selector)?))
        })
        .collect()
}

/// Notes over 4 KB are parsed in the background. A release the reader scrolls
/// to, or back to, is not drawn blank while that happens again, and one added
/// above does not move them.
#[gpui_kit::test]
fn long_notes_are_never_blank_and_keep_the_readers_place(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let github = with_github(&app, vcx, 10);
    github.lines.store(220, Ordering::Relaxed);
    open(&app, vcx);
    let handle = app
        .read_with(vcx, |app, _| app.whats_new_window())
        .expect("the window opened");
    let mut notes = VisualTestContext::from_window(handle, vcx);
    frames(&mut notes);
    let (number, first) = drawn(&mut notes)[0];
    assert_eq!(number, 10);
    let full = first.size.height;
    assert!(full > px(3000.), "the notes are drawn: {full:?}");
    let each = f32::from(full);
    let blank = |rows: &[(usize, Bounds<Pixels>)]| {
        rows.iter()
            .filter(|(_, bounds)| bounds.size.height != full)
            .map(|(number, bounds)| (*number, bounds.size.height))
            .collect::<Vec<_>>()
    };

    // Read down to the third release, a screen at a time.
    let steps = (each * 2.2 / 500.).ceil() as usize;
    for _ in 0..steps {
        scroll_down(&mut notes, 500.);
    }
    let before = drawn(&mut notes);
    assert!(before.iter().any(|(number, _)| *number == 8), "{before:?}");

    // A release is added above: nothing on screen moves.
    github.total.store(11, Ordering::Relaxed);
    vcx.executor().advance_clock(Duration::from_secs(10 * 60));
    open(&app, vcx);
    frames(&mut notes);
    assert_eq!(app.read_with(vcx, |app, _| shown(app)), 11);
    let after = drawn(&mut notes);
    assert_eq!(after, before);

    // Up into it: every row is whole in the first frame that draws it.
    let mut seen = Vec::new();
    let up = (each * 3.5 / 500.).ceil() as usize;
    for _ in 0..up {
        scroll_one_frame(&mut notes, -500.);
        let rows = drawn(&mut notes);
        assert_eq!(blank(&rows), [], "scrolling up");
        seen.extend(rows.iter().map(|(number, _)| *number));
        frames(&mut notes);
    }
    assert!(seen.contains(&11), "reached the new one: {seen:?}");

    // And back to the one already read.
    let mut seen = Vec::new();
    for _ in 0..up {
        scroll_one_frame(&mut notes, 500.);
        let rows = drawn(&mut notes);
        assert_eq!(blank(&rows), [], "scrolling back down");
        seen.extend(rows.iter().map(|(number, _)| *number));
        frames(&mut notes);
    }
    assert!(seen.contains(&8), "back to it: {seen:?}");
}

#[gpui_kit::test]
fn a_page_arriving_does_not_move_a_scrolled_reader(cx: &mut TestAppContext) {
    use crate::ui::whats_new::Notes;
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let github = with_github(&app, vcx, 20);
    github.lines.store(220, Ordering::Relaxed);
    // The first page only, as if the second were still on its way.
    github.down.store(2, Ordering::Relaxed);
    open(&app, vcx);
    let handle = app
        .read_with(vcx, |app, _| app.whats_new_window())
        .expect("the window opened");
    let mut notes = VisualTestContext::from_window(handle, vcx);
    frames(&mut notes);
    for _ in 0..16 {
        scroll_down(&mut notes, 500.);
    }
    let before = drawn(&mut notes);
    assert!(!before.is_empty());
    app.update(vcx, |app, cx| {
        let Notes::Loaded(shown, _) = std::mem::take(&mut app.preferences.whats_new.notes) else {
            panic!("the first page is shown");
        };
        app.preferences.whats_new.notes = Notes::Loading {
            shown: Some(shown.clone()),
            _fetch: gpui_kit::Task::ready(()),
        };
        let mut more = (*shown).clone();
        more.extend(shown.iter().map(|note| {
            let mut older = note.clone();
            older.version = older.version.replace("2026.1.", "2025.1.");
            older
        }));
        app.show_release_pages(more, cx);
    });
    frames(&mut notes);
    assert_eq!(app.read_with(vcx, |app, _| shown(app)), 16);
    assert_eq!(drawn(&mut notes), before);
}
