//! UI and guard tests for native macOS Quick Look previews across the
//! media viewer, chat document chips, message context menus, Shared Media
//! Files, Downloads, and the Send Card (`demo-capture` enables gpui-kit's
//! test window APIs).

use crate::ui::agent_state::TEST_LOCK;
use crate::ui::app::QuillApp;
use crate::ui::demos::shared_media::tab_messages;
use crate::ui::demos::video_fixtures::apply_ready_video_viewer;
use crate::ui::keybindings::bind_keys;
use crate::ui::menu_states::MessageMenuState;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::status_note::NoteKind;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Entity, Focusable, Modifiers, TestAppContext, VisualTestContext, point, px, size,
};
use quill::agent::ui_driver::guard;
use quill::composer::{AttachmentKind, ComposerAttachment};
use quill::ids::{ChatId, FileId, MessageId};
use quill::lang::{keys, tr};
use quill::state::{MediaMenuItem, MenuFileView, SharedMediaTab, media_menu_items};
use quill::telegram::envelope::LocalFileState;
use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

const CHAT: ChatId = ChatId(11);
static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "quill-quick-look-test-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create test tempdir");
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_demo(cx: &mut TestAppContext, demo: &'static str) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    let slot: Rc<OnceCell<Entity<QuillApp>>> = Rc::new(OnceCell::new());
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1200.), px(1200.)), move |window, cx| {
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo))));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let _ = slot_in.set(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.get().cloned().expect("demo window created");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    settle(&mut vcx);
    (app, vcx)
}

fn open_story_demo(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    let slot: Rc<OnceCell<Entity<QuillApp>>> = Rc::new(OnceCell::new());
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1200.), px(1200.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-story-viewer")),
            )
        });
        view.update(cx, |app, _| {
            app.stories.clock.freeze();
            if app.stories.playback.is_running() {
                let now = app.stories.clock.now();
                app.stories.playback.start(now);
            }
        });
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let _ = slot_in.set(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.get().cloned().expect("story demo window created");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    settle(&mut vcx);
    (app, vcx)
}

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
        vcx.run_until_parked();
    }
}

fn click_selector(vcx: &mut VisualTestContext, selector: &'static str) {
    vcx.update(|_, cx| cx.set_reduce_motion(true));
    settle(vcx);
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not rendered"));
    vcx.simulate_click(bounds.center(), Modifiers::default());
    settle(vcx);
}

fn set_local_file_path(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    file_id: i32,
    path: &Path,
) {
    let size = std::fs::metadata(path)
        .map(|m| m.len() as i64)
        .unwrap_or(24);
    let path_str = path.to_string_lossy().into_owned();
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.media.files.update(file_id, |file| {
                file.local = LocalFileState::from_parts(path_str.clone(), true, false, true, size);
            });
        }
        cx.notify();
    });
    settle(vcx);
}

fn write_temp_file(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).expect("write temp file");
    path
}

fn assert_previewed_with_space(vcx: &mut VisualTestContext, expected_path: &Path) {
    let previewed = vcx.previewed_file().expect("expected Quick Look preview");
    assert_eq!(previewed.0, expected_path);
    assert!(
        previewed.1.iter().any(|k| k.key() == "space"),
        "expected space toggle binding in {:?}",
        previewed.1
    );
}

struct InjectReset;

impl Drop for InjectReset {
    fn drop(&mut self) {
        guard::set_injecting(false);
        let _ = guard::take_refusals();
    }
}

#[gpui_kit::test]
fn media_viewer_file_card_quick_look_button_and_remote_omission(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let local_txt = write_temp_file(&dir, "notes.txt", b"hello quick look\n");

    let (app, mut vcx) = open_demo(cx, "ready-image-files");
    let vcx = &mut vcx;
    set_local_file_path(&app, vcx, 915, &local_txt);

    app.update_in(vcx, |app, _, cx| {
        assert!(app.open_file_viewer(CHAT, MessageId(903), cx));
    });
    settle(vcx);

    assert!(vcx.debug_bounds("viewer-file-quick-look-903").is_some());
    click_selector(vcx, "viewer-file-quick-look-903");
    assert_previewed_with_space(vcx, &local_txt);

    // Remote file card does not offer Quick Look.
    let (app, mut vcx) = open_demo(cx, "ready-image-files");
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        assert!(app.open_file_viewer(CHAT, MessageId(902), cx));
    });
    settle(vcx);
    assert!(vcx.debug_bounds("viewer-file-quick-look-902").is_none());
}

