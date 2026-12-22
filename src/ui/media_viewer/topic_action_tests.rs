//! UI actions on a message loaded only in a topic, reply thread or Saved
//! Messages topic. Needs the `demo-capture` feature for gpui-kit's test
//! support.
use super::topic_viewer_tests::{open_topic, parsed};
use super::wheel_ui_tests::new_app;
use crate::ui::app::QuillApp;
use crate::ui::demo::demo_media_allowlist;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::{ChatId, FileId, MessageId};
use quill::playlist::Step;
use quill::telegram::envelope::{MessageContent, StickerSetInfo};

const CHAT: i64 = 11;

/// A downloaded file, or one still to download.
fn file(id: i32, local: bool) -> String {
    let path = if local {
        demo_media_allowlist()
            .join("demo-gif-still-photo.jpg")
            .to_string_lossy()
            .into_owned()
    } else {
        String::new()
    };
    let path = serde_json::to_string(&path).expect("path");
    format!(
        r#"{{"@type":"file","id":{id},"size":24,"expected_size":24,"local":{{"@type":"localFile","path":{path},"can_be_downloaded":true,"is_downloading_completed":{local}}}}}"#
    )
}

const TEXT: &str = r#"{"@type":"formattedText","text":"","entities":[]}"#;

fn song(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: i32) -> MessageContent {
    let json = format!(
        r#"{{"@type":"messageAudio","audio":{{"@type":"audio","duration":3,"title":"t","performer":"p","file_name":"a.mp3","mime_type":"audio/mpeg","audio":{}}},"caption":{TEXT}}}"#,
        file(id, true)
    );
    app.update(vcx, |app, _| parsed(app, &json))
}

fn songs(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    ids: &[i32],
) -> Vec<(i64, MessageContent)> {
    ids.iter()
        .map(|id| (i64::from(*id), song(app, vcx, *id)))
        .collect()
}

/// Play `id`, step once, and say which track plays then.
fn play_and_step(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    id: i64,
    step: Step,
) -> Option<i64> {
    app.update_in(vcx, |app, _, cx| {
        app.close_settings();
        app.play_message(ChatId(CHAT), MessageId(id), cx);
        app.player_step(step, cx);
        app.active_playback_id().map(|id| id.0)
    })
}

/// Rows of the chat's main history, as a busy forum's "All" view holds them.
fn main_history(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    rows: Vec<(i64, MessageContent)>,
) {
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo session");
        let history = session.histories.get_mut(&CHAT).expect("history");
        let template = history.ordered()[0].clone();
        for (id, content) in rows {
            let mut message = template.clone();
            message.id = MessageId(id);
            message.content = content;
            history.messages.insert(id, message);
        }
    });
}

#[gpui_kit::test]
fn next_stays_in_the_topic_the_track_started_from(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let rows = songs(&app, vcx, &[401, 403]);
    // 401 is recent enough to be in the main history too, with other songs.
    let main = songs(&app, vcx, &[401, 402]);
    main_history(&app, vcx, main);
    open_topic(&app, vcx, rows);
    assert_eq!(play_and_step(&app, vcx, 401, Step::Next), Some(403));
    // Leaving the topic does not change the list that plays.
    app.update_in(vcx, |app, _, cx| {
        app.demo_session
            .as_mut()
            .expect("demo session")
            .deselect_topic();
        app.player_step(Step::Previous, cx);
        assert_eq!(app.active_playback_id(), Some(MessageId(401)));
    });
}

#[gpui_kit::test]
fn a_reply_thread_is_a_playlist(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let rows = songs(&app, vcx, &[411, 412]);
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo session");
        let template = session.histories[&CHAT].ordered()[0].clone();
        session.open_chat(ChatId(CHAT));
        session.begin_thread(ChatId(CHAT), MessageId(400));
        let thread = session.threads.thread.as_mut().expect("thread");
        thread.thread_id = 400;
        thread.status = quill::state::ThreadStatus::Ready;
        for (id, content) in rows {
            let mut message = template.clone();
            message.id = MessageId(id);
            message.content = content;
            thread.history.messages.insert(id, message);
        }
    });
    assert_eq!(play_and_step(&app, vcx, 411, Step::Next), Some(412));
}

