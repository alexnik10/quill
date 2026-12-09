//! The story composer's stage through the real app: Post and Save are
//! answered by their own request, never by another composer's or call's.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use quill::ids::{ChatId, RequestId};
use quill::state::RequestPurpose;
use quill::story_composer::ComposerStage;
use quill::telegram::envelope::CanPostStoryResult;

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
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().expect("the window made the app");
    (app, VisualTestContext::from_window(handle.into(), cx))
}

/// Sends a request of `purpose` in the demo session, as the driver would.
fn send(app: &mut QuillApp, purpose: RequestPurpose) -> RequestId {
    match app.demo_session.as_deref_mut() {
        Some(session) => session.request(purpose, None),
        None => RequestId(0),
    }
}

/// Moves a request out of the registry, as an answer does.
fn answered(app: &mut QuillApp, request: RequestId) {
    if let Some(session) = app.demo_session.as_deref_mut() {
        session.requests.take(request);
    }
}

fn answer_check(
    app: &mut QuillApp,
    request: RequestId,
    result: Result<CanPostStoryResult, String>,
) {
    answered(app, request);
    if let Some(session) = app.demo_session.as_deref_mut() {
        session.stories.post.check.record(request, result);
    }
}

/// A `canPostStory` answer from a composer that was closed does not reach
/// the composer opened after it, and the right answer does, even when the
/// stale one lands after the new check was sent.
#[gpui_kit::test]
fn a_check_answer_reaches_only_the_composer_that_asked(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_story_composer(window, cx);
        let first = send(app, RequestPurpose::CheckCanPostStory);
        let second = send(app, RequestPurpose::CheckCanPostStory);
        let waiting = ComposerStage::Checking {
            request: second,
            target: ChatId(5),
        };
        app.stories.composer.stage = waiting.clone();
        // The first composer's check answers late, after the second was sent.
        answer_check(app, first, Err("Eligibility check failed".into()));
        app.story_composer_upkeep(cx);
        assert_eq!(
            app.stories.composer.stage, waiting,
            "still waiting for its own answer"
        );
        assert_eq!(app.stories.composer.error(), None);
        answer_check(app, second, Err("Eligibility check failed".into()));
        // A stale answer arriving once more does not hide the right one.
        answer_check(app, first, Err("stale".into()));
        app.story_composer_upkeep(cx);
        assert!(!app.stories.composer.stage.busy());
        assert_eq!(
            app.stories.composer.error(),
            Some("Eligibility check failed")
        );
    });
}

/// The link is read from its input when the check answers, so one edited
/// while the check ran is validated again and a bad one is not posted.
#[gpui_kit::test]
fn a_link_edited_during_the_check_is_validated_again(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_story_composer(window, cx);
        let request = send(app, RequestPurpose::CheckCanPostStory);
        app.stories.composer.stage = ComposerStage::Checking {
            request,
            target: ChatId(5),
        };
        app.stories
            .composer_link
            .update(cx, |input, cx| input.set_value("foo", window, cx));
        answer_check(app, request, Ok(CanPostStoryResult::Ok { story_count: 0 }));
        app.story_composer_upkeep(cx);
        assert!(!app.stories.composer.stage.busy());
        assert_eq!(
            app.stories.composer.error(),
            quill::story_composer::StoryComposer::link_url_error("foo")
        );
    });
}

/// A check whose call is gone and that nothing answered leaves Checking
/// with an error; Post asks again.
#[gpui_kit::test]
fn a_lost_check_leaves_checking_with_an_error(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_story_composer(window, cx);
        let request = send(app, RequestPurpose::CheckCanPostStory);
        app.stories.composer.stage = ComposerStage::Checking {
            request,
            target: ChatId(5),
        };
        app.story_composer_upkeep(cx);
        assert!(
            matches!(app.stories.composer.stage, ComposerStage::Checking { .. }),
            "still in flight"
        );
        answered(app, request);
        app.story_composer_upkeep(cx);
        assert!(!app.stories.composer.stage.busy());
        assert!(app.stories.composer.error().is_some());
    });
}