#[gpui_kit::test]
fn media_viewer_space_triggers_quick_look_only_for_non_video_local_card(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let local_txt = write_temp_file(&dir, "notes.txt", b"quick look space test\n");
    let local_heic = write_temp_file(&dir, "photo.heic", b"not-decoded-heic-bytes");

    // 1. Local non-video FileCard -> Space triggers Quick Look.
    {
        let (app, mut vcx) = open_demo(cx, "ready-image-files");
        let vcx = &mut vcx;
        set_local_file_path(&app, vcx, 915, &local_txt);
        app.update_in(vcx, |app, _, cx| {
            assert!(app.open_file_viewer(CHAT, MessageId(903), cx));
        });
        settle(vcx);
        vcx.update(|window, _| window.activate_window());
        vcx.simulate_keystrokes("space");
        settle(vcx);
        assert_previewed_with_space(vcx, &local_txt);
    }

    // 2. Picture (`ImageFile` below decode size limit) -> Space does NOT Quick Look.
    {
        let (app, mut vcx) = open_demo(cx, "ready-image-files");
        let vcx = &mut vcx;
        set_local_file_path(&app, vcx, 911, &local_heic);
        app.update_in(vcx, |app, _, cx| {
            assert!(app.open_file_viewer(CHAT, MessageId(901), cx));
        });
        settle(vcx);
        vcx.update(|window, _| window.activate_window());
        vcx.simulate_keystrokes("space");
        settle(vcx);
        assert!(vcx.previewed_file().is_none());
    }

    // 3. Remote FileCard -> Space does NOT Quick Look.
    {
        let (app, mut vcx) = open_demo(cx, "ready-image-files");
        let vcx = &mut vcx;
        app.update_in(vcx, |app, _, cx| {
            assert!(app.open_file_viewer(CHAT, MessageId(902), cx));
        });
        settle(vcx);
        vcx.update(|window, _| window.activate_window());
        vcx.simulate_keystrokes("space");
        settle(vcx);
        assert!(vcx.previewed_file().is_none());
    }

    // 4. Protected-chat FileCard -> button omitted and Space does NOT Quick Look.
    {
        let (app, mut vcx) = open_demo(cx, "ready-image-files");
        let vcx = &mut vcx;
        set_local_file_path(&app, vcx, 915, &local_txt);
        app.update_in(vcx, |app, _, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                session.chats_state.protected_chats.insert(CHAT.0);
            }
            assert!(app.open_file_viewer(CHAT, MessageId(903), cx));
        });
        settle(vcx);
        assert!(vcx.debug_bounds("viewer-file-quick-look-903").is_none());
        vcx.update(|window, _| window.activate_window());
        vcx.simulate_keystrokes("space");
        settle(vcx);
        assert!(vcx.previewed_file().is_none());
    }

    // 5. Video in Media Viewer -> Space controls playback, never Quick Look.
    {
        let (app, mut vcx) = open_demo(cx, "ready-video-inline");
        let vcx = &mut vcx;
        app.update_in(vcx, |app, _, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                app.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
                apply_ready_video_viewer(session, &app.demo_ui.sink, &app.demo_ui.seq);
            }
            app.open_media_viewer(CHAT, MessageId(204), cx);
        });
        settle(vcx);
        vcx.update(|window, _| window.activate_window());
        vcx.simulate_keystrokes("space");
        settle(vcx);
        assert!(vcx.previewed_file().is_none());
        assert!(app.read_with(vcx, |app, _| app.viewer.state.is_open()));
    }

    // 6. Focused composer -> typing space enters text and never triggers Quick Look.
    {
        let (app, mut vcx) = open_demo(cx, "ready-chats");
        let vcx = &mut vcx;
        vcx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| {
                app.composer.update(cx, |input, cx| input.focus(window, cx));
            });
        });
        settle(vcx);
        vcx.simulate_input("hi there");
        settle(vcx);
        let value = app.read_with(vcx, |app, cx| app.composer.read(cx).value().to_string());
        assert_eq!(value, "hi there");
        assert!(vcx.previewed_file().is_none());
    }

    // 7. Story Viewer open -> Space still toggles story pause and never triggers Quick Look.
    {
        let (app, mut vcx) = open_story_demo(cx);
        let vcx = &mut vcx;
        assert!(!app.read_with(vcx, |app, _| app.story_playback_paused()));
        vcx.simulate_keystrokes("space");
        settle(vcx);
        assert!(app.read_with(vcx, |app, _| app.story_playback_paused()));
        assert!(vcx.previewed_file().is_none());
        vcx.simulate_keystrokes("space");
        settle(vcx);
        assert!(!app.read_with(vcx, |app, _| app.story_playback_paused()));
    }
}