#[gpui_kit::test]
fn a_saved_messages_topic_is_a_playlist(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let rows = songs(&app, vcx, &[421, 422]);
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo session");
        let template = session.histories[&CHAT].ordered()[0].clone();
        session.my_user_id = Some(CHAT);
        session.open_chat(ChatId(CHAT));
        session.open_saved_sublist(77);
        let view = session.threads.saved.sublist.as_mut().expect("sublist");
        for (id, content) in rows {
            let mut message = template.clone();
            message.id = MessageId(id);
            message.content = content;
            view.history.messages.insert(id, message);
        }
    });
    assert_eq!(play_and_step(&app, vcx, 421, Step::Next), Some(422));
}

#[gpui_kit::test]
fn an_album_in_a_topic_drags_whole(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let rows = songs(&app, vcx, &[431, 432]);
    open_topic(&app, vcx, rows);
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo session");
        let history = session
            .threads
            .topic_histories
            .get_mut(&(CHAT, 3))
            .expect("topic");
        for id in [431, 432] {
            history.messages.get_mut(&id).expect("row").media_album_id = 9;
        }
        let pressed = history.messages.get(&431).expect("row").clone();
        let session = app.demo_session.as_deref();
        let drag = crate::ui::forward_drag_source::drag_for_message(session, &pressed)
            .expect("a drag starts");
        assert_eq!(
            drag,
            quill::forward_drag::ForwardDrag::begin(
                ChatId(CHAT),
                MessageId(431),
                &[MessageId(431), MessageId(432)],
                false,
                |_| true,
            )
            .expect("drag")
        );
    });
}

#[gpui_kit::test]
fn the_message_menu_saves_media_of_a_topic(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let music = song(&app, vcx, 441);
    let video = format!(
        r#"{{"@type":"messageVideo","video":{{"@type":"video","duration":1,"width":320,"height":240,"file_name":"v.mp4","mime_type":"video/mp4","video":{}}},"caption":{TEXT}}}"#,
        file(442, true)
    );
    let video = app.update(vcx, |app, _| parsed(app, &video));
    open_topic(&app, vcx, vec![(441, music), (442, video)]);
    app.update_in(vcx, |app, _, cx| {
        assert_eq!(
            app.menu_media_local(ChatId(CHAT), MessageId(441))
                .map(|(file, _)| file),
            Some(FileId(441)),
            "the file on disk"
        );
        assert!(
            !app.menu_save_to_rows(ChatId(CHAT), MessageId(441), cx)
                .is_empty(),
            "the save rows"
        );
        app.save_message_media_as(ChatId(CHAT), MessageId(442), cx);
    });
    assert!(vcx.did_prompt_for_new_path(), "Save As asked for no place");
}

#[gpui_kit::test]
fn a_sticker_of_a_topic_can_join_a_set(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let json = format!(
        r#"{{"@type":"messageSticker","sticker":{{"@type":"sticker","width":512,"height":512,"emoji":"x","format":{{"@type":"stickerFormatWebp"}},"sticker":{}}}}}"#,
        file(451, true)
    );
    let sticker = app.update(vcx, |app, _| parsed(app, &json));
    open_topic(&app, vcx, vec![(451, sticker)]);
    app.update_in(vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.stickers.stickers.sets = vec![StickerSetInfo {
            id: 5,
            title: "Mine".into(),
            name: "mine".into(),
            size: 1,
            is_installed: true,
            is_official: false,
            is_owned: true,
            covers: Vec::new(),
            cover_files: Vec::new(),
            is_viewed: true,
        }];
        assert_eq!(
            app.menu_add_to_set_rows(ChatId(CHAT), MessageId(451), false, cx)
                .len(),
            1
        );
    });
}
