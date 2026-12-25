//! The next send's attachments and options belong to the chat they were
//! chosen in: every way of opening another chat shows that chat's own
//! (docs/decisions/sweep-per-chat-composer.md). On a demo `QuillApp`
//! (gpui-kit's test support needs the `demo-capture` feature).
#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::composer_sends::SendSlot;
use crate::ui::keybindings::bind_keys;
use crate::ui::scheduled::{ScheduleTarget, picker_value};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::wall_clock::WallClock;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Context, Entity, Focusable, TestAppContext, VisualContext,
    VisualTestContext, Window, px, size,
};
use quill::composer::{AttachmentKind, ComposerAttachment, ComposerScheduling};
use quill::ids::{AccountKey, ChatId, MessageId, RequestId};
use quill::paid_messages::CanSend;
use quill::telegram::requests::SelfDestructSend;
use std::path::PathBuf;

/// The demo's open chat (a private chat) and two more from its list.
const A: ChatId = ChatId(11);
const B: ChatId = ChatId(12);
const C: ChatId = ChatId(13);
/// The one message in chat B.
const B_LAST: MessageId = MessageId(40);

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let demo = ScreenshotDemo::named("ready-chats");
    let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
        let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, cx| window.render_frame(cx));
    vcx.run_until_parked();
    (app, vcx)
}

fn photo(name: &str) -> ComposerAttachment {
    ComposerAttachment {
        id: Default::default(),
        path: std::env::temp_dir().join(name),
        kind: AttachmentKind::Photo,
        file_name: name.into(),
        spoiler: false,
        extras: Default::default(),
    }
}

/// In the open chat: a photo in the tray, a timer, caption above, a
/// schedule, previews off and "send silently".
fn choose_everything(app: &mut QuillApp) {
    app.update_pending_send(|send| {
        send.attachments.push(photo("a.jpg"));
        send.self_destruct = Some(SelfDestructSend::Timer(5));
        send.caption_above = true;
        send.scheduling = ComposerScheduling::SendWhenOnline;
        send.preview.disabled = true;
    })
    .expect("an open chat");
    app.toggle_composer_silent();
}

/// Nothing chosen in the open chat leaks into what it shows or sends.
fn assert_nothing_chosen(app: &QuillApp, path: &str) {
    assert!(
        app.pending_attachments().is_empty(),
        "{path}: attachment leaked"
    );
    let send = app.pending_send();
    assert!(send.self_destruct.is_none(), "{path}: self-destruct leaked");
    assert!(!send.caption_above, "{path}: caption-above leaked");
    let options = app.composer_send_options(Default::default());
    assert!(
        matches!(options.scheduling, ComposerScheduling::None),
        "{path}: schedule leaked"
    );
    assert!(
        !options.link_preview_disabled,
        "{path}: preview choice leaked"
    );
    assert!(!options.disable_notification, "{path}: silent leaked");
}

fn open_chat(app: &QuillApp) -> Option<ChatId> {
    app.session().and_then(|session| session.open_chat_id())
}

#[gpui_kit::test]
fn a_chat_switch_shows_the_other_chats_choices_and_back_restores_them(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        choose_everything(app);
        app.select_listed_chat(B, window, cx);
        assert_eq!(open_chat(app), Some(B));
        assert_nothing_chosen(app, "chat list");
        // Back in A, its tray and choices wait where they were left, like
        // its text draft (the tray sits in the compose area, which
        // tdesktop keeps per chat).
        app.select_listed_chat(A, window, cx);
        assert_eq!(app.pending_attachments().len(), 1);
        let options = app.composer_send_options(Default::default());
        assert!(matches!(
            options.scheduling,
            ComposerScheduling::SendWhenOnline
        ));
        assert!(options.link_preview_disabled);
        assert!(options.disable_notification);
        assert_eq!(
            app.pending_send().self_destruct,
            Some(SelfDestructSend::Timer(5))
        );
    });
}

type OpenPath = fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>);

#[gpui_kit::test]
fn every_way_of_opening_a_chat_shows_its_own_choices(cx: &mut TestAppContext) {
    let paths: [(&str, OpenPath); 5] = [
        ("chat list", |app, window, cx| {
            app.select_listed_chat(B, window, cx)
        }),
        ("search result", |app, window, cx| {
            app.select_search_chat(B, window, cx)
        }),
        ("search message", |app, window, cx| {
            app.select_search_message(B, B_LAST, window, cx)
        }),
        ("story area", |app, _, cx| {
            app.story_area_open_message(B, B_LAST, cx)
        }),
        // Deep links, Settings > Ask a Question and new private chats are
        // opened by the driver once TDLib answers: nothing in the UI runs.
        ("driver", |app, _, _| {
            app.demo_session.as_mut().expect("demo").open_chat(B);
        }),
    ];
    let (app, mut vcx) = new_app(cx);
    for (path, open) in paths {
        app.update_in(&mut vcx, |app, window, cx| {
            app.select_listed_chat(A, window, cx);
            if app.pending_attachments().is_empty() {
                choose_everything(app);
            }
            open(app, window, cx);
            assert_eq!(open_chat(app), Some(B), "{path}");
            assert_nothing_chosen(app, path);
        });
    }
}

#[gpui_kit::test]
fn a_send_starts_its_chat_over_and_keeps_the_silent_choice(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        app.update_pending_send(|send| {
            send.scheduling = ComposerScheduling::SendWhenOnline;
            send.preview.disabled = true;
        })
        .expect("an open chat");
        app.toggle_composer_silent();
        app.composer.update(cx, |input, cx| {
            input.set_value("see https://example.com", window, cx)
        });
        assert!(app.just_send_by_key(window, cx));
        // tdesktop clears the draft and its preview choice after a send.
        let options = app.composer_send_options(Default::default());
        assert!(matches!(options.scheduling, ComposerScheduling::None));
        assert!(!options.link_preview_disabled);
        // The silent choice is the chat's, not the message's.
        assert!(options.disable_notification);
    });
}