fn push_pdf_message(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    message_id: i64,
    file_id: i32,
    local_path: Option<&Path>,
    with_thumbnail: bool,
) {
    let thumb_path = local_path
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let local_completed = local_path.is_some();
    let doc_file = serde_json::json!({
        "@type": "file",
        "id": file_id,
        "size": 4096,
        "expected_size": 4096,
        "local": {
            "@type": "localFile",
            "path": thumb_path,
            "can_be_downloaded": true,
            "can_be_deleted": false,
            "is_downloading_active": false,
            "is_downloading_completed": local_completed,
            "download_offset": 0,
            "downloaded_prefix_size": if local_completed { 4096 } else { 0 },
            "downloaded_size": if local_completed { 4096 } else { 0 }
        },
        "remote": {
            "@type": "remoteFile",
            "id": format!("doc-{file_id}"),
            "unique_id": format!("udoc-{file_id}"),
            "is_uploading_active": false,
            "is_uploading_completed": true,
            "uploaded_size": 4096
        }
    });
    let mut doc = serde_json::json!({
        "@type": "document",
        "file_name": if with_thumbnail { "design.pdf" } else { "remote.pdf" },
        "mime_type": "application/pdf",
        "document": doc_file
    });
    if with_thumbnail {
        doc["thumbnail"] = serde_json::json!({
            "@type": "thumbnail",
            "format": { "@type": "thumbnailFormatJpeg" },
            "width": 320,
            "height": 200,
            "file": {
                "@type": "file",
                "id": 912,
                "size": 11360,
                "expected_size": 11360,
                "local": {
                    "@type": "localFile",
                    "path": "",
                    "can_be_downloaded": true,
                    "can_be_deleted": false,
                    "is_downloading_active": false,
                    "is_downloading_completed": false,
                    "download_offset": 0,
                    "downloaded_prefix_size": 0,
                    "downloaded_size": 0
                },
                "remote": {
                    "@type": "remoteFile",
                    "id": "thumb-912",
                    "unique_id": "uthumb-912",
                    "is_uploading_active": false,
                    "is_uploading_completed": true,
                    "uploaded_size": 11360
                }
            }
        });
    }
    let update = serde_json::json!({
        "@type": "updateNewMessage",
        "message": {
            "@type": "message",
            "id": message_id,
            "chat_id": CHAT.0,
            "sender_id": { "@type": "messageSenderUser", "user_id": 11 },
            "is_outgoing": false,
            "date": 1_760_000_000 + message_id,
            "content": {
                "@type": "messageDocument",
                "document": doc,
                "caption": { "@type": "formattedText", "text": "", "entities": [] }
            }
        }
    })
    .to_string();
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
            let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
                app.demo_ui.sink.clone();
            if let Some(parsed) = quill::telegram::client::copy_and_parse(&update, &seq, &sink) {
                session.apply(parsed);
            }
            app.demo_ui
                .seq
                .store(seq.load(Ordering::SeqCst), Ordering::SeqCst);
        }
        cx.notify();
    });
    settle(vcx);
}

