//! Attaching media to the options of a new poll: a link, a sticker from the
//! panel, a picked photo, removal, and the rows shifting with their media.

use super::AttachTarget;
use crate::ui::app::QuillApp;
use crate::ui::dialogs::OptionMediaSlot;
use crate::ui::screenshot_demo::ScreenshotDemo;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::ids::FileId;
use quill::poll::PollOptionInput;
use std::path::PathBuf;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1000.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| crate::ui::shell::QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    (app, VisualTestContext::from_window(handle.into(), cx))
}

/// What the slot holds, comparable: a read in progress shows as `None`
/// here (`preparing` tells it apart).
fn slot(app: &QuillApp, index: usize) -> Option<PollOptionInput> {
    app.chat_ui.poll_dialog.as_ref().unwrap().options[index]
        .attach
        .media
        .ready()
        .cloned()
}

fn preparing(app: &QuillApp, index: usize) -> Option<String> {
    match &app.chat_ui.poll_dialog.as_ref().unwrap().options[index]
        .attach
        .media
    {
        OptionMediaSlot::Preparing(read) => Some(read.path.clone()),
        _ => None,
    }
}

#[gpui_kit::test]
fn a_link_is_attached_with_done_and_an_empty_one_is_refused(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        app.start_poll_option_link(AttachTarget::Row(1), window, cx);
        app.finish_poll_option_link(AttachTarget::Row(1), cx);
        assert_eq!(slot(app, 1), None);
        assert!(app.connection.status_note().contains("link"));

        let input = app.chat_ui.poll_dialog.as_ref().unwrap().options[1]
            .attach
            .link_input()
            .cloned()
            .unwrap();
        input.update(cx, |input, cx| {
            input.set_value("  https://example.com/tacos  ", window, cx)
        });
        app.finish_poll_option_link(AttachTarget::Row(1), cx);
        assert_eq!(
            slot(app, 1),
            Some(PollOptionInput::Link {
                url: "https://example.com/tacos".into()
            })
        );
        let dialog = app.chat_ui.poll_dialog.as_ref().unwrap();
        assert!(dialog.options[1].attach.link_input().is_none());
        // The draft carries it for the second option once it has text.
        let draft = dialog.draft(cx);
        assert_eq!(
            draft.options[1].media,
            Some(PollOptionInput::Link {
                url: "https://example.com/tacos".into()
            })
        );
    });
}

#[gpui_kit::test]
fn a_sticker_chosen_in_the_panel_goes_to_the_option_not_the_chat(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        // Nothing waits for a sticker: the pick is not taken.
        assert!(!app.route_poll_option_sticker(FileId(9), "x", (512, 512), cx));

        app.choose_poll_option_sticker(AttachTarget::Row(0), cx);
        assert!(app.pickers.media_panel.is_open());
        assert!(app.route_poll_option_sticker(FileId(9), "\u{1F600}", (512, 512), cx));
        assert_eq!(
            slot(app, 0),
            Some(PollOptionInput::Sticker {
                file_id: 9,
                width: 512,
                height: 512,
                emoji: "\u{1F600}".into()
            })
        );
        // Only one sticker was waited for.
        assert!(!app.route_poll_option_sticker(FileId(10), "x", (1, 1), cx));
    });
}

#[gpui_kit::test]
fn a_picked_photo_is_read_then_ready_and_a_text_file_is_refused(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let photo =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots/fixtures/demo-thumb.png");
    let shown = photo.to_string_lossy().into_owned();
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        app.take_poll_option_file(AttachTarget::Row(0), PathBuf::from("/tmp/notes.txt"), cx);
        assert_eq!(slot(app, 0), None);
        assert_eq!(preparing(app, 0), None);
        assert!(app.connection.status_note().contains("photo or a video"));

        app.take_poll_option_file(AttachTarget::Row(0), photo, cx);
        assert_eq!(preparing(app, 0), Some(shown.clone()));
        assert!(app.chat_ui.poll_dialog.as_ref().unwrap().media_preparing());
    });
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, _, _| {
        assert_eq!(slot(app, 0), Some(PollOptionInput::Photo { path: shown }));
        assert!(!app.chat_ui.poll_dialog.as_ref().unwrap().media_preparing());
    });
}