#[gpui_kit::test]
fn silent_follows_each_chats_default_and_its_own_override(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let session = app.demo_session.as_mut().expect("demo");
        session.sync.set_default_silent(C.0, true);
        app.select_listed_chat(C, window, cx);
        assert!(
            app.composer_effective_silent(),
            "C sends silently by default"
        );
        app.toggle_composer_silent();
        assert!(!app.composer_effective_silent(), "turned on sound for C");
        app.select_listed_chat(B, window, cx);
        assert!(!app.composer_effective_silent(), "B has its own default");
        app.toggle_composer_silent();
        assert!(app.composer_effective_silent(), "B silenced");
        app.select_listed_chat(C, window, cx);
        assert!(!app.composer_effective_silent(), "C kept its choice");
        app.select_listed_chat(B, window, cx);
        assert!(app.composer_effective_silent(), "B kept its choice");
        // Toggled back to the default, nothing is left over.
        app.toggle_composer_silent();
        assert_eq!(
            app.session()
                .and_then(|s| s.sync.silent_choice(&s.account, B.0)),
            None
        );
    });
}

#[gpui_kit::test]
fn a_chat_window_keys_its_choices_by_chat_not_by_window(cx: &mut TestAppContext) {
    let (app, vcx) = new_app(cx);
    let main: AnyWindowHandle = vcx.window_handle();
    drop(vcx);
    cx.update_window(main, |_, window, cx| {
        app.update(cx, |app, cx| {
            app.select_listed_chat(A, window, cx);
            app.update_pending_attachments(|tray| tray.push(photo("a.jpg")))
                .expect("an open chat");
            app.open_chat_in_new_window(B, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    let other = cx
        .windows()
        .into_iter()
        .find(|handle| handle.window_id() != main.window_id())
        .expect("B's window");
    cx.update_window(other, |_, window, cx| window.render_frame(cx))
        .unwrap();
    app.update(cx, |app, _| {
        // B's window: B's (empty) tray, then a file attached there.
        app.set_window_scope(Some(B));
        assert_eq!(open_chat(app), Some(B));
        assert!(app.pending_attachments().is_empty());
        app.update_pending_attachments(|tray| tray.push(photo("b.jpg")))
            .expect("B is open in its window");
        // The main window still shows A's tray only.
        app.set_window_scope(None);
        assert_eq!(open_chat(app), Some(A));
        let names: Vec<_> = app
            .pending_attachments()
            .iter()
            .map(|attachment| attachment.file_name.clone())
            .collect();
        assert_eq!(names, ["a.jpg"]);
        // B's choice is stored under B, whichever window is drawing.
        let b = SendSlot {
            account: app.session().expect("demo").account.clone(),
            draft: quill::composer::DraftTopic::Chat.key(B.0),
        };
        assert_eq!(app.composer_sends.get(&b).attachments.len(), 1);
    });
}

/// Make the demo session another account: same chats, same chat ids, as
/// when two accounts share a group or talk to the same user.
fn become_account(app: &mut QuillApp, key: &AccountKey) {
    app.demo_session.as_mut().expect("demo").account = key.clone();
}

fn second_account() -> AccountKey {
    AccountKey::new("account-1").expect("a valid key")
}

fn slot_of(account: &AccountKey, chat: ChatId) -> SendSlot {
    SendSlot {
        account: account.clone(),
        draft: quill::composer::DraftTopic::Chat.key(chat.0),
    }
}

/// A real picture file in a scratch directory (picked paths must exist).
fn picture(name: &str) -> PathBuf {
    let dir = quill::scratch::process_dir("quill-composer-sends");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    image::RgbaImage::from_pixel(8, 4, image::Rgba([1, 2, 3, 255]))
        .save(&path)
        .unwrap();
    std::fs::canonicalize(path).unwrap()
}

fn attachment_at(path: PathBuf, kind: AttachmentKind) -> ComposerAttachment {
    ComposerAttachment {
        id: Default::default(),
        file_name: path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file")
            .into(),
        path,
        kind,
        spoiler: false,
        extras: Default::default(),
    }
}

fn history_len(app: &QuillApp, chat: ChatId) -> usize {
    app.demo_session
        .as_ref()
        .and_then(|session| session.histories.get(&chat.0))
        .map_or(0, |history| history.messages.len())
}

#[gpui_kit::test]
fn another_account_never_sees_this_accounts_choices_for_the_same_chat_id(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let first = app.session().expect("demo").account.clone();
        let second = second_account();
        app.select_listed_chat(A, window, cx);
        choose_everything(app);
        // Account B on screen with the same chat id open: nothing of A's.
        become_account(app, &second);
        assert_eq!(open_chat(app), Some(A));
        assert_nothing_chosen(app, "other account");
        app.update_pending_attachments(|tray| tray.push(photo("b.jpg")))
            .expect("an open chat");
        // Back to A: its tray and options, and not B's file.
        become_account(app, &first);
        let names: Vec<_> = app
            .pending_attachments()
            .iter()
            .map(|attachment| attachment.file_name.clone())
            .collect();
        assert_eq!(names, ["a.jpg"]);
        let options = app.composer_send_options(Default::default());
        assert!(matches!(
            options.scheduling,
            ComposerScheduling::SendWhenOnline
        ));
        assert!(options.disable_notification);
        // B (now in the background) kept its own.
        assert_eq!(
            app.composer_sends
                .get(&slot_of(&second, A))
                .attachments
                .len(),
            1
        );
        // B logs out: its choices go, A's stay.
        app.forget_account_sends(&second);
        assert!(
            app.composer_sends
                .get(&slot_of(&second, A))
                .attachments
                .is_empty()
        );
        assert_eq!(app.pending_attachments().len(), 1);
        assert!(app.composer_effective_silent());
    });
}

#[gpui_kit::test]
fn a_cover_picked_after_a_chat_switch_lands_in_the_chat_it_was_picked_for(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let cover = picture("cover.png");
        let clip_a = std::env::temp_dir().join("a.mp4");
        let clip_b = std::env::temp_dir().join("b.mp4");
        app.select_listed_chat(A, window, cx);
        app.update_pending_attachments(|tray| {
            tray.push(attachment_at(clip_a.clone(), AttachmentKind::Video))
        });
        // "Edit Cover" in A; the picker answers once the user is in B,
        // whose tray has a video at the same place.
        let picked_for = app.tray_item(0).expect("A's video");
        app.select_listed_chat(B, window, cx);
        app.update_pending_attachments(|tray| {
            tray.push(attachment_at(clip_b.clone(), AttachmentKind::Video))
        });
        app.set_attachment_cover(&picked_for, &cover, cx);
        assert_eq!(
            app.pending_attachments()[0].extras.cover,
            None,
            "B untouched"
        );
        app.select_listed_chat(A, window, cx);
        assert_eq!(
            app.pending_attachments()[0].extras.cover.as_deref(),
            Some(cover.as_path()),
            "A got the cover"
        );
        // A video that left its place meanwhile gets nothing.
        let stale = app.tray_item(0).expect("A's video");
        app.update_pending_attachments(|tray| {
            tray[0] = attachment_at(clip_b.clone(), AttachmentKind::Video)
        });
        app.set_attachment_cover(&stale, &cover, cx);
        assert_eq!(app.pending_attachments()[0].extras.cover, None);
    });
}

#[gpui_kit::test]
fn a_photo_edit_saved_after_a_chat_switch_replaces_the_photo_it_was_opened_on(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app(cx);
    let photo_a = picture("edit-a.png");
    let photo_b = picture("edit-b.png");
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        app.update_pending_attachments(|tray| {
            tray.push(attachment_at(photo_a.clone(), AttachmentKind::Photo))
        });
        app.open_photo_editor(0, cx);
    });
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, window, cx| {
        assert!(app.viewer.photo_editor.is_some());
        app.select_listed_chat(B, window, cx);
        app.update_pending_attachments(|tray| {
            tray.push(attachment_at(photo_b.clone(), AttachmentKind::Photo))
        });
        app.save_photo_editor(window, cx);
    });
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, window, cx| {
        assert_eq!(app.pending_attachments()[0].path, photo_b, "B untouched");
        app.select_listed_chat(A, window, cx);
        let edited = &app.pending_attachments()[0];
        assert_ne!(edited.path, photo_a, "A has the edited copy");
        assert_eq!(edited.file_name, "edit-a.png");
        let _ = std::fs::remove_file(&edited.path);
    });
}