#[gpui_kit::test]
fn chat_document_chips_offer_quick_look_for_local_unprotected_docs_only(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let local_pdf = write_temp_file(&dir, "design.pdf", b"%PDF-1.4\n");
    let local_txt = write_temp_file(&dir, "notes.txt", b"chip notes\n");

    let (app, mut vcx) = open_demo(cx, "ready-image-files");
    let vcx = &mut vcx;
    set_local_file_path(&app, vcx, 915, &local_txt);
    push_pdf_message(&app, vcx, 905, 916, Some(&local_pdf), true);
    push_pdf_message(&app, vcx, 906, 917, None, true);

    assert!(vcx.debug_bounds("doc-quick-look-905").is_some());
    assert!(vcx.debug_bounds("doc-quick-look-903").is_some());
    assert!(vcx.debug_bounds("doc-quick-look-906").is_none());

    click_selector(vcx, "doc-quick-look-905");
    assert_previewed_with_space(vcx, &local_pdf);

    click_selector(vcx, "doc-quick-look-903");
    assert_previewed_with_space(vcx, &local_txt);

    // Protected chats hide Quick Look on all document chips.
    app.update_in(vcx, |app, _, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.chats_state.protected_chats.insert(CHAT.0);
        }
        cx.notify();
    });
    settle(vcx);
    assert!(vcx.debug_bounds("doc-quick-look-905").is_none());
    assert!(vcx.debug_bounds("doc-quick-look-903").is_none());
    assert!(vcx.debug_bounds("doc-quick-look-906").is_none());
}

#[gpui_kit::test]
fn message_context_menu_offers_quick_look_for_local_doc_only(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let local_txt = write_temp_file(&dir, "notes.txt", b"menu quick look\n");

    let (app, mut vcx) = open_demo(cx, "ready-image-files");
    let vcx = &mut vcx;
    set_local_file_path(&app, vcx, 915, &local_txt);

    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_message_menu(
                MessageMenuState {
                    chat_id: CHAT,
                    message_id: MessageId(903),
                    position: point(px(400.), px(300.)),
                },
                window,
                cx,
            );
        });
    });
    settle(vcx);

    assert!(vcx.update(|window, _| window.try_find("menu-quick-look").is_some()));
    vcx.update(|window, cx| window.click("menu-quick-look", cx));
    settle(vcx);
    assert_previewed_with_space(vcx, &local_txt);

    // Remote doc message omits Quick Look.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_message_menu(
                MessageMenuState {
                    chat_id: CHAT,
                    message_id: MessageId(902),
                    position: point(px(400.), px(300.)),
                },
                window,
                cx,
            );
        });
    });
    settle(vcx);
    assert!(vcx.update(|window, _| window.try_find("menu-quick-look").is_none()));
}