#[gpui_kit::test]
fn removing_a_row_keeps_the_media_with_its_option(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        app.add_poll_option_row(window, cx);
        let link_input = |url: &str| PollOptionInput::Link { url: url.into() };
        let link = |url: &str| OptionMediaSlot::Ready(link_input(url), None);
        {
            let dialog = app.chat_ui.poll_dialog.as_mut().unwrap();
            dialog.options[0].attach.media = link("a");
            dialog.options[2].attach.media = link("c");
            dialog.options[2].attach.mode = crate::ui::dialogs::AttachMode::Menu;
            dialog.options[2].correct = true;
        }
        app.remove_poll_option_row(1, cx);
        let dialog = app.chat_ui.poll_dialog.as_ref().unwrap();
        let media: Vec<_> = dialog
            .options
            .iter()
            .map(|row| row.attach.media.ready().cloned())
            .collect();
        assert_eq!(media, vec![Some(link_input("a")), Some(link_input("c"))]);
        assert!(
            matches!(
                dialog.options[1].attach.mode,
                crate::ui::dialogs::AttachMode::Menu
            ),
            "the open menu follows its row"
        );
        assert_eq!(dialog.correct_rows(), [1], "so does the correct mark");
        app.clear_poll_option_media(AttachTarget::Row(0), cx);
        assert_eq!(slot(app, 0), None);
    });
}

#[gpui_kit::test]
fn the_option_added_to_a_sent_poll_takes_media_too(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.open_poll_add_option(quill::ids::ChatId(11), quill::ids::MessageId(1), window, cx);
        app.start_poll_option_link(AttachTarget::Added, window, cx);
        let input = app
            .message_ui
            .poll_add_option
            .as_ref()
            .unwrap()
            .attach
            .link_input()
            .cloned()
            .unwrap();
        input.update(cx, |input, cx| input.set_value("example.com", window, cx));
        app.finish_poll_option_link(AttachTarget::Added, cx);
        let attach = &app.message_ui.poll_add_option.as_ref().unwrap().attach;
        assert_eq!(
            attach.media.ready(),
            Some(&PollOptionInput::Link {
                url: "example.com".into()
            })
        );
        // A sticker choice on the added option is routed there, and only one
        // slot waits at a time.
        app.choose_poll_option_sticker(AttachTarget::Added, cx);
        assert!(app.route_poll_option_sticker(FileId(5), "x", (1, 1), cx));
        assert!(matches!(
            app.message_ui
                .poll_add_option
                .as_ref()
                .unwrap()
                .attach
                .media
                .ready(),
            Some(PollOptionInput::Sticker { file_id: 5, .. })
        ));
    });
}

#[gpui_kit::test]
fn emoji_picked_in_the_panel_go_to_the_option_field_with_a_token(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        // Nothing waits: the pick is not taken.
        assert!(!app.route_poll_option_emoji("x", window, cx));
        assert!(!app.route_poll_option_custom_emoji("x", 1, window, cx));

        app.choose_poll_option_emoji(AttachTarget::Row(1), cx);
        assert!(app.pickers.media_panel.is_open());
        assert!(app.route_poll_option_emoji("\u{1F600}", window, cx));
        assert!(app.route_poll_option_custom_emoji("\u{2B50}", 5368324170671202286, window, cx));
        let dialog = app.chat_ui.poll_dialog.as_ref().unwrap();
        let field = dialog.options[1].input.read(cx);
        assert_eq!(field.value().as_ref(), "\u{1F600}\u{2B50}");
        assert_eq!(field.tokens().len(), 1);
        // The option reaches the draft as composer markup with the emoji.
        let draft = dialog.draft(cx);
        assert_eq!(
            draft.options[1].text,
            "\u{1F600}![\u{2B50}](tg://emoji?id=5368324170671202286)"
        );
        assert_eq!(draft.options[0].text, "");
    });
}