/// The picker is the chat's (`ChatUi`, round 7): a chat switch drops it,
/// so a confirm afterwards neither sends B's text nor schedules A's.
#[gpui_kit::test]
fn a_schedule_picker_left_by_a_chat_switch_is_dropped_and_sends_nothing(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        // The picker opens at 01:15, which went by once already as CDT.
        cx.set_global(WallClock::chicago_repeated_hour());
        app.select_listed_chat(A, window, cx);
        // The "Schedule" shortcut sends once a time is confirmed.
        app.open_schedule_picker(ScheduleTarget::ComposerThenSend { effect: 0 }, window, cx);
        app.select_listed_chat(B, window, cx);
        app.composer
            .update(cx, |input, cx| input.set_value("for B", window, cx));
        assert!(
            app.chat_ui.schedule_picker.as_ref().is_none(),
            "A's picker went with A"
        );
        let before = history_len(app, B);
        app.confirm_schedule_picker(window, cx);
        assert!(matches!(
            app.pending_send().scheduling,
            ComposerScheduling::None
        ));
        assert_eq!(history_len(app, B), before, "B's text was not sent");
        app.select_listed_chat(A, window, cx);
        assert_eq!(app.pending_send().scheduling, ComposerScheduling::None);
    });
}

#[gpui_kit::test]
fn a_schedule_in_the_repeated_hour_confirmed_unchanged_keeps_its_pass(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        // The evening before, a message is set for 01:20 CST, the second
        // showing of 01:20.
        let second_pass = WallClock::CHICAGO_FALL_BACK + 1200;
        cx.set_global(WallClock::chicago_at(
            WallClock::CHICAGO_FALL_BACK - 6 * 3600,
        ));
        app.select_listed_chat(A, window, cx);
        app.update_pending_send(|send| send.scheduling = ComposerScheduling::at(second_pass));
        app.open_schedule_picker(ScheduleTarget::Composer, window, cx);
        app.confirm_schedule_picker(window, cx);
        assert_eq!(
            app.pending_send().scheduling,
            ComposerScheduling::at(second_pass)
        );
    });
}

#[gpui_kit::test]
fn a_time_picked_just_before_its_first_showing_takes_the_second(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        // 01:29:58 CDT: 01:30 CDT is two seconds off, too soon to schedule,
        // and the clock shows 01:30 again an hour later, as CST.
        let first_pass = WallClock::CHICAGO_FALL_BACK - 1800;
        cx.set_global(WallClock::chicago_at(first_pass - 2));
        app.select_listed_chat(A, window, cx);
        app.open_schedule_picker(ScheduleTarget::Composer, window, cx);
        let value = picker_value(first_pass, cx).expect("a picker value");
        let date = app
            .chat_ui
            .schedule_picker
            .as_ref()
            .map(|picker| picker.date.state.clone())
            .expect("the picker");
        date.update(cx, |state, cx| state.set_date_time(value, window, cx));
        app.confirm_schedule_picker(window, cx);
        assert!(
            app.chat_ui.schedule_picker.as_ref().is_none(),
            "no \"too soon\""
        );
        assert_eq!(
            app.pending_send().scheduling,
            ComposerScheduling::at(WallClock::CHICAGO_FALL_BACK + 1800)
        );
    });
}

#[gpui_kit::test]
fn a_price_saved_after_a_chat_switch_goes_to_the_chat_the_box_opened_in(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        app.open_price_dialog(window, cx);
        let input = app
            .composer_ui
            .send_box
            .price
            .as_ref()
            .expect("the box")
            .input
            .clone();
        app.select_listed_chat(B, window, cx);
        input.update(cx, |input, cx| input.set_value("10", window, cx));
        assert!(app.submit_price_dialog(cx));
        assert_eq!(app.pending_send().paid_stars, 0, "B untouched");
        app.select_listed_chat(A, window, cx);
        assert_eq!(app.pending_send().paid_stars, 10);
    });
}