#[gpui_kit::test]
fn shared_media_files_tab_quick_look_button_and_menu(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let local_doc = write_temp_file(&dir, "shared.pdf", b"%PDF-1.4\n");

    let (app, mut vcx) = open_demo(cx, "ready-shared-media");
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        app.demo_fill_shared_media(
            SharedMediaTab::Files,
            tab_messages(SharedMediaTab::Files),
            cx,
        );
    });
    settle(vcx);

    let (local_item, remote_msg) = app.read_with(vcx, |app, _| {
        let items = &app
            .session()
            .expect("session")
            .media
            .shared_media
            .tab_at(SharedMediaTab::Files)
            .expect("files tab")
            .items;
        (items[0].clone(), items[1].message_id)
    });
    assert_eq!(local_item.message_id, MessageId(210));
    assert_eq!(remote_msg, MessageId(209));
    set_local_file_path(&app, vcx, local_item.file.0, &local_doc);

    assert!(vcx.debug_bounds("shared-media-quick-look-210").is_some());
    assert!(vcx.debug_bounds("shared-media-quick-look-209").is_none());

    // Clicking Quick Look must preview without closing the panel or triggering the row jump.
    click_selector(vcx, "shared-media-quick-look-210");
    assert_previewed_with_space(vcx, &local_doc);
    assert!(app.read_with(vcx, |app, _| {
        app.shared_media_panel_open() && !app.viewer.state.is_open()
    }));

    // Verify context-menu item model & action in a fresh window.
    let (app, mut vcx) = open_demo(cx, "ready-shared-media");
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        app.demo_fill_shared_media(
            SharedMediaTab::Files,
            tab_messages(SharedMediaTab::Files),
            cx,
        );
    });
    settle(vcx);
    let (local_item, remote_item) = app.read_with(vcx, |app, _| {
        let items = &app
            .session()
            .expect("session")
            .media
            .shared_media
            .tab_at(SharedMediaTab::Files)
            .expect("files tab")
            .items;
        (items[0].clone(), items[1].clone())
    });
    set_local_file_path(&app, vcx, local_item.file.0, &local_doc);

    let (local_has_ql, remote_has_ql) = app.read_with(vcx, |app, _| {
        let local_facts = app.shared_media_menu_facts(&local_item);
        let remote_facts = app.shared_media_menu_facts(&remote_item);
        assert_eq!(local_facts.file, MenuFileView::OnDisk);
        (
            media_menu_items(&local_facts).contains(&MediaMenuItem::QuickLook),
            media_menu_items(&remote_facts).contains(&MediaMenuItem::QuickLook),
        )
    });
    assert!(local_has_ql);
    assert!(!remote_has_ql);

    app.update_in(vcx, |app, window, cx| {
        app.shared_media_menu_action(
            MediaMenuItem::QuickLook,
            local_item.message_id,
            local_item.file,
            window,
            cx,
        );
    });
    settle(vcx);
    assert_previewed_with_space(vcx, &local_doc);
}

#[gpui_kit::test]
fn downloads_panel_shows_quick_look_for_recent_only(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let report = write_temp_file(&dir, "report.pdf", b"%PDF-1.4\n");

    let (app, mut vcx) = open_demo(cx, "ready-downloads");
    let vcx = &mut vcx;
    set_local_file_path(&app, vcx, 25, &report);

    assert!(vcx.debug_bounds("download-quick-look-25").is_some());
    assert!(vcx.debug_bounds("download-quick-look-24").is_none());

    click_selector(vcx, "download-quick-look-25");
    assert_previewed_with_space(vcx, &report);
}

#[gpui_kit::test]
fn send_card_file_row_quick_look_and_caption_spaces(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let spec = write_temp_file(&dir, "spec.txt", b"send card document\n");
    let attachment = ComposerAttachment::pick(&spec, AttachmentKind::Document).expect("pick doc");

    let (app, mut vcx) = open_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        app.update_pending_attachments(|tray| *tray = vec![attachment.clone()])
            .expect("open chat");
        cx.notify();
    });
    settle(vcx);

    assert!(app.read_with(vcx, |app, _| app.send_box_shown()));
    assert!(vcx.debug_bounds("send-card-file-quick-look-0").is_some());
    click_selector(vcx, "send-card-file-quick-look-0");
    assert_previewed_with_space(vcx, &spec);

    // Spaces in Send Card caption enter text instead of firing ViewerQuickLook.
    let (app, mut vcx) = open_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    app.update_in(vcx, |app, _, cx| {
        app.update_pending_attachments(|tray| *tray = vec![attachment])
            .expect("open chat");
        cx.notify();
    });
    settle(vcx);
    vcx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            app.composer.update(cx, |input, cx| input.focus(window, cx));
        });
    });
    settle(vcx);
    vcx.simulate_input("hello world");
    settle(vcx);
    let caption = app.read_with(vcx, |app, cx| app.composer.read(cx).value().to_string());
    assert_eq!(caption, "hello world");
    assert!(vcx.previewed_file().is_none());
}

