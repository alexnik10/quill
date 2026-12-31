//! One press on a voice note, song, round video or GIF whose file is not
//! local downloads it and plays it once it lands: also when TDLib reports
//! the transfer idle on the way, or a background prefetch already fetches
//! it. A cancel or a failed request plays nothing.

use super::{Script, queue_backend};
use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::Modifiers;
use gpui_kit::component::Root;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use quill::diagnostics::DiagnosticSink;
use quill::ids::{ChatId, FileId, MessageId};
use quill::lang::{keys, tr};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::MessageContent;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const CHAT: ChatId = ChatId(11);

#[derive(Clone, Copy, Debug)]
enum Media {
    Voice,
    Audio,
    RoundVideo,
    Mp4Gif,
    ImageGif,
}

const ALL: [Media; 5] = [
    Media::Voice,
    Media::Audio,
    Media::RoundVideo,
    Media::Mp4Gif,
    Media::ImageGif,
];

impl Media {
    fn file(self) -> i32 {
        match self {
            Self::Voice => 82,
            Self::Audio => 102,
            Self::RoundVideo => 92,
            Self::Mp4Gif => 66,
            Self::ImageGif => 63,
        }
    }

    fn message(self) -> MessageId {
        MessageId(match self {
            Self::Voice => 91,
            Self::Audio => 801,
            Self::RoundVideo => 611,
            Self::Mp4Gif => 650,
            Self::ImageGif => 501,
        })
    }

    /// The press, as the message's disc makes it.
    fn press(self, app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
        let file = FileId(self.file());
        let message = self.message();
        app.update_in(vcx, |app, _, cx| match self {
            Self::Voice => app.press_media(file, cx, |app, cx| {
                app.toggle_voice_playback(CHAT, message, file, true, 3., cx);
            }),
            Self::Audio => app.press_media(file, cx, |app, cx| {
                app.toggle_audio_playback(CHAT, message, file, 214., cx);
            }),
            Self::RoundVideo => {
                let note = app
                    .session()
                    .and_then(|session| session.histories.get(&CHAT.0))
                    .and_then(|history| history.messages.get(&message.0))
                    .map(|message| message.content.clone());
                let Some(MessageContent::VideoNote(note)) = note else {
                    panic!("message 611 is a round video");
                };
                app.play_video_note(CHAT, message, &note, cx);
            }
            Self::Mp4Gif => app.press_media(file, cx, |app, cx| {
                app.toggle_animation_playback(message, file, "video/mp4".into(), cx);
            }),
            Self::ImageGif => app.press_media(file, cx, |app, cx| {
                app.toggle_animation_playback(message, file, "image/gif".into(), cx);
            }),
        });
        settle(app, vcx);
    }