#[gpui_kit::test]
fn pay_sends_only_in_the_chat_and_account_it_was_asked_in(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        let session = app.demo_session.as_mut().expect("demo");
        session.payments.paid_messages.record_answer(
            A.0,
            CanSend::HasPaidMessages { stars: 25 },
            1,
            false,
        );
        // Another chat by the time Pay is pressed: nothing is sent there.
        assert!(app.paid_send_waits(A, "hello", Default::default(), None, cx));
        app.select_listed_chat(B, window, cx);
        let before = history_len(app, B);
        app.confirm_paid_send(window, cx);
        assert!(app.paid_messages.confirm.composer().is_none());
        assert_eq!(history_len(app, B), before);
        // Another account with the same chat id open: nothing either.
        app.select_listed_chat(A, window, cx);
        let first = app.session().expect("demo").account.clone();
        assert!(app.paid_send_waits(A, "hello", Default::default(), None, cx));
        become_account(app, &second_account());
        let before = history_len(app, A);
        app.confirm_paid_send(window, cx);
        assert_eq!(history_len(app, A), before);
        // In the chat it was asked in, Pay sends.
        become_account(app, &first);
        assert!(app.paid_send_waits(A, "hello", Default::default(), None, cx));
        app.confirm_paid_send(window, cx);
        assert_eq!(history_len(app, A), before + 1);
    });
}

#[gpui_kit::test]
fn an_entry_back_to_nothing_chosen_is_dropped(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        assert_eq!(app.composer_sends.slot_count(), 0);
        app.update_pending_send(|send| send.preview.disabled = true);
        assert_eq!(app.composer_sends.slot_count(), 1);
        app.update_pending_send(|send| send.preview.disabled = false);
        assert_eq!(app.composer_sends.slot_count(), 0, "preview back on");
        app.update_pending_attachments(|tray| tray.push(photo("a.jpg")));
        app.remove_attachment(0, cx);
        assert_eq!(app.composer_sends.slot_count(), 0, "last file removed");
        app.update_pending_send(|send| send.scheduling = ComposerScheduling::SendWhenOnline);
        app.update_pending_send(|send| send.scheduling = ComposerScheduling::None);
        assert_eq!(app.composer_sends.slot_count(), 0, "schedule cleared");
    });
}

#[gpui_kit::test]
fn a_file_another_tray_holds_keeps_its_checks_when_one_tray_drops_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let shared = photo("shared.mp4");
        app.select_listed_chat(A, window, cx);
        app.update_pending_attachments(|tray| tray.push(shared.clone()));
        app.select_listed_chat(B, window, cx);
        app.update_pending_attachments(|tray| tray.push(shared.clone()));
        app.composer_sends
            .reads
            .sound
            .set_done(shared.path.clone(), ());
        app.clear_attachment(cx);
        assert!(
            !app.composer_sends.reads.sound.is_unread(&shared.path),
            "A's tray still holds it"
        );
        app.select_listed_chat(A, window, cx);
        app.clear_attachment(cx);
        assert!(app.composer_sends.reads.sound.is_unread(&shared.path));
    });
}

#[gpui_kit::test]
fn a_file_picker_answered_after_a_chat_switch_fills_the_chat_it_was_opened_in(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let file = picture("late.png");
        app.select_listed_chat(A, window, cx);
        let asked_in = app.send_slot().expect("an open chat");
        app.select_listed_chat(B, window, cx);
        app.attach_picked_in(&asked_in, vec![file.clone()], true, cx);
        assert!(app.pending_attachments().is_empty(), "B stays empty");
        let in_a = app.composer_sends.get(&asked_in);
        assert_eq!(in_a.attachments.len(), 1, "A got the file");
        assert!(in_a.attachments.iter().all(|a| a.path == file));
        app.select_listed_chat(A, window, cx);
        assert_eq!(app.pending_attachments().len(), 1);
    });
}

#[gpui_kit::test]
fn a_file_picker_answer_for_a_gone_account_or_chat_is_dropped(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let file = picture("gone.png");
        app.select_listed_chat(A, window, cx);
        let account = app.send_slot().expect("an open chat").account;
        // No such chat in the account on screen.
        let no_chat = slot_of(&account, ChatId(9_999));
        app.attach_picked_in(&no_chat, vec![file.clone()], false, cx);
        assert!(app.composer_sends.get(&no_chat).attachments.is_empty());
        // An account that is neither on screen nor in the background.
        let other = slot_of(&second_account(), B);
        app.attach_picked_in(&other, vec![file], false, cx);
        assert!(app.composer_sends.get(&other).attachments.is_empty());
        assert_eq!(app.composer_sends.slot_count(), 0);
    });
}

#[gpui_kit::test]
fn the_choices_go_when_the_session_leaves_ready_without_a_logout(cx: &mut TestAppContext) {
    use quill::telegram::envelope::AuthorizationState as Auth;
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        choose_everything(app);
        // Still signed in: Ready to Ready keeps them.
        app.forget_sends_after_auth(&Auth::Ready, false);
        assert_eq!(app.pending_attachments().len(), 1);
        // A phone-number prompt that was never a Ready session keeps them.
        app.demo_session.as_mut().expect("demo").auth = Auth::WaitPhoneNumber;
        app.forget_sends_after_auth(&Auth::WaitTdlibParameters, false);
        assert_eq!(app.pending_attachments().len(), 1);
        // Ready to WaitPhoneNumber (session terminated): gone.
        app.forget_sends_after_auth(&Auth::Ready, false);
        assert_eq!(app.composer_sends.slot_count(), 0);
        assert_nothing_chosen(app, "after the session ended");
        // Ready to Closed (bridge lost): gone too.
        choose_everything(app);
        app.demo_session.as_mut().expect("demo").auth = Auth::Closed;
        app.forget_sends_after_auth(&Auth::Ready, false);
        assert_eq!(app.composer_sends.slot_count(), 0);
    });
}