#[gpui_kit::test]
fn a_slot_is_found_by_its_id_after_an_earlier_row_is_removed(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        app.add_poll_option_row(window, cx);
        app.add_poll_option_row(window, cx);
        let asked = app.chat_ui.poll_dialog.as_ref().unwrap().options[2]
            .attach
            .id;
        assert_eq!(app.target_of_attach(asked), Some(AttachTarget::Row(2)));
        app.remove_poll_option_row(0, cx);
        assert_eq!(
            app.target_of_attach(asked),
            Some(AttachTarget::Row(1)),
            "the file lands on the row that asked, not on whatever is at its old index"
        );
        app.remove_poll_option_row(1, cx);
        assert_eq!(app.target_of_attach(asked), None, "its row is gone");
    });
}

#[gpui_kit::test]
fn a_pick_for_a_removed_option_is_dropped_and_the_panel_has_one_recipient(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        app.add_poll_option_row(window, cx);
        // The second option takes the panel from the first.
        app.choose_poll_option_sticker(AttachTarget::Row(0), cx);
        app.choose_poll_option_sticker(AttachTarget::Row(1), cx);
        assert!(app.route_poll_option_sticker(FileId(1), "x", (1, 1), cx));
        assert_eq!(slot(app, 0), None, "the first option no longer waits");
        assert!(matches!(
            slot(app, 1),
            Some(PollOptionInput::Sticker { file_id: 1, .. })
        ));
        // Its row goes while the panel waits for it: the pick is dropped.
        app.choose_poll_option_sticker(AttachTarget::Row(2), cx);
        app.remove_poll_option_row(2, cx);
        assert!(!app.route_poll_option_sticker(FileId(2), "x", (1, 1), cx));
        assert_eq!(
            app.pickers.poll_pick,
            crate::ui::dialogs::PollPick::None,
            "nobody waits for the next sticker"
        );
    });
}

#[gpui_kit::test]
fn closing_the_panel_ends_the_wait_for_a_sticker_or_emoji(cx: &mut TestAppContext) {
    use crate::ui::dialogs::PollPick;
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        app.choose_poll_option_sticker(AttachTarget::Row(0), cx);
        assert!(matches!(app.pickers.poll_pick, PollPick::Sticker(_)));
        app.close_media_panel(cx);
        assert_eq!(app.pickers.poll_pick, PollPick::None);
        // A panel opened later does not route its pick into that option.
        app.open_media_panel(crate::ui::media_panel::PanelTab::Stickers, cx);
        assert!(!app.route_poll_option_sticker(FileId(9), "x", (1, 1), cx));
        app.choose_poll_option_emoji(AttachTarget::Row(1), cx);
        app.close_media_panel(cx);
        assert_eq!(app.pickers.poll_pick, PollPick::None);
    });
}

#[gpui_kit::test]
fn removing_a_row_cancels_the_read_of_its_picked_file(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let photo =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/screenshots/fixtures/demo-thumb.png");
    app.update_in(&mut vcx, |app, window, cx| {
        app.demo_take_polls();
        app.open_poll_dialog(window, cx);
        app.add_poll_option_row(window, cx);
        app.take_poll_option_file(AttachTarget::Row(2), photo, cx);
        assert!(preparing(app, 2).is_some());
        app.remove_poll_option_row(2, cx);
    });
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, _, _| {
        let dialog = app.chat_ui.poll_dialog.as_ref().unwrap();
        assert!(!dialog.media_preparing(), "the read went with its row");
        assert_eq!(slot(app, 0), None);
        assert_eq!(slot(app, 1), None, "no answer landed on another row");
    });
}