    fn plays(self, app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> bool {
        let message = self.message();
        let key = (CHAT.0, message.0);
        app.read_with(vcx, |app, _| match self {
            Self::Voice => app.playback.active.voice() == Some(message),
            Self::Audio => app.playback.active.audio() == Some(message),
            Self::RoundVideo => app.players.inline_videos.is_sounding(key),
            Self::Mp4Gif => app.players.inline_videos.player(key).is_some(),
            Self::ImageGif => app.gif_playing(CHAT, message),
        })
    }
}

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = Rc::new(RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(900.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(
                window,
                cx,
                None,
                Some(ScreenshotDemo::named("ready-video-inline")),
            )
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().unwrap();
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    (app, vcx)
}

fn settle(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    for _ in 0..4 {
        app.update_in(vcx, |app, _, cx| app.notify_conversation(cx));
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
    }
}

fn scripts() -> Vec<Rc<RefCell<Script>>> {
    (0..32)
        .map(|_| {
            let script = Rc::new(RefCell::new(Script {
                ready: true,
                picture: true,
                ..Script::default()
            }));
            queue_backend(&script);
            script
        })
        .collect()
}

/// The demo chat with `media`'s message in it, autoplay off and the file
/// not downloaded.
fn chat_with(media: Media, cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = new_app(cx);
    vcx.update(|window, _| window.activate_window());
    app.update_in(&mut vcx, |app, _, _| {
        let Some(session) = app.demo_session.as_mut() else {
            panic!("the demo session");
        };
        session.settings.media_prefs.autoplay_videos = false;
        session.settings.media_prefs.autoplay_gifs = false;
        let (sink, seq) = (&app.demo_ui.sink, &app.demo_ui.seq);
        match media {
            Media::Voice => crate::ui::audio_playback::apply_ready_voice(session, sink, seq),
            Media::Audio => crate::ui::audio_playback::apply_ready_audio(session, sink, seq),
            Media::RoundVideo => {}
            Media::Mp4Gif => crate::ui::demos::video_fixtures::apply_clip_animation(
                session,
                sink,
                seq,
                (media.message().0, media.file()),
                "video/mp4",
            ),
            Media::ImageGif => {
                crate::ui::demos::video_fixtures::apply_ready_gifs(session, sink, seq);
                session.stickers.gifs.open = false;
            }
        }
        let Some(local) = session.media.files.get(&media.file()) else {
            panic!("{media:?}'s file");
        };
        assert!(local.usable_path().is_some(), "the fixture ships it local");
    });
    report(&app, &mut vcx, media.file(), Transfer::Idle);
    settle(&app, &mut vcx);
    (app, vcx)
}

#[derive(Clone, Copy, PartialEq)]
enum Transfer {
    Idle,
    Active,
    Done,
}

/// `updateFile` for `file`, through the reducer.
fn report(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, file: i32, transfer: Transfer) {
    app.update(vcx, |app, _| {
        let Some(session) = app.demo_session.as_mut() else {
            panic!("the demo session");
        };
        let path = session
            .media
            .files
            .get(&file)
            .map(|file| file.local.path().to_string())
            .unwrap_or_default();
        let active = transfer == Transfer::Active;
        let done = transfer == Transfer::Done;
        let json = format!(
            r#"{{"@type":"updateFile","file":{{"@type":"file","id":{file},"size":24,"expected_size":24,"local":{{"@type":"localFile","path":{path},"can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":{active},"is_downloading_completed":{done},"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":24}}}}}}"#,
            path = serde_json::to_string(&path).unwrap_or_default(),
        );
        let sink: Arc<dyn DiagnosticSink> = app.demo_ui.sink.clone();
        match copy_and_parse(&json, &app.demo_ui.seq, &sink) {
            Some(owned) => session.apply(owned),
            None => panic!("updateFile parses"),
        }
    });
}

/// What the poll loop runs for parked plays after each batch of updates.
fn poll(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        app.discard_stopped_media_playback(cx);
        app.resume_play_intent(cx);
    });
    settle(app, vcx);
}

fn step(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, media: Media, transfer: Transfer) {
    report(app, vcx, media.file(), transfer);
    poll(app, vcx);
}

fn parked(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Option<FileId> {
    app.read_with(vcx, |app, _| {
        app.playback.intent.as_ref().map(|intent| intent.file)
    })
}

fn one_press_survives_an_idle_report(media: Media, cx: &mut TestAppContext) {
    let _scripts = scripts();
    let (app, mut vcx) = chat_with(media, cx);
    let vcx = &mut vcx;
    media.press(&app, vcx);
    assert_eq!(parked(&app, vcx), Some(FileId(media.file())), "{media:?}");
    step(&app, vcx, media, Transfer::Active);
    step(&app, vcx, media, Transfer::Idle);
    assert_eq!(
        parked(&app, vcx),
        Some(FileId(media.file())),
        "{media:?} still waits"
    );
    step(&app, vcx, media, Transfer::Done);
    assert!(media.plays(&app, vcx), "{media:?} plays once it lands");
    assert_eq!(parked(&app, vcx), None);
}

fn one_press_takes_over_a_prefetch(media: Media, cx: &mut TestAppContext) {
    let _scripts = scripts();
    let (app, mut vcx) = chat_with(media, cx);
    let vcx = &mut vcx;
    app.update(vcx, |app, _| {
        if let Some(session) = app.demo_session.as_mut() {
            session.begin_download(FileId(media.file()));
        }
    });
    step(&app, vcx, media, Transfer::Active);
    media.press(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert!(
            app.session()
                .is_some_and(|session| session.media.downloads.is_user(media.file())),
            "{media:?}: the press makes the prefetch the user's download"
        );
    });
    assert_eq!(parked(&app, vcx), Some(FileId(media.file())), "{media:?}");
    // TDLib restarts the transfer at the new priority.
    step(&app, vcx, media, Transfer::Idle);
    step(&app, vcx, media, Transfer::Active);
    step(&app, vcx, media, Transfer::Done);
    assert!(media.plays(&app, vcx), "{media:?} plays once it lands");
}