#[gpui_kit::test]
fn a_pending_check_for_another_chats_file_does_not_block_a_send_here(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        let in_a = photo("checking-a.mp4");
        app.update_pending_send(|send| send.attachments.push(in_a.clone()))
            .expect("an open chat");
        let send_box = &mut app.composer_sends.reads;
        send_box.sound.start(in_a.path.clone(), 1, Vec::new());
        send_box.thumbnails.start(in_a.path.clone(), 1, Vec::new());
        assert!(app.tray_videos_checking(), "A waits on its own file");
        assert!(app.tray_thumbnails_pending());
        app.select_listed_chat(B, window, cx);
        assert!(!app.tray_videos_checking(), "B is not held by A's probe");
        assert!(!app.tray_thumbnails_pending());
        app.select_listed_chat(A, window, cx);
        assert!(app.tray_videos_checking());
    });
}

#[gpui_kit::test]
fn a_session_closing_over_two_polls_ends_like_one_that_closed_at_once(cx: &mut TestAppContext) {
    use quill::telegram::envelope::AuthorizationState as Auth;
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(A, window, cx);
        choose_everything(app);
        // Poll 1: Ready to Closing keeps them (still on its way out).
        app.demo_session.as_mut().expect("demo").auth = Auth::Closing;
        app.forget_sends_after_auth(&Auth::Ready, false);
        assert_eq!(app.pending_attachments().len(), 1);
        // Poll 2: Closing to Closed drops them.
        app.demo_session.as_mut().expect("demo").auth = Auth::Closed;
        app.forget_sends_after_auth(&Auth::Closing, false);
        assert_eq!(app.composer_sends.slot_count(), 0);
        // Batched Ready to Closed drops them too.
        choose_everything(app);
        app.forget_sends_after_auth(&Auth::Ready, false);
        assert_eq!(app.composer_sends.slot_count(), 0);
    });
}

/// Apply a TDLib update to the demo session.
fn apply_json(app: &mut QuillApp, json: &str) {
    // Numbered after the seed's updates, which would drop it as old.
    let last = app
        .demo_session
        .as_ref()
        .map_or(0, |session| session.last_seq);
    app.demo_ui
        .seq
        .fetch_max(last, std::sync::atomic::Ordering::Relaxed);
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
    let owned = quill::telegram::client::copy_and_parse(json, &app.demo_ui.seq, &sink)
        .expect("a valid update");
    app.demo_session
        .as_mut()
        .expect("a demo session")
        .apply(owned);
}

/// A group where the viewer is a plain member under a 30 s slow mode,
/// with no wait running yet.
fn slow_group(app: &mut QuillApp) -> ChatId {
    const ID: i64 = 7701;
    for json in [
        format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{ID},"title":"Slow Club","type":{{"@type":"chatTypeSupergroup","supergroup_id":{ID},"is_channel":false}},"unread_count":0}}}}"#
        ),
        format!(
            r#"{{"@type":"updateChatPosition","chat_id":{ID},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"1","is_pinned":false}}}}"#
        ),
        format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{ID},"is_forum":false,"member_count":3,"status":{{"@type":"chatMemberStatusMember"}}}}}}"#
        ),
        format!(
            r#"{{"@type":"updateSupergroupFullInfo","supergroup_id":{ID},"supergroup_full_info":{{"@type":"supergroupFullInfo","description":"","member_count":3,"slow_mode_delay":30,"slow_mode_delay_expires_in":0,"linked_chat_id":0}}}}"#
        ),
    ] {
        apply_json(app, &json);
    }
    ChatId(ID)
}

#[gpui_kit::test]
fn slow_mode_refuses_a_send_of_more_than_one_message_and_keeps_the_tray(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    app.update_in(&mut vcx, |app, window, cx| {
        let group = slow_group(app);
        app.select_listed_chat(group, window, cx);
        assert_eq!(app.open_chat_id(), Some(group));
        assert!(app.session().is_some_and(|s| s.slow_mode_applies(group)));
        // Eleven photos make two albums.
        app.update_pending_attachments(|tray| {
            tray.extend(
                (0..11).map(|i| {
                    attachment_at(picture(&format!("slow-{i}.png")), AttachmentKind::Photo)
                }),
            )
        });
        app.check_tray_videos(cx);
    });
    vcx.run_until_parked();
    app.update_in(&mut vcx, |app, window, cx| {
        let group = slow_group(app);
        let before = history_len(app, group);
        app.submit_composer("caption".into(), Default::default(), window, cx);
        assert_eq!(history_len(app, group), before, "nothing went");
        assert_eq!(app.pending_attachments().len(), 11, "the tray stays");
        assert_eq!(
            app.connection.note().text(),
            quill::lang::tr(quill::lang::keys::SLOWMODE_NO_MANY)
        );
        // One album is one message, which slow mode lets through.
        app.update_pending_attachments(|tray| tray.truncate(10));
        app.submit_composer("caption".into(), Default::default(), window, cx);
        assert!(app.pending_attachments().is_empty(), "the album went");
    });
}

/// A send whose files were still being prepared when another account came
/// on screen fails: the error belongs to that account, so the account on
/// screen is not told (docs/decisions/account-scoped-ui-state.md).
#[gpui_kit::test]
fn a_background_accounts_failed_preparation_does_not_toast_the_screen(cx: &mut TestAppContext) {
    use crate::ui::send_prep::SendOrigin;
    let (app, mut vcx) = new_app(cx);
    app.update(&mut vcx, |app, cx| {
        let screen = app.session().expect("demo session").account.clone();
        let other = AccountKey(format!("{}-other", screen.0));
        let finish = |app: &mut QuillApp, account: AccountKey, cx: &mut Context<QuillApp>| {
            let slot = SendSlot {
                account,
                draft: quill::composer::DraftTopic::Chat.key(A.0),
            };
            let job = app.composer_sends.prep.begin(slot.clone()).expect("a job");
            let origin = SendOrigin::new(slot, A, String::new(), &[]);
            app.finish_media_prep(
                job,
                origin,
                Err(quill::composer::PrepareError::Unreadable),
                None,
                cx,
            );
        };
        finish(app, other, cx);
        assert_ne!(
            app.connection.note().kind(),
            crate::ui::status_note::NoteKind::Error,
            "the other account's failure is not the screen's"
        );
        finish(app, screen, cx);
        assert_eq!(
            app.connection.note().kind(),
            crate::ui::status_note::NoteKind::Error,
            "the screen's own failure still shows"
        );
    });
}

