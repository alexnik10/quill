//! Story posting through the real app: the drafts chooser, the close
//! prompt and the composer closing once Post is sent.
#![deny(clippy::indexing_slicing)]

use super::{DraftsFor, PostingBox};
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use quill::ids::ChatId;
use quill::state::{RequestPurpose, UploadId};
use quill::story_drafts::{DraftInput, DraftMedia, StoryDrafts, store_media};
use std::path::PathBuf;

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

/// A folder of its own for one test's drafts and pictures.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(name: &str) -> Folder {
    let path =
        std::env::temp_dir().join(format!("quill-story-posting-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("a test folder");
    Folder(path)
}

fn picture(folder: &Folder) -> PathBuf {
    let path = folder.0.join("picked.jpg");
    std::fs::write(&path, b"jpeg").expect("a picture");
    path
}

fn video(folder: &Folder) -> PathBuf {
    let path = folder.0.join("clip.mp4");
    std::fs::write(&path, b"mp4").expect("a video");
    path
}

/// Drafts in `folder` with one saved draft for `poster`; returns its id.
fn drafts_with_one(folder: &Folder, poster: Option<i64>, caption: &str) -> (StoryDrafts, u64) {
    let mut drafts = StoryDrafts::empty(folder.0.join("drafts"));
    let pending = drafts.prepare(
        DraftInput {
            replaces: None,
            poster,
            media: picture(folder),
            kind: DraftMedia::Photo,
            caption: caption.into(),
            period: 86400,
            link_url: String::new(),
            reactions: String::new(),
            scene: None,
            scene_files: Vec::new(),
        },
        1_800_000_000,
        42,
    );
    store_media(&pending).expect("copied");
    let id = pending.draft.id;
    drafts.commit(pending.draft);
    (drafts, id)
}

/// The demo account's own id, set when the demo has none.
fn me(app: &mut QuillApp) -> ChatId {
    let session = app.demo_session.as_deref_mut().expect("demo session");
    ChatId(*session.my_user_id.get_or_insert(777))
}

/// An unchanged composer closes at once; one with a picked photo asks,
/// and Cancel keeps it while Discard closes it.
#[gpui_kit::test]
fn closing_asks_only_after_a_change(cx: &mut TestAppContext) {
    let dir = folder("close");
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_story_composer(window, cx);
        app.close_story_composer(cx);
        assert!(
            !app.stories.composer.is_open(),
            "nothing changed: it closes"
        );

        app.open_story_composer(window, cx);
        app.take_story_media(&[video(&dir)], cx);
    });
    // A video opens the editor off the UI thread; one it can't read goes
    // to the send box as it is.
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, _, cx| {
        app.close_story_composer(cx);
        let id = app.stories.composer.id;
        assert_eq!(
            app.stories.posting.boxed,
            PostingBox::Discard { composer: id }
        );
        assert!(app.story_composer_can_save_draft());
        app.close_posting_box(cx);
        assert!(app.stories.composer.is_open(), "Cancel keeps the story");
        app.close_story_composer(cx);
        app.discard_story_composer(cx);
        assert!(!app.stories.composer.is_open());
        assert_eq!(app.stories.posting.boxed, PostingBox::Closed);
    });
}