fn a_second_press_cancels(media: Media, cx: &mut TestAppContext) {
    let _scripts = scripts();
    let (app, mut vcx) = chat_with(media, cx);
    let vcx = &mut vcx;
    media.press(&app, vcx);
    step(&app, vcx, media, Transfer::Active);
    media.press(&app, vcx);
    assert_eq!(parked(&app, vcx), None, "{media:?}: cancelled");
    // It finished before TDLib took the cancel.
    step(&app, vcx, media, Transfer::Done);
    assert!(!media.plays(&app, vcx), "{media:?} stays still");
}

/// A transfer that stalled and then resumed still cancels on a press.
fn a_press_after_a_stall_cancels(media: Media, cx: &mut TestAppContext) {
    let _scripts = scripts();
    let (app, mut vcx) = chat_with(media, cx);
    let vcx = &mut vcx;
    media.press(&app, vcx);
    step(&app, vcx, media, Transfer::Active);
    step(&app, vcx, media, Transfer::Idle);
    step(&app, vcx, media, Transfer::Active);
    media.press(&app, vcx);
    assert_eq!(parked(&app, vcx), None, "{media:?}: cancelled");
    step(&app, vcx, media, Transfer::Done);
    assert!(!media.plays(&app, vcx), "{media:?} stays still");
}

macro_rules! per_media {
    ($($name:ident => $media:expr),+ $(,)?) => {$(
        mod $name {
            use super::*;

            #[gpui_kit::test]
            fn survives_an_idle_report(cx: &mut TestAppContext) {
                one_press_survives_an_idle_report($media, cx);
            }

            #[gpui_kit::test]
            fn takes_over_a_prefetch(cx: &mut TestAppContext) {
                one_press_takes_over_a_prefetch($media, cx);
            }

            #[gpui_kit::test]
            fn second_press_cancels(cx: &mut TestAppContext) {
                a_second_press_cancels($media, cx);
            }

            #[gpui_kit::test]
            fn press_after_a_stall_cancels(cx: &mut TestAppContext) {
                a_press_after_a_stall_cancels($media, cx);
            }
        }
    )+};
}

per_media!(
    voice => ALL[0],
    audio => ALL[1],
    round_video => ALL[2],
    mp4_gif => ALL[3],
    image_gif => ALL[4],
);

const GRACE: Duration = crate::ui::play_intent::STALL_GRACE;

fn advance(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, by: Duration) {
    vcx.executor().advance_clock(by);
    settle(app, vcx);
}