/// A render in flight: its token, and the job a tray photo holds.
fn rendering() -> (quill::composer::RenderToken, quill::composer::RenderJob) {
    let token = quill::composer::RenderToken::new();
    (token.clone(), quill::composer::RenderJob::new(token, ()))
}

/// 09-003: a Send held for a photo edit goes with that render, and a tray
/// that lost the rendering photo never lets a later render revive it.
#[test]
fn a_held_send_holds_only_while_its_render_runs() {
    use crate::ui::composer_sends::{PendingSend, SendOnce};
    let mut send = PendingSend::default();
    send.attachments.push(photo("held-a.png"));
    let (first, job) = rendering();
    send.attachments[0].extras.begin_render(job);
    assert!(send.hold_send("caption".into(), SendOnce::default()));
    assert!(send.send_is_held());
    let landed = send
        .end_render(&first, Some(std::path::Path::new("/tmp/held-a-edited.png")))
        .expect("the render is in the tray");
    assert_eq!(
        landed.held.map(|(text, _)| text),
        Some("caption".to_string()),
        "the last render lands the held send"
    );
    assert!(!send.send_is_held());

    // The rendering photo is removed: nothing holds, and the entry can go.
    let mut send = PendingSend::default();
    send.attachments.push(photo("held-b.png"));
    let (_second, job) = rendering();
    send.attachments[0].extras.begin_render(job);
    assert!(send.hold_send("gone".into(), SendOnce::default()));
    send.attachments.clear();
    assert!(!send.send_is_held());
    // A render started later is not the one the Send waited on.
    send.attachments.push(photo("held-c.png"));
    let (_third, job) = rendering();
    send.attachments[0].extras.begin_render(job);
    assert!(!send.send_is_held(), "no revival by another render");
}

/// A failed render drops the Send held on it: the unedited photo never goes.
#[test]
fn a_failed_render_drops_the_held_send() {
    use crate::ui::composer_sends::{PendingSend, SendOnce};
    let mut send = PendingSend::default();
    send.attachments.push(photo("held-d.png"));
    let (failing, job) = rendering();
    send.attachments[0].extras.begin_render(job);
    assert!(send.hold_send("text".into(), SendOnce::default()));
    let landed = send
        .end_render(&failing, None)
        .expect("the render is in the tray");
    assert!(landed.held.is_none());
    assert!(!send.send_is_held());
}

