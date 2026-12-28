use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::AccountKey;
use crate::state::Session;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn apply(session: &mut Session, json: &str) {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let seq = AtomicU64::new(session.last_seq);
    let update = crate::telegram::client::copy_and_parse(json, &seq, &sink);
    session.apply(update.expect("the update is read"));
}

/// A chat with these photos: id, album, caption, picture.
fn chat(photos: &[(i64, i64, &str, &str)]) -> Session {
    let mut session = Session::new(AccountKey::primary(), Arc::new(MemorySink::new()));
    apply(
        &mut session,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Lake","type":{"@type":"chatTypePrivate","user_id":7},"unread_count":0,"photo":null}}"#,
    );
    for (id, album, caption, picture) in photos {
        let message = format!(
            r#"{{"id":{id},"chat_id":7,"is_outgoing":false,"date":1790700000,"media_album_id":"{album}","content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":{{"@type":"minithumbnail","width":4,"height":4,"data":"{picture}"}},"sizes":[]}},"caption":{{"@type":"formattedText","text":"{caption}","entities":[]}},"show_caption_above_media":false,"has_spoiler":{},"is_secret":false}}}}"#,
            *picture == "aGlk"
        );
        apply(
            &mut session,
            &format!(r#"{{"@type":"updateNewMessage","message":{message}}}"#),
        );
        apply(
            &mut session,
            &format!(
                r#"{{"@type":"updateChatLastMessage","chat_id":7,"last_message":{message},"positions":[]}}"#
            ),
        );
    }
    session
}

fn album(session: &Session) -> Option<(usize, String)> {
    let chat = session.chats.get(&7).expect("the chat");
    let album = session.last_album(chat)?;
    let caption = album.caption.map(|(text, _)| text).unwrap_or_default();
    Some((album.pictures.len(), caption))
}

#[test]
fn an_album_has_its_first_three_pictures_and_its_caption() {
    let session = chat(&[
        (1, 5, "The lake", "YQ=="),
        (2, 5, "", "Yg=="),
        (3, 5, "", "Yw=="),
        (4, 5, "", "ZA=="),
    ]);
    assert_eq!(album(&session), Some((3, "The lake".to_string())));
}

#[test]
fn another_album_or_a_photo_alone_is_not_mixed_in() {
    let session = chat(&[
        (1, 5, "Before", "YQ=="),
        (2, 6, "", "Yg=="),
        (3, 6, "", "Yw=="),
    ]);
    assert_eq!(album(&session), Some((2, String::new())));
    let session = chat(&[(1, 5, "Before", "YQ=="), (2, 0, "Alone", "Yg==")]);
    assert_eq!(album(&session), None);
}

/// A picture under a spoiler stays covered in the list too.
#[test]
fn a_covered_picture_is_not_shown() {
    let session = chat(&[(1, 5, "", "aGlk"), (2, 5, "", "Yg==")]);
    assert_eq!(album(&session), Some((1, String::new())));
}
