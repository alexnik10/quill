//! Opening stories: a linked one the server no longer has drops the open and
//! toasts that the link is broken (tdesktop `lng_stories_link_invalid`),
//! while a card or tray open of one drops it silently, and a poster's
//! stories that arrive after the viewer opened join its list.
//! Nothing reaches Telegram: the demo app has no connection.
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::story_viewer::{StoryOpenScope, StoryViewerItem};

use super::PendingStoryOpen;

const POSTER: i64 = 13;

pub(super) fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

pub(super) fn open_app(
    cx: &mut TestAppContext,
    kind: &'static str,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(900.)), move |window, cx| {
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(kind))));
        // A photo story runs out after 5 s of the viewer's clock. Stopped
        // before the first frame, with the demo's story started on it, a
        // busy machine cannot move the viewer on between two steps; a test
        // that needs the time to pass skips it.
        view.update(cx, |app, _| {
            app.stories.clock.freeze();
            if app.stories.playback.is_running() {
                let now = app.stories.clock.now();
                app.stories.playback.start(now);
            }
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("the app");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    // The story viewer plays only in an active window.
    vcx.update(|window, _| window.activate_window());
    frames(&mut vcx);
    (app, vcx)
}

#[gpui_kit::test]
fn a_linked_story_the_server_no_longer_has_shows_the_broken_link_toast(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-channels");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_story_viewer(ChatId(POSTER), 99, StoryOpenScope::Link, cx)
    });
    frames(vcx);
    let waiting = app.read_with(vcx, |app, _| app.stories.viewer.waiting());
    assert_eq!(
        waiting,
        Some(PendingStoryOpen {
            chat_id: POSTER,
            story_id: 99,
            scope: StoryOpenScope::Link,
            if_gone: None,
        }),
        "the open waits for getStory"
    );
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.stories.story_fetch.gone((POSTER, 99));
        }
        cx.notify();
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.stories.viewer.waiting(), None, "the open is dropped");
        assert!(!app.stories.viewer.is_open());
        let note = app.connection.note();
        assert_eq!(note.text(), tr(keys::STORIES_LINK_INVALID));
        assert!(note.is_toast(), "the note floats as a toast");
    });
}

#[gpui_kit::test]
fn a_linked_story_known_to_be_gone_toasts_on_the_next_frame(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-channels");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.stories.story_fetch.gone((POSTER, 98));
        }
        app.open_story_viewer(ChatId(POSTER), 98, StoryOpenScope::Link, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.stories.viewer.waiting(), None);
        assert_eq!(app.connection.note().text(), tr(keys::STORIES_LINK_INVALID));
    });
}

#[gpui_kit::test]
fn a_gone_story_opened_from_a_card_or_the_tray_drops_the_open_quietly(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-channels");
    let vcx = &mut vcx;
    for scope in [StoryOpenScope::Single, StoryOpenScope::Tray] {
        app.update(vcx, |app, cx| {
            app.set_note(crate::ui::status_note::StatusNote::silent(""));
            app.open_story_viewer(ChatId(POSTER), 97, scope, cx);
            if let Some(session) = app.demo_session.as_mut() {
                session.stories.story_fetch.gone((POSTER, 97));
            }
            cx.notify();
        });
        frames(vcx);
        app.read_with(vcx, |app, _| {
            assert_eq!(app.stories.viewer.waiting(), None, "{scope:?}");
            assert!(!app.stories.viewer.is_open());
            assert_ne!(
                app.connection.note().text(),
                tr(keys::STORIES_LINK_INVALID),
                "{scope:?}: only a link says it is broken"
            );
        });
    }
}

#[gpui_kit::test]
fn an_open_whose_request_was_dropped_ends_with_the_failure_note(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-channels");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.open_story_viewer(ChatId(POSTER), 96, StoryOpenScope::Single, cx)
    });
    frames(vcx);
    let ask = app.read_with(vcx, |app, _| app.stories.viewer.ask());
    let Some(super::story_open::StoryAsk::Out(request)) = ask else {
        panic!("the open waits on its getStory: {ask:?}");
    };
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.requests.take(request);
        }
        cx.notify();
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.stories.viewer.waiting(), None, "the open is dropped");
        assert_eq!(
            app.connection.note().text(),
            tr(keys::Q_MEDIA_STORY_LOAD_FAILED)
        );
    });
}

/// Maya's stories in the `ready-story-viewer` demo.
const MAYA: i64 = 52;