#[gpui_kit::test]
fn quick_look_refused_while_passcode_locked(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let local_txt = write_temp_file(&dir, "locked.txt", b"secret\n");

    let (app, mut vcx) = open_demo(cx, "ready-image-files");
    let vcx = &mut vcx;
    set_local_file_path(&app, vcx, 915, &local_txt);
    app.update_in(vcx, |app, _, cx| {
        assert!(app.open_file_viewer(CHAT, MessageId(903), cx));
        app.account.passcode.enabled = true;
        app.lock_by_passcode(cx);
    });
    settle(vcx);

    let space_handled = app.update_in(vcx, |app, window, cx| {
        app.preview_file(
            &local_txt,
            tr(keys::Q_OPS_COULD_NOT_PREVIEW_THE_FILE),
            window,
            cx,
        );
        app.preview_downloaded_file(FileId(915), window, cx);
        app.viewer_quick_look(window, cx)
    });
    assert!(!space_handled);
    assert!(vcx.previewed_file().is_none());
}

#[gpui_kit::test]
fn quick_look_refused_while_agent_injecting(cx: &mut TestAppContext) {
    let _lock = quill::locks::lock_or_recover(&TEST_LOCK);
    let _reset = InjectReset;
    let _ = guard::take_refusals();

    let dir = TempDir::new();
    let local_txt = write_temp_file(&dir, "agent.txt", b"no agent access\n");

    let (app, mut vcx) = open_demo(cx, "ready-chats");
    let vcx = &mut vcx;
    guard::set_injecting(true);
    app.update_in(vcx, |app, window, cx| {
        app.preview_file(
            &local_txt,
            tr(keys::Q_OPS_COULD_NOT_PREVIEW_THE_FILE),
            window,
            cx,
        );
    });
    settle(vcx);

    assert!(vcx.previewed_file().is_none());
    let refusals = guard::take_refusals();
    assert!(
        refusals
            .iter()
            .any(|msg| msg.contains("preview a file with Quick Look")),
        "expected Quick Look refusal, got {refusals:?}"
    );
}

#[gpui_kit::test]
fn quick_look_missing_or_non_local_file_shows_error_note(cx: &mut TestAppContext) {
    let dir = TempDir::new();
    let missing = dir.path().join("does-not-exist.pdf");

    // 1. Missing path -> error status note.
    {
        let (app, mut vcx) = open_demo(cx, "ready-chats");
        let vcx = &mut vcx;
        app.update_in(vcx, |app, window, cx| {
            app.preview_file(
                &missing,
                tr(keys::Q_OPS_COULD_NOT_PREVIEW_THE_FILE),
                window,
                cx,
            );
        });
        assert!(vcx.previewed_file().is_none());
        app.read_with(vcx, |app, _| {
            assert_eq!(app.connection.note().kind(), NoteKind::Error);
            assert_eq!(
                app.connection.note().text(),
                tr(keys::Q_OPS_COULD_NOT_PREVIEW_THE_FILE)
            );
        });
    }

    // 2. Directory path -> error status note.
    {
        let (app, mut vcx) = open_demo(cx, "ready-chats");
        let vcx = &mut vcx;
        app.update_in(vcx, |app, window, cx| {
            app.preview_file(
                dir.path(),
                tr(keys::Q_OPS_COULD_NOT_PREVIEW_THE_FILE),
                window,
                cx,
            );
        });
        assert!(vcx.previewed_file().is_none());
        app.read_with(vcx, |app, _| {
            assert_eq!(app.connection.note().kind(), NoteKind::Error);
            assert_eq!(
                app.connection.note().text(),
                tr(keys::Q_OPS_COULD_NOT_PREVIEW_THE_FILE)
            );
        });
    }

    // 3. Absent FileId -> error status note.
    {
        let (app, mut vcx) = open_demo(cx, "ready-chats");
        let vcx = &mut vcx;
        app.update_in(vcx, |app, window, cx| {
            app.preview_downloaded_file(FileId(999_999), window, cx);
        });
        assert!(vcx.previewed_file().is_none());
        app.read_with(vcx, |app, _| {
            assert_eq!(app.connection.note().kind(), NoteKind::Error);
            assert_eq!(
                app.connection.note().text(),
                tr(keys::Q_OPS_COULD_NOT_PREVIEW_THE_FILE)
            );
        });
    }
}