/// The chats whose histories the UI holds from pruning.
fn held(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Vec<ChatId> {
    app.read_with(vcx, |app, _| {
        app.session()
            .map(|session| session.history_pruning.held_chats().collect())
            .unwrap_or_default()
    })
}

/// A press whose download TDLib then reports idle.
fn stalled(media: Media, cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = chat_with(media, cx);
    media.press(&app, &mut vcx);
    step(&app, &mut vcx, media, Transfer::Active);
    step(&app, &mut vcx, media, Transfer::Idle);
    (app, vcx)
}

#[gpui_kit::test]
fn a_stall_within_the_grace_window_still_plays(cx: &mut TestAppContext) {
    for media in [Media::Voice, Media::Audio] {
        let _scripts = scripts();
        let (app, mut vcx) = stalled(media, cx);
        let vcx = &mut vcx;
        advance(&app, vcx, Duration::from_secs(14));
        assert!(parked(&app, vcx).is_some(), "{media:?} still waits");
        step(&app, vcx, media, Transfer::Done);
        assert!(media.plays(&app, vcx), "{media:?}");
    }
}

#[gpui_kit::test]
fn a_stall_past_the_grace_window_drops_the_play_and_its_hold(cx: &mut TestAppContext) {
    for media in [Media::Voice, Media::Audio] {
        let _scripts = scripts();
        let (app, mut vcx) = stalled(media, cx);
        let vcx = &mut vcx;
        assert!(held(&app, vcx).contains(&CHAT), "{media:?} holds its chat");
        // No further update arrives: the window ends by itself.
        advance(&app, vcx, GRACE);
        assert_eq!(parked(&app, vcx), None, "{media:?}");
        assert!(!held(&app, vcx).contains(&CHAT), "{media:?} let it go");
        step(&app, vcx, media, Transfer::Done);
        assert!(!media.plays(&app, vcx), "{media:?} stays still");
    }
}

#[gpui_kit::test]
fn a_resumed_download_outlasts_the_grace_window(cx: &mut TestAppContext) {
    let _scripts = scripts();
    let media = Media::Voice;
    let (app, mut vcx) = stalled(media, cx);
    let vcx = &mut vcx;
    step(&app, vcx, media, Transfer::Active);
    advance(&app, vcx, GRACE * 4);
    step(&app, vcx, media, Transfer::Done);
    assert!(media.plays(&app, vcx));
}

/// TDLib reports the stalled transfer active, or whole, and the window
/// ends before any poll has seen it: the play goes on.
fn news_at_the_grace_boundary_plays(media: Media, news: Transfer, cx: &mut TestAppContext) {
    let _scripts = scripts();
    let (app, mut vcx) = stalled(media, cx);
    let vcx = &mut vcx;
    report(&app, vcx, media.file(), news);
    advance(&app, vcx, GRACE);
    assert_eq!(parked(&app, vcx), Some(FileId(media.file())), "{media:?}");
    step(&app, vcx, media, Transfer::Done);
    assert!(media.plays(&app, vcx), "{media:?}");
}

#[gpui_kit::test]
fn a_transfer_resumed_at_the_grace_boundary_still_plays(cx: &mut TestAppContext) {
    for media in [Media::Voice, Media::Audio] {
        news_at_the_grace_boundary_plays(media, Transfer::Active, cx);
    }
}

#[gpui_kit::test]
fn a_file_landed_at_the_grace_boundary_still_plays(cx: &mut TestAppContext) {
    for media in [Media::Voice, Media::Audio] {
        news_at_the_grace_boundary_plays(media, Transfer::Done, cx);
    }
}

#[gpui_kit::test]
fn the_lock_drops_a_stalled_play(cx: &mut TestAppContext) {
    for media in [Media::Voice, Media::Audio] {
        let _scripts = scripts();
        let (app, mut vcx) = stalled(media, cx);
        let vcx = &mut vcx;
        app.update_in(vcx, |app, _, cx| {
            app.account.passcode.enabled = true;
            app.lock_by_passcode(cx);
        });
        settle(&app, vcx);
        assert_eq!(parked(&app, vcx), None, "{media:?}");
        assert!(!held(&app, vcx).contains(&CHAT), "{media:?} let it go");
        step(&app, vcx, media, Transfer::Done);
        assert!(!media.plays(&app, vcx), "{media:?} stays still when locked");
    }
}

/// A download TDLib answers with an error plays nothing later, however the
/// file arrives.
#[gpui_kit::test]
fn a_failed_request_drops_the_parked_play(cx: &mut TestAppContext) {
    let _scripts = scripts();
    let media = Media::Voice;
    let (app, mut vcx) = chat_with(media, cx);
    let vcx = &mut vcx;
    media.press(&app, vcx);
    // What the reducer records for the request's error answer.
    app.update(vcx, |app, _| {
        if let Some(session) = app.demo_session.as_mut() {
            session.media.downloads.end(media.file());
        }
    });
    poll(&app, vcx);
    assert_eq!(parked(&app, vcx), None);
    step(&app, vcx, media, Transfer::Done);
    assert!(!media.plays(&app, vcx));
}

/// What a message's disc draws.
#[derive(Debug, PartialEq)]
enum Disc {
    PlayRing,
    Cancel,
}

impl Media {
    /// The message whose disc the test reads: a song without album art,
    /// which draws the plain disc with its ring.
    fn disc_message(self) -> u64 {
        match self {
            Self::Audio => 802,
            _ => self.message().0 as u64,
        }
    }

    fn disc_file(self) -> i32 {
        match self {
            Self::Audio => 103,
            _ => self.file(),
        }
    }
}

fn disc(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, media: Media) -> Disc {
    settle(app, vcx);
    let ring = vcx.debug_bounds("action-disc-ring").is_some();
    let play_ring = vcx.debug_bounds("media-disc-play-ring").is_some();
    let cancel = vcx.debug_bounds("media-disc-cancel").is_some();
    match media {
        Media::Voice | Media::Audio => {
            assert!(ring, "{media:?} draws the progress ring");
            let label = |key| -> &'static str {
                Box::leak(format!("action-disc:{}", tr(key)).into_boxed_str())
            };
            let play = match media {
                Media::Voice => keys::Q_AV_PLAY_VOICE_MESSAGE,
                _ => keys::Q_AV_PLAY,
            };
            let plays = vcx.debug_bounds(label(play)).is_some();
            let cancels = vcx
                .debug_bounds(label(keys::Q_MISC_CANCEL_DOWNLOAD))
                .is_some();
            match (plays, cancels) {
                (true, false) => Disc::PlayRing,
                (false, true) => Disc::Cancel,
                other => panic!("{media:?}: play and cancel {other:?}"),
            }
        }
        _ => match (play_ring, cancel) {
            (true, false) => Disc::PlayRing,
            (false, true) => Disc::Cancel,
            other => panic!("{media:?}: play ring and cross {other:?}"),
        },
    }
}