/// A new story of a poster with drafts starts with the drafts chooser;
/// a draft opens in the composer as it was saved, and Delete Draft in
/// the close prompt deletes it.
#[gpui_kit::test]
fn drafts_are_offered_first_and_open_as_saved(cx: &mut TestAppContext) {
    let dir = folder("chooser");
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let (drafts, id) = drafts_with_one(&dir, None, "beach");
        app.stories.posting.set_demo_drafts(drafts);
        let me = me(app);
        app.start_new_story(me, None, window, cx);
        assert_eq!(
            app.stories.posting.boxed,
            PostingBox::Drafts(DraftsFor::Choose { poster: None })
        );
        assert!(!app.stories.composer.is_open());

        app.open_story_draft(id, window, cx);
        assert_eq!(app.stories.posting.boxed, PostingBox::Closed);
        assert!(app.stories.composer.is_open());
        let caption = app.stories.composer_caption.read(cx).value().to_string();
        assert_eq!(caption, "beach");
        let composer = app.stories.composer.id;
        assert_eq!(app.stories.posting.opened_draft(composer), Some(id));

        // Unchanged: it closes without asking, and the draft stays.
        app.close_story_composer(cx);
        assert!(!app.stories.composer.is_open());
        assert!(app.story_drafts().is_some_and(|d| d.find(id).is_some()));

        app.open_story_draft(id, window, cx);
        app.stories.composer_caption.update(cx, |input, cx| {
            input.set_value("beach at night", window, cx)
        });
        app.close_story_composer(cx);
        assert!(matches!(
            app.stories.posting.boxed,
            PostingBox::Discard { .. }
        ));
        app.discard_story_composer(cx);
        assert!(app.story_drafts().is_some_and(|d| d.find(id).is_none()));
    });
}

/// A dropped photo skips the chooser; a channel's drafts are not offered
/// for the user's own story.
#[gpui_kit::test]
fn a_drop_opens_the_composer_with_it(cx: &mut TestAppContext) {
    let dir = folder("drop");
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let (drafts, _) = drafts_with_one(&dir, Some(-100), "");
        app.stories.posting.set_demo_drafts(drafts);
        assert!(!app.has_story_drafts(None));
        let me = me(app);
        app.start_new_story(me, Some(vec![video(&dir)]), window, cx);
    });
    vcx.run_until_parked();
    app.update(&mut vcx, |app, _| {
        assert!(app.stories.composer.is_open());
        assert!(app.stories.composer.media.is_some());
        assert_eq!(app.stories.posting.boxed, PostingBox::Closed);
    });
}

/// The delete question goes back to the list; the list opened from the
/// menu closes once its last draft is gone.
#[gpui_kit::test]
fn deleting_the_last_draft_closes_the_list(cx: &mut TestAppContext) {
    let dir = folder("delete");
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, _, cx| {
        let (drafts, id) = drafts_with_one(&dir, None, "");
        app.stories.posting.set_demo_drafts(drafts);
        app.open_story_drafts(cx);
        assert_eq!(
            app.stories.posting.boxed,
            PostingBox::Drafts(DraftsFor::Manage)
        );
        app.ask_delete_story_draft(id, cx);
        app.answer_delete_story_draft(false, cx);
        assert_eq!(
            app.stories.posting.boxed,
            PostingBox::Drafts(DraftsFor::Manage)
        );
        app.ask_delete_story_draft(id, cx);
        app.answer_delete_story_draft(true, cx);
        assert_eq!(app.stories.posting.boxed, PostingBox::Closed);
        assert!(!app.any_story_drafts());
    });
}

/// Post sent: the composer closes and the post remembers its draft, so
/// the strip deletes the draft once the story is live.
#[gpui_kit::test]
fn a_sent_post_closes_the_composer_and_keeps_its_draft(cx: &mut TestAppContext) {
    let dir = folder("post");
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let (drafts, id) = drafts_with_one(&dir, None, "");
        app.stories.posting.set_demo_drafts(drafts);
        app.open_story_draft(id, window, cx);
        let me = me(app);
        let request = app
            .demo_session
            .as_deref_mut()
            .map(|session| {
                let request = session.request(RequestPurpose::PostStory, None);
                session
                    .stories
                    .uploads
                    .begin(me, serde_json::json!({}), request);
                request
            })
            .expect("demo session");
        app.story_post_sent(request, cx);
        assert!(!app.stories.composer.is_open());
        let upload = app
            .session()
            .and_then(|s| s.stories.uploads.list().first().cloned())
            .expect("the post");
        assert_eq!(upload.draft, Some(id));
        assert_eq!(upload.id, UploadId(1));
    });
}