#[gpui_kit::test]
fn a_story_that_arrives_after_the_viewer_opened_joins_the_list(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-story-viewer");
    let vcx = &mut vcx;
    let late = app.update(vcx, |app, cx| {
        app.close_story_viewer(cx);
        let late = app
            .demo_session
            .as_mut()
            .and_then(|session| session.stories.stories.remove(&(MAYA, 6)));
        app.open_story_viewer(ChatId(MAYA), 5, StoryOpenScope::Tray, cx);
        late
    });
    frames(vcx);
    let shown = |app: &Entity<QuillApp>, vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            let viewer = &app.stories.viewer;
            (
                viewer.current().map(StoryViewerItem::key),
                viewer.position(),
            )
        })
    };
    assert_eq!(shown(&app, vcx), (Some((ChatId(MAYA), 5)), Some((1, 1))));
    app.update(vcx, |app, cx| {
        if let (Some(session), Some(late)) = (app.demo_session.as_mut(), late) {
            session.stories.stories.insert((MAYA, 6), late);
        }
        cx.notify();
    });
    frames(vcx);
    assert_eq!(
        shown(&app, vcx),
        (Some((ChatId(MAYA), 5)), Some((1, 2))),
        "the late story joins behind the current one"
    );
    app.update(vcx, |app, cx| app.step_story_viewer(1, cx));
    frames(vcx);
    assert_eq!(shown(&app, vcx), (Some((ChatId(MAYA), 6)), Some((2, 2))));
}

/// What a pending open of `story` from `scope` leaves once its `getStory`
/// failed with an error that may pass: the pending open and the note.
fn open_then_fail(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    story: i32,
    scope: StoryOpenScope,
) -> (Option<PendingStoryOpen>, String) {
    app.update(vcx, |app, cx| {
        app.set_note(crate::ui::status_note::StatusNote::silent(""));
        app.open_story_viewer(ChatId(POSTER), story, scope, cx);
        let now = app.stories.clock.now();
        if let Some(session) = app.demo_session.as_mut() {
            session
                .stories
                .story_fetch_failed((POSTER, story), None, now);
        }
        cx.notify();
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        (
            app.stories.viewer.waiting(),
            app.connection.note().text().to_string(),
        )
    })
}

#[gpui_kit::test]
fn an_open_whose_story_failed_to_load_says_so(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-channels");
    let vcx = &mut vcx;
    for (story, scope, note) in [
        (95, StoryOpenScope::Single, keys::Q_MEDIA_STORY_LOAD_FAILED),
        (94, StoryOpenScope::Tray, keys::Q_MEDIA_STORY_LOAD_FAILED),
        (93, StoryOpenScope::Link, keys::STORIES_LINK_INVALID),
    ] {
        let (pending, shown) = open_then_fail(&app, vcx, story, scope);
        assert_eq!(pending, None, "{scope:?}: the open is dropped");
        assert_eq!(shown, tr(note).to_string(), "{scope:?}");
        assert!(app.read_with(vcx, |app, _| !app.stories.viewer.is_open()));
    }
}

#[gpui_kit::test]
fn opening_a_story_again_after_a_failure_waits_for_the_new_answer(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-channels");
    let vcx = &mut vcx;
    open_then_fail(&app, vcx, 92, StoryOpenScope::Single);
    app.update(vcx, |app, cx| {
        app.open_story_viewer(ChatId(POSTER), 92, StoryOpenScope::Single, cx)
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.stories.viewer.waiting(),
            Some(PendingStoryOpen {
                chat_id: POSTER,
                story_id: 92,
                scope: StoryOpenScope::Single,
                if_gone: None,
            }),
            "the earlier failure does not drop the new open"
        );
        let waiting = app
            .session()
            .is_some_and(|s| s.stories.story_fetch.retry((POSTER, 92)).is_some());
        assert!(!waiting, "the open cleared the retry clock");
    });
}

/// What the viewer had open goes with every close, the bare release too
/// (a deleted story, the passcode lock): the next viewer opens with no
/// editor of the last story, so Save cannot send its ids.
#[gpui_kit::test]
fn a_release_drops_what_the_viewer_had_open(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-story-viewer");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        assert!(app.stories.viewer.is_open());
        app.stories.with_viewer_ui(|open| {
            open.show(crate::ui::stories_state::ViewerPanel::Privacy(
                crate::ui::story_albums::StoryPrivacyEdit {
                    chat_id: MAYA,
                    story_id: 5,
                    privacy: quill::story_composer::StoryPrivacy::Everyone,
                    selected_user_ids: Vec::new(),
                },
            ));
            open.notice = Some("saved".into());
        });
        assert!(app.stories.viewer_ui().privacy_edit().is_some());
        app.release_story_viewer(cx);
        // Nothing opens over a closed viewer.
        app.stories.with_viewer_ui(|open| open.open_reply());
        assert!(!app.stories.viewer_ui().reply_open());
    });
    app.update(vcx, |app, cx| {
        app.open_story_viewer(ChatId(MAYA), 5, StoryOpenScope::Tray, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.stories.viewer.is_open());
        let open = app.stories.viewer_ui();
        assert!(open.privacy_edit().is_none(), "the old story's editor");
        assert!(!open.has_panel());
        assert!(open.notice.is_none());
    });
}

#[gpui_kit::test]
fn opening_a_story_from_the_story_page_opens_the_viewer(cx: &mut TestAppContext) {
    let (app, mut vcx) = open_app(cx, "ready-story-viewer");
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        app.close_story_viewer(cx);
        app.open_story_from_page(ChatId(MAYA), &[5, 6], 6, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.stories.viewer.is_open());
        assert_eq!(
            app.stories.viewer.current().map(|item| item.key()),
            Some((ChatId(MAYA), 6))
        );
    });
}