/// The edit's Save settles by its own request: another management call
/// taking the shared slot neither closes the composer nor fails it.
#[gpui_kit::test]
fn a_save_settles_by_its_own_request(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_story_edit(5, 3, window, cx);
        app.stories.composer.stage = ComposerStage::Saving {
            request: RequestId(30),
        };
        if let Some(session) = app.demo_session.as_deref_mut() {
            let manage = &mut session.stories.manage;
            manage.start(RequestId(30), ChatId(5), 3);
            // The viewer's cover editor takes the slot, and it fails first.
            manage.start(RequestId(31), ChatId(5), 3);
            manage.settle(RequestId(31), Some("Story update failed: COVER".into()));
        }
        app.story_composer_upkeep(cx);
        assert_eq!(
            app.stories.composer.stage,
            ComposerStage::Saving {
                request: RequestId(30)
            },
            "the cover's failure is not the edit's"
        );
        assert_eq!(app.stories.composer.error(), None);
        if let Some(session) = app.demo_session.as_deref_mut() {
            session.stories.manage.settle(RequestId(30), None);
        }
        app.story_composer_upkeep(cx);
        assert!(!app.stories.composer.is_open(), "its own answer closed it");
    });
}

#[gpui_kit::test]
fn a_failed_save_shows_its_reason(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_story_edit(5, 3, window, cx);
        app.stories.composer.stage = ComposerStage::Saving {
            request: RequestId(40),
        };
        if let Some(session) = app.demo_session.as_deref_mut() {
            let manage = &mut session.stories.manage;
            manage.start(RequestId(40), ChatId(5), 3);
            manage.start(RequestId(41), ChatId(5), 3);
            manage.settle(RequestId(40), Some("Story update failed: GONE".into()));
        }
        app.story_composer_upkeep(cx);
        assert!(!app.stories.composer.stage.busy());
        assert_eq!(
            app.stories.composer.error(),
            Some("Story update failed: GONE")
        );
        assert!(app.stories.composer.is_open());
    });
}

/// The cover picker's failed save shows under its story although the
/// privacy editor's call took the slot after it.
#[gpui_kit::test]
fn a_failed_cover_save_shows_under_its_story(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, _| {
        if let Some(session) = app.demo_session.as_deref_mut() {
            let manage = &mut session.stories.manage;
            manage.start(RequestId(50), ChatId(5), 3);
            manage.start(RequestId(51), ChatId(5), 3);
            manage.settle(RequestId(50), Some("Story update failed: COVER".into()));
            assert_eq!(
                manage.error_for(5, 3),
                None,
                "the slot is the privacy call's"
            );
        }
        app.show_story_manage_failure(RequestId(50), Some((5, 3)));
        let shown = app
            .session()
            .and_then(|s| s.stories.manage.error_for(5, 3).map(str::to_string));
        assert_eq!(shown.as_deref(), Some("Story update failed: COVER"));
    });
}

/// 13-037: a file picked for a composer that was closed (and another
/// opened) meanwhile does not become the new composer's media.
#[gpui_kit::test]
fn a_pick_for_a_closed_composer_is_not_taken_by_the_next(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_story_composer(window, cx);
        let asked = app.stories.composer.id;
        app.close_story_composer(cx);
        app.open_story_composer(window, cx);
        assert_ne!(asked, 0);
        let picked = [std::path::PathBuf::from("/tmp/late.mp4")];
        app.take_story_media_asked_by(asked, &picked, cx);
        assert!(app.stories.composer.media.is_none(), "not the asker's");
    });
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, _, cx| {
        assert!(app.stories.composer.media.is_none(), "not the asker's");
        let current = app.stories.composer.id;
        let picked = [std::path::PathBuf::from("/tmp/late.mp4")];
        // A video opens the editor off the UI thread; one it can't read
        // goes to the send box as it is.
        app.take_story_media_asked_by(current, &picked, cx);
    });
    vcx.run_until_parked();
    app.update(&mut vcx, |app, _| {
        assert!(app.stories.composer.media.is_some(), "the asker's own");
    });
}