/// Delete the chat's other messages and reopen it, so its history list
/// draws `media`'s row.
fn show_row(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, media: Media) {
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(ChatId(12), window, cx)
    });
    settle(app, vcx);
    app.update(vcx, |app, _| {
        let Some(session) = app.demo_session.as_mut() else {
            panic!("the demo session");
        };
        let others: Vec<String> = session
            .histories
            .get(&CHAT.0)
            .map(|history| {
                history
                    .messages
                    .keys()
                    .filter(|id| **id != media.disc_message() as i64)
                    .map(i64::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let json = format!(
            r#"{{"@type":"updateDeleteMessages","chat_id":11,"message_ids":[{}],"is_permanent":true,"from_cache":false}}"#,
            others.join(",")
        );
        let sink: Arc<dyn DiagnosticSink> = app.demo_ui.sink.clone();
        match copy_and_parse(&json, &app.demo_ui.seq, &sink) {
            Some(owned) => session.apply(owned),
            None => panic!("updateDeleteMessages parses"),
        }
    });
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(CHAT, window, cx)
    });
    settle(app, vcx);
}

/// A request that fails under the lock lets its chat go too.
#[gpui_kit::test]
fn a_refused_request_under_the_lock_releases_the_hold(cx: &mut TestAppContext) {
    let _scripts = scripts();
    let media = Media::Voice;
    let (app, mut vcx) = chat_with(media, cx);
    let vcx = &mut vcx;
    media.press(&app, vcx);
    app.update_in(vcx, |app, _, cx| {
        app.account.passcode.enabled = true;
        app.lock_by_passcode(cx);
    });
    settle(&app, vcx);
    assert!(held(&app, vcx).contains(&CHAT), "it waits under the lock");
    app.update(vcx, |app, _| {
        if let Some(session) = app.demo_session.as_mut() {
            session.media.downloads.end(media.file());
        }
    });
    poll(&app, vcx);
    assert_eq!(parked(&app, vcx), None);
    assert!(!held(&app, vcx).contains(&CHAT));
}

/// While the background prefetch runs, the disc offers Play over its ring;
/// the press makes it the cross that cancels.
#[gpui_kit::test]
fn the_disc_offers_cancel_only_for_the_users_download(cx: &mut TestAppContext) {
    for media in [
        Media::Voice,
        Media::Audio,
        Media::RoundVideo,
        Media::ImageGif,
    ] {
        let _scripts = scripts();
        let (app, mut vcx) = chat_with(media, cx);
        let vcx = &mut vcx;
        show_row(&app, vcx, media);
        app.update(vcx, |app, _| {
            if let Some(session) = app.demo_session.as_mut() {
                session.begin_download(FileId(media.disc_file()));
            }
        });
        report(&app, vcx, media.disc_file(), Transfer::Active);
        assert_eq!(disc(&app, vcx, media), Disc::PlayRing, "{media:?} prefetch");
        // The click lands on the ring, in the middle of the disc.
        let ring = match media {
            Media::Voice | Media::Audio => "action-disc-ring",
            _ => "media-disc-play-ring",
        };
        let Some(ring) = vcx.debug_bounds(ring) else {
            panic!("{media:?}: the disc's ring");
        };
        vcx.simulate_click(ring.center(), Modifiers::default());
        assert_eq!(disc(&app, vcx, media), Disc::Cancel, "{media:?} pressed");
    }
}