/// 02-002: the tray photo owns its render, so removing the photo (or a
/// later Done) drops the job and cancels the render.
#[test]
fn a_rendering_photo_owns_its_job() {
    use crate::ui::composer_sends::PendingSend;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Cancelled(Arc<AtomicBool>);
    impl Drop for Cancelled {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let job = |flag: &Arc<AtomicBool>| {
        quill::composer::RenderJob::new(
            quill::composer::RenderToken::new(),
            Cancelled(flag.clone()),
        )
    };
    let removed = Arc::new(AtomicBool::new(false));
    let mut send = PendingSend::default();
    send.attachments.push(photo("owned-a.png"));
    send.attachments[0].extras.begin_render(job(&removed));
    assert!(!removed.load(Ordering::SeqCst));
    send.attachments.clear();
    assert!(removed.load(Ordering::SeqCst), "removing the photo cancels");

    let first = Arc::new(AtomicBool::new(false));
    let mut send = PendingSend::default();
    send.attachments.push(photo("owned-b.png"));
    send.attachments[0].extras.begin_render(job(&first));
    send.attachments[0]
        .extras
        .begin_render(job(&Arc::new(AtomicBool::new(false))));
    assert!(
        first.load(Ordering::SeqCst),
        "a later Done cancels the first"
    );
}

/// A slot of chat 7's forum topic `topic`, for the draft-clear test.
fn forum_slot(topic: i32) -> SendSlot {
    SendSlot {
        account: AccountKey("a".into()),
        draft: quill::composer::DraftKey {
            chat_id: 7,
            topic: quill::composer::DraftTopic::Forum(topic),
        },
    }
}

/// Sweep r3-08 (14-004): an ack takes its own slot's pending clear and
/// never a neighbouring topic's.
#[test]
fn an_ack_takes_its_own_topics_clear_and_never_a_neighbours() {
    use crate::ui::composer_state::DraftClear;
    let chat = ChatId(7);
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    let (first, second) = (forum_slot(1), forum_slot(2));
    sends.set_draft_clear(&first, Some(DraftClear::of_text(chat, "one")));
    sends.set_draft_clear(&second, Some(DraftClear::of_text(chat, "two")));
    let account = first.account.clone();
    let unknown = MessageId(-90);
    // A third topic's send set no clear: its ack finds none, and the other
    // two stay for their own acks.
    assert_eq!(
        sends.take_draft_clear(&account, unknown, forum_slot(3).draft),
        None
    );
    assert!(sends.has_draft_clear(&first));
    assert!(sends.has_draft_clear(&second));
    assert_eq!(
        sends.take_draft_clear(&account, unknown, second.draft),
        Some((second.draft, DraftClear::of_text(chat, "two")))
    );
    assert_eq!(
        sends.take_draft_clear(&account, unknown, first.draft),
        Some((first.draft, DraftClear::of_text(chat, "one")))
    );
    assert!(!sends.has_draft_clear(&first));
}

/// Sweep r3-08 review (14-004): a reply sent from a supergroup's main
/// composer is acked under the replied-to message's topic, not the slot
/// the composer sent from. The ack finds the send by the temporary id its
/// request's answer gave the message, takes that clear, and names the
/// slot the draft is cleared in; a neighbour topic's clear stays.
#[test]
fn a_reply_from_the_main_composer_is_acked_under_another_topic() {
    use crate::ui::composer_state::DraftClear;
    let chat = ChatId(7);
    let account = AccountKey("a".into());
    let main = SendSlot {
        account: account.clone(),
        draft: quill::composer::DraftKey {
            chat_id: 7,
            topic: quill::composer::DraftTopic::Chat,
        },
    };
    let other_topic = forum_slot(2);
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    sends.set_draft_clear(
        &main,
        Some(DraftClear::of_text(chat, "reply").asked([RequestId(11)])),
    );
    sends.set_draft_clear(
        &other_topic,
        Some(DraftClear::of_text(chat, "neighbour").asked([RequestId(12)])),
    );
    // TDLib answers the reply's request with the temporary message.
    sends.note_send_answer(&account, RequestId(11), MessageId(-5));
    // The ack names the message's topic (Forum 3), which has no clear of
    // its own: the send's own clear is taken, from the main slot.
    let taken = sends.take_draft_clear(&account, MessageId(-5), forum_slot(3).draft);
    assert_eq!(
        taken.map(|(slot, clear)| (slot, clear.sent)),
        Some((main.draft, Some("reply".to_string())))
    );
    assert!(sends.has_draft_clear(&other_topic), "the neighbour stays");
    // An ack of a message no send made takes nothing of a topic it does
    // not name.
    assert_eq!(
        sends.take_draft_clear(&account, MessageId(-6), forum_slot(3).draft),
        None
    );
}

/// Sweep r3-08 round 3 (14-004): an album is one request answered once
/// per message. A text send pending in another slot keeps its clear while
/// the album's later items ack or fail, whichever order they arrive in.
fn album_and_text_in_two_slots() -> (
    crate::ui::composer_sends::ComposerSends,
    AccountKey,
    SendSlot,
) {
    use crate::ui::composer_state::DraftClear;
    let chat = ChatId(7);
    let main = forum_slot(1);
    let account = main.account.clone();
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    // The album's clear waits in topic 2's slot, the text's in topic 1's.
    let album_slot = forum_slot(2);
    sends.set_draft_clear(
        &album_slot,
        Some(DraftClear::whole_composer(chat).asked([RequestId(1)])),
    );
    sends.set_draft_clear(
        &main,
        Some(DraftClear::of_text(chat, "text").asked([RequestId(2)])),
    );
    sends.note_send_answer(&account, RequestId(1), MessageId(-1));
    sends.note_send_answer(&account, RequestId(1), MessageId(-2));
    sends.note_send_answer(&account, RequestId(2), MessageId(-3));
    (sends, account, main)
}

#[test]
fn a_later_album_ack_never_takes_a_neighbours_clear() {
    let (mut sends, account, main) = album_and_text_in_two_slots();
    let album = forum_slot(2);
    // The first item clears the album's draft, once.
    assert!(
        sends
            .take_draft_clear(&account, MessageId(-1), main.draft)
            .is_some()
    );
    // The second finds the spent entry by id: nothing to clear, and the
    // text's clear (the ack names its slot) stays.
    assert_eq!(
        sends.take_draft_clear(&account, MessageId(-2), main.draft),
        None
    );
    assert!(sends.has_draft_clear(&main));
    assert!(!sends.has_draft_clear(&album), "the album's entry is gone");
    let text = sends.take_draft_clear(&account, MessageId(-3), main.draft);
    assert_eq!(
        text.map(|(slot, clear)| (slot, clear.sent)),
        Some((main.draft, Some("text".to_string())))
    );
}

#[test]
fn a_later_album_failure_never_drops_a_neighbours_clear() {
    let (mut sends, account, main) = album_and_text_in_two_slots();
    assert!(
        sends
            .take_draft_clear(&account, MessageId(-1), main.draft)
            .is_some()
    );
    sends.fail_draft_clear(&account, MessageId(-2), main.draft);
    assert!(sends.has_draft_clear(&main), "the text's clear survives");
    assert!(
        sends
            .take_draft_clear(&account, MessageId(-3), main.draft)
            .is_some()
    );
    // A failed first item: the draft stays, the later ack clears nothing.
    let (mut sends, account, main) = album_and_text_in_two_slots();
    sends.fail_draft_clear(&account, MessageId(-1), main.draft);
    assert_eq!(
        sends.take_draft_clear(&account, MessageId(-2), main.draft),
        None
    );
    assert!(sends.has_draft_clear(&main));
}

/// An album and then a text sent from one composer slot: the text's clear
/// replaces the album's in the slot, and the album's acks (which name that
/// slot) find nothing to take, so the slot fallback never takes the text's
/// asked clear.
fn album_then_text_from_one_slot() -> (
    crate::ui::composer_sends::ComposerSends,
    AccountKey,
    SendSlot,
) {
    use crate::ui::composer_state::DraftClear;
    let chat = ChatId(7);
    let slot = forum_slot(1);
    let account = slot.account.clone();
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    sends.set_draft_clear(
        &slot,
        Some(DraftClear::whole_composer(chat).asked([RequestId(1)])),
    );
    sends.set_draft_clear(
        &slot,
        Some(DraftClear::of_text(chat, "text").asked([RequestId(2)])),
    );
    sends.note_send_answer(&account, RequestId(1), MessageId(-1));
    sends.note_send_answer(&account, RequestId(1), MessageId(-2));
    sends.note_send_answer(&account, RequestId(2), MessageId(-3));
    (sends, account, slot)
}

#[test]
fn album_acks_from_one_slot_never_take_the_texts_clear() {
    let (mut sends, account, slot) = album_then_text_from_one_slot();
    assert_eq!(
        sends.take_draft_clear(&account, MessageId(-1), slot.draft),
        None
    );
    assert_eq!(
        sends.take_draft_clear(&account, MessageId(-2), slot.draft),
        None
    );
    assert!(sends.has_draft_clear(&slot));
    let text = sends.take_draft_clear(&account, MessageId(-3), slot.draft);
    assert_eq!(
        text.map(|(s, clear)| (s, clear.sent)),
        Some((slot.draft, Some("text".to_string())))
    );
    assert!(!sends.has_draft_clear(&slot));
}

#[test]
fn album_failures_from_one_slot_never_drop_the_texts_clear() {
    let (mut sends, account, slot) = album_then_text_from_one_slot();
    sends.fail_draft_clear(&account, MessageId(-1), slot.draft);
    sends.fail_draft_clear(&account, MessageId(-2), slot.draft);
    assert!(sends.has_draft_clear(&slot), "the text's clear survives");
    assert!(
        sends
            .take_draft_clear(&account, MessageId(-3), slot.draft)
            .is_some()
    );
}

/// Sweep r4-10 (20-003/20-004): a recording holds its slot's draft clear
/// from the tap. A text sent from the slot before the file is ready takes
/// the slot over; the recording's arming then changes nothing, and the
/// text's ack still clears the text's draft.
#[test]
fn a_recording_finished_after_a_text_send_leaves_the_texts_clear() {
    use crate::ui::composer_state::DraftClear;
    let chat = ChatId(7);
    let slot = forum_slot(1);
    let account = slot.account.clone();
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    let claim = sends.reserve_draft_clear(&slot, chat);
    sends.set_draft_clear(
        &slot,
        Some(DraftClear::of_text(chat, "text").asked([RequestId(1)])),
    );
    // The file is ready; the voice goes out as request 2.
    sends.arm_draft_clear(&slot, &claim, RequestId(2));
    sends.note_send_answer(&account, RequestId(2), MessageId(-2));
    sends.note_send_answer(&account, RequestId(1), MessageId(-1));
    // The voice failing releases nothing of the text's.
    sends.release_draft_clear(&slot, &claim);
    let taken = sends.take_draft_clear(&account, MessageId(-1), slot.draft);
    assert_eq!(
        taken.map(|(_, clear)| clear.sent),
        Some(Some("text".to_string()))
    );
}

/// The recording alone in its slot: arming makes its ack clear the draft,
/// and a send that never goes releases the held clear.
#[test]
fn a_recording_alone_in_its_slot_clears_on_its_ack_or_releases() {
    let chat = ChatId(7);
    let slot = forum_slot(1);
    let account = slot.account.clone();
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    let claim = sends.reserve_draft_clear(&slot, chat);
    assert!(sends.has_draft_clear(&slot));
    sends.arm_draft_clear(&slot, &claim, RequestId(5));
    sends.note_send_answer(&account, RequestId(5), MessageId(-5));
    let taken = sends.take_draft_clear(&account, MessageId(-5), slot.draft);
    assert_eq!(taken.map(|(_, clear)| clear.sent), Some(None));

    let claim = sends.reserve_draft_clear(&slot, chat);
    sends.release_draft_clear(&slot, &claim);
    assert!(!sends.has_draft_clear(&slot), "a send that never went");
    // An ack with nothing held finds nothing.
    assert_eq!(
        sends.take_draft_clear(&account, MessageId(-9), slot.draft),
        None
    );
}

/// Sweep r4-10: a tile is found by the identity of its tray entry. The same
/// photo attached twice is two entries, so after another window removes the
/// first file the tile drawn for the original does not act on the twin that
/// slid into its place.
#[test]
fn a_tile_finds_its_entry_by_identity_not_by_index_or_path() {
    use crate::ui::composer_sends::TrayItem;
    let slot = forum_slot(1);
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    sends.update(&slot, |send| {
        for name in ["a.jpg", "b.jpg", "b.jpg"] {
            ComposerAttachment::push_attachment(&mut send.attachments, photo(name));
        }
    });
    let tile = |index: usize| {
        let attachment = sends.get(&slot).attachments.get(index).expect("an entry");
        TrayItem {
            slot: slot.clone(),
            id: attachment.id,
            path: attachment.path.clone(),
        }
    };
    let (original, twin) = (tile(1), tile(2));
    assert_ne!(original, twin, "one file twice is two entries");
    assert_eq!(sends.tray_index_of(&original), Some(1));
    sends.update(&slot, |send| {
        send.attachments.remove(0);
    });
    assert_eq!(
        sends.tray_index_of(&original),
        Some(0),
        "found where it moved"
    );
    assert_eq!(sends.tray_index_of(&twin), Some(1));
    sends.update(&slot, |send| {
        send.attachments.remove(0);
    });
    assert_eq!(sends.tray_index_of(&original), None, "gone: no stand-in");
    assert_eq!(sends.update_item(&original, |_| ()), None);
    assert!(sends.holds_item(&twin));
}

/// Sweep r4-07 round 4 (item 5): a send answered in a background account
/// has its answer queued until the account is back on screen. The first
/// frame's upkeep prunes clears whose request is gone; a queued answer is
/// not gone, so the clear stays for the ack that follows.
#[test]
fn an_armed_clear_whose_answer_is_queued_is_not_pruned() {
    use crate::ui::composer_state::DraftClear;
    let chat = ChatId(7);
    let slot = forum_slot(1);
    let account = slot.account.clone();
    let mut sends = crate::ui::composer_sends::ComposerSends::default();
    let request = RequestId(11);
    sends.set_draft_clear(
        &slot,
        Some(DraftClear::of_text(chat, "hello").asked([request])),
    );
    let mut session = quill::state::Session::new(
        account.clone(),
        std::sync::Arc::new(quill::diagnostics::MemorySink::new()),
    );
    // The answer was ingested: the request left the table, the answer waits.
    session
        .messages
        .sent_answers
        .push(quill::state::SendAnswered {
            request,
            chat_id: chat,
            message_id: MessageId(-5),
        });
    let prune = |sends: &mut crate::ui::composer_sends::ComposerSends,
                 session: &quill::state::Session| {
        sends.forget_lost_clears(
            &account,
            |_, _| true,
            |request| crate::ui::composer::sent_text::request_waits(session, request),
        )
    };
    prune(&mut sends, &session);
    assert!(sends.has_draft_clear(&slot), "a queued answer still waits");
    // The poll pass notes the answer, and the ack finds the clear.
    for sent in std::mem::take(&mut session.messages.sent_answers) {
        sends.note_send_answer(&account, sent.request, sent.message_id);
    }
    let taken = sends.take_draft_clear(&account, MessageId(-5), slot.draft);
    assert_eq!(
        taken.map(|(_, clear)| clear.sent),
        Some(Some("hello".to_string())),
        "the ack clears the draft"
    );
    // Without the queued answer the request is lost, and the clear goes.
    sends.set_draft_clear(
        &slot,
        Some(DraftClear::of_text(chat, "again").asked([RequestId(12)])),
    );
    prune(&mut sends, &session);
    assert!(!sends.has_draft_clear(&slot), "a lost request settles it");
}
