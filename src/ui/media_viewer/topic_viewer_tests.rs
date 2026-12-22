//! Media in a forum topic opens and plays as in any other chat, though its
//! message is not in the chat's main history (issue 1689). Needs the
//! `demo-capture` feature for gpui-kit's test support.
use super::wheel_ui_tests::{new_app, open};
use crate::ui::app::QuillApp;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::{ChatId, FileId, MessageId};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{MessageContent, PhotoContent, PhotoSizeView, VoiceNoteContent};

const CHAT: i64 = 11;
const TOPIC: i32 = 3;

fn photo(file: i32) -> MessageContent {
    MessageContent::Photo(PhotoContent {
        caption: String::new(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        sizes: vec![PhotoSizeView {
            type_name: "y".into(),
            width: 1280,
            height: 960,
            file_id: FileId(file),
        }],
        is_secret: false,
        has_spoiler: false,
        has_stickers: false,
        minithumbnail: None,
    })
}

/// Open `TOPIC` holding `rows`, none of them in the chat's main history.
pub(super) fn open_topic(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    rows: Vec<(i64, MessageContent)>,
) {
    app.update_in(vcx, |app, _, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        let template = session
            .histories
            .get(&CHAT)
            .and_then(|history| history.ordered().into_iter().next())
            .expect("a message")
            .clone();
        session.select_topic(ChatId(CHAT), TOPIC);
        let history = session
            .threads
            .topic_histories
            .entry((CHAT, TOPIC))
            .or_default();
        for (id, content) in rows {
            let mut message = template.clone();
            message.id = MessageId(id);
            message.content = content;
            history.messages.insert(id, message);
        }
        cx.notify();
    });
}

fn viewer(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> (Option<i64>, Vec<i64>) {
    app.update(vcx, |app, _| {
        (
            app.viewer.state.current().map(|item| item.message_id.0),
            app.viewer
                .state
                .items()
                .iter()
                .map(|item| item.message_id.0)
                .collect(),
        )
    })
}

#[gpui_kit::test]
fn a_photo_in_a_topic_opens_and_downloads(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    open_topic(&app, vcx, vec![(9100, photo(9100)), (9101, photo(9101))]);
    open(&app, vcx, 9101);
    assert_eq!(viewer(&app, vcx), (Some(9101), vec![9100, 9101]));
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_ref().expect("demo session");
        assert!(session.media.downloads.is_requested(9101));
    });
}

#[gpui_kit::test]
fn a_voice_message_in_a_topic_plays(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let voice = MessageContent::VoiceNote(VoiceNoteContent {
        file_id: FileId(9200),
        duration: 3,
        waveform: Vec::new(),
        mime_type: "audio/ogg".into(),
        is_listened: false,
        caption: String::new(),
        caption_entities: Vec::new(),
        transcription: None,
    });
    open_topic(&app, vcx, vec![(9200, voice)]);
    app.update_in(vcx, |app, _, cx| {
        app.close_settings();
        app.play_message(ChatId(CHAT), MessageId(9200), cx);
        let session = app.demo_session.as_ref().expect("demo session");
        assert!(session.media.downloads.is_requested(9200));
    });
}

/// The content TDLib JSON parses to, by way of a row in a chat of its own.
pub(super) fn parsed(app: &mut QuillApp, content: &str) -> MessageContent {
    let seq = &app.demo_ui.seq;
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
    let session = app.demo_session.as_mut().expect("demo session");
    let json = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":1,"chat_id":999,"is_outgoing":false,"content":{content}}}}}"#
    );
    session.apply(copy_and_parse(&json, seq, &sink).expect("parses"));
    let history = session.histories.remove(&999).expect("history");
    history.ordered()[0].content.clone()
}

fn file(id: i32) -> String {
    format!(
        r#"{{"@type":"file","id":{id},"size":24,"expected_size":24,"local":{{"@type":"localFile","path":"","can_be_downloaded":true}}}}"#
    )
}

#[gpui_kit::test]
fn videos_gifs_and_files_in_a_topic_open(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let text = r#"{"@type":"formattedText","text":"","entities":[]}"#;
    let contents = app.update(vcx, |app, _| {
        [
            format!(
                r#"{{"@type":"messageVideo","video":{{"@type":"video","duration":1,"width":320,"height":240,"file_name":"v.mp4","mime_type":"video/mp4","video":{}}},"caption":{text}}}"#,
                file(9301)
            ),
            format!(
                r#"{{"@type":"messageAnimation","animation":{{"@type":"animation","duration":1,"width":320,"height":240,"file_name":"g.mp4","mime_type":"video/mp4","animation":{}}},"caption":{text}}}"#,
                file(9302)
            ),
            format!(
                r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"d.bin","mime_type":"application/octet-stream","document":{}}},"caption":{text}}}"#,
                file(9303)
            ),
        ]
        .map(|json| parsed(app, &json))
    });
    let rows = (9301..).zip(contents).collect();
    open_topic(&app, vcx, rows);
    open(&app, vcx, 9302);
    assert_eq!(viewer(&app, vcx), (Some(9302), vec![9301, 9302]));
    app.update_in(vcx, |app, _, cx| {
        assert!(app.open_file_viewer(ChatId(CHAT), MessageId(9303), cx));
    });
}
