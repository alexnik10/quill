//! Media whose upload shows (a send going out or failed, or a media edit): a
//! click beside the round disc does what it does without the upload, the
//! screen reader and the Tab key find only the disc, and no badge sits under
//! the sizes.

use super::{
    draw_a11y_tree, find_history_list, find_node, frames, new_app_with_layout, subtree_ids,
};
use crate::ui::app::QuillApp;
use crate::ui::history::upload_demo::{UPLOAD_SIZE, uploading_file};
use gpui_kit::accesskit::Role;
use gpui_kit::{
    Entity, MouseDownEvent, MouseUpEvent, PlatformInput, TestAppContext, VisualTestContext, point,
    px,
};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::layout_style::LayoutStyle;
use quill::state::{EditUpload, RequestPurpose};

const ID: i64 = 9800;

#[derive(Clone, Copy, Debug)]
enum Media {
    Photo,
    /// A photo with no local copy, so the bubble draws its placeholder.
    RemotePhoto,
    Gif,
    Video,
    VideoNote,
    PictureFile,
    ThumbedDocument,
    AlbumTile,
    SpoilerPhoto,
    SpoilerAlbumTile,
}

/// Why the upload shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Out {
    Sending,
    Failed,
    /// A media edit of a delivered message.
    Editing,
}

struct Case {
    media: Media,
    /// The message's content, to deliver it again once sent.
    content: String,
    app: Entity<QuillApp>,
    vcx: VisualTestContext,
    /// A click asked the round video to play. No clip plays while the
    /// upload shows (`inline_video`), so the history's next pass drops the
    /// request: it is read in the same update as the click.
    asked_to_play: bool,
    /// The file a click on the thumbed document opens; removed on drop.
    document: Option<std::path::PathBuf>,
}

impl Drop for Case {
    fn drop(&mut self) {
        if let Some(path) = &self.document {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn sending_state(out: Out) -> &'static str {
    match out {
        Out::Sending => r#","sending_state":{"@type":"messageSendingStatePending","sending_id":1}"#,
        Out::Failed => {
            r#","sending_state":{"@type":"messageSendingStateFailed","error":{"@type":"error","code":400,"message":"FILE_PART_MISSING"},"can_retry":true,"need_another_sender":false,"need_another_reply_quote":false,"need_drop_reply":false,"required_paid_message_star_count":0,"retry_after":0}"#
        }
        Out::Editing => "",
    }
}

fn update(id: i64, album: i64, out: Out, content: &str) -> String {
    let album = match album {
        0 => String::new(),
        album => format!(r#","media_album_id":"{album}""#),
    };
    format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":true,"date":1790640000{album}{},"content":{content}}}}}"#,
        sending_state(out)
    )
}

const CAPTION: &str = r#"{"@type":"formattedText","text":"","entities":[]}"#;

fn thumbnail(id: i32) -> String {
    let picture = crate::ui::demo::demo_media_allowlist().join("demo-gif-still-wide.jpg");
    let file = crate::ui::demo::demo_file_json(id, &picture.to_string_lossy(), true);
    format!(
        r#"{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":320,"height":180,"file":{file}}}"#
    )
}

fn photo(file: &str, spoiler: bool) -> String {
    format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"x","photo":{file},"width":640,"height":480,"progressive_sizes":[]}}]}},"caption":{CAPTION},"show_caption_above_media":false,"has_spoiler":{spoiler},"is_secret":false}}"#
    )
}

/// `uploading_file` with no local copy.
fn remote_file(id: i32) -> String {
    let local = crate::ui::demo::demo_media_allowlist().join("demo-clip-12s.mp4");
    let local = serde_json::to_string(&local.to_string_lossy()).expect("path");
    uploading_file(id, UPLOAD_SIZE / 2)
        .replace(&local, r#""""#)
        .replace(
            r#""is_downloading_completed":true"#,
            r#""is_downloading_completed":false"#,
        )
}

fn video(file: i32, spoiler: bool) -> String {
    let file = uploading_file(file, UPLOAD_SIZE / 2);
    crate::ui::history::upload_demo::video_content(&file, None, "").replace(
        r#""has_spoiler":false"#,
        &format!(r#""has_spoiler":{spoiler}"#),
    )
}

fn document(name: &str, mime: &str, file: &str) -> String {
    let thumb = thumbnail(9850);
    format!(
        r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"{name}","mime_type":"{mime}","minithumbnail":null,"thumbnail":{thumb},"document":{file}}},"caption":{CAPTION}}}"#
    )
}

impl Case {
    fn new(cx: &mut TestAppContext, media: Media, out: Out) -> Self {
        let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
        let file = 9801;
        let uploading = uploading_file(file, UPLOAD_SIZE / 2);
        let mut path = None;
        let mut content = String::new();
        let mut one = |built: String| {
            content = built;
            vec![update(ID, 0, out, &content)]
        };
        let updates = match media {
            Media::Photo => one(photo(&uploading, false)),
            Media::RemotePhoto => one(photo(&remote_file(file), false)),
            Media::SpoilerPhoto => one(photo(&uploading, true)),
            Media::Video => one(video(file, false)),
            Media::AlbumTile => (0..2)
                .map(|i| update(ID + i, ID, out, &video(file + i as i32, false)))
                .collect(),
            Media::SpoilerAlbumTile => (0..2)
                .map(|i| update(ID + i, ID, out, &video(file + i as i32, true)))
                .collect(),
            Media::Gif => one(format!(
                r#"{{"@type":"messageAnimation","animation":{{"@type":"animation","duration":4,"width":640,"height":360,"file_name":"a.mp4","mime_type":"video/mp4","has_stickers":false,"minithumbnail":null,"thumbnail":null,"animation":{uploading}}},"caption":{CAPTION},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}"#
            )),
            Media::VideoNote => {
                // Inline playback, as with a decoder, on any machine.
                crate::ui::video_player::tests::queue_scripted_ready();
                one(format!(
                    r#"{{"@type":"messageVideoNote","video_note":{{"@type":"videoNote","duration":6,"waveform":"","length":240,"minithumbnail":null,"thumbnail":null,"speech_recognition_result":null,"video":{uploading}}},"is_viewed":false,"is_secret":false}}"#
                ))
            }
            Media::PictureFile => one(document("d.png", "image/png", &uploading)),
            Media::ThumbedDocument => {
                // An executable: opening it asks first, in Quill's own box.
                let exe = std::env::temp_dir().join(format!(
                    "quill-upload-click-{}-{out:?}-{:?}.exe",
                    std::process::id(),
                    std::thread::current().id()
                ));
                std::fs::write(&exe, b"x").expect("write document");
                let file = uploading.replace(
                    &serde_json::to_string(
                        &crate::ui::demo::demo_media_allowlist()
                            .join("demo-clip-12s.mp4")
                            .to_string_lossy(),
                    )
                    .expect("path"),
                    &serde_json::to_string(&exe.to_string_lossy()).expect("path"),
                );
                path = Some(exe);
                one(document("setup.exe", "application/octet-stream", &file))
            }
        };
        app.update(&mut vcx, |app, cx| {
            if let Some(history) = app
                .demo_session
                .as_mut()
                .and_then(|session| session.histories.get_mut(&11))
            {
                history.messages.clear();
            }
            app.apply_demo_uploads(updates, cx);
            if let Some(session) = app.demo_session.as_mut() {
                // A delivered GIF then shows its still, decoder or not.
                session.settings.media_prefs.autoplay_gifs = false;
            }
        });
        frames(&mut vcx);
        app.update(&mut vcx, |app, cx| app.jump_to_latest_messages(cx));
        frames(&mut vcx);
        let mut case = Self {
            media,
            content,
            app,
            vcx,
            asked_to_play: false,
            document: path,
        };
        if out == Out::Editing {
            case.start_edit();
        }
        case
    }

    /// A media edit of the message goes out.
    fn start_edit(&mut self) {
        self.app.update(&mut self.vcx, |app, cx| {
            let session = app.demo_session.as_mut().expect("a demo session");
            let request =
                session.request_for_message(RequestPurpose::EditMessage, ChatId(11), MessageId(ID));
            session.media.edit_uploads.start(
                EditUpload {
                    request,
                    chat_id: ChatId(11),
                    message_id: MessageId(ID),
                    kind: quill::composer::EditMediaKind::Video,
                    path: "/nowhere/new.mp4".into(),
                    file: None,
                    stage: Default::default(),
                },
                &session.requests,
            );
            app.notify_conversation(cx);
            cx.notify();
        });
        frames(&mut self.vcx);
    }

    /// The upload ends: the edit is answered, or the send goes through.
    fn finish_upload(&mut self, out: Out) {
        let content = &self.content;
        let sent = format!(
            r#"{{"@type":"updateMessageSendSucceeded","old_message_id":{ID},"message":{{"id":{},"chat_id":11,"is_outgoing":true,"date":1790640000,"content":{content}}}}}"#,
            ID + 100
        );
        self.app.update(&mut self.vcx, |app, cx| {
            if out == Out::Editing {
                let session = app.demo_session.as_mut().expect("a demo session");
                let request = session
                    .media
                    .edit_uploads
                    .of(ChatId(11), MessageId(ID), &session.requests)
                    .map(|edit| edit.request)
                    .expect("the edit");
                session.requests.take(request);
                app.notify_conversation(cx);
                cx.notify();
            } else {
                app.apply_demo_uploads(vec![sent], cx);
            }
        });
        frames(&mut self.vcx);
    }

    fn shows(&mut self, selector: String) -> bool {
        self.vcx.debug_bounds(selector.leak()).is_some()
    }

    fn disc(&mut self) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        let key = match self.media {
            Media::AlbumTile | Media::SpoilerAlbumTile => ID * 64,
            _ => ID,
        };
        let selector: &'static str = format!("upload-disc-{key}").leak();
        self.vcx.debug_bounds(selector).expect(selector)
    }

    fn click(&mut self, at: gpui_kit::Point<gpui_kit::Pixels>) {
        let app = self.app.clone();
        self.asked_to_play = self.vcx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: at,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: at,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            app.read(cx)
                .players
                .inline_videos
                .demand((11, ID))
                .is_some()
        });
        frames(&mut self.vcx);
    }

    /// A click on the media, clear of the disc.
    fn click_beside_disc(&mut self) {
        let disc = self.disc();
        let beside = match self.media {
            // The 44 px disc sits in the middle of a 72 px picture.
            Media::ThumbedDocument => px(28.),
            _ => px(40.),
        };
        self.click(disc.center() - point(beside, px(0.)));
    }

    /// What a click on this media does without an upload has happened.
    fn acted(&mut self) -> bool {
        let media = self.media;
        let asked_to_play = self.asked_to_play;
        self.app.read_with(&self.vcx, |app, _| match media {
            Media::Photo
            | Media::RemotePhoto
            | Media::Gif
            | Media::Video
            | Media::PictureFile
            | Media::AlbumTile => app.viewer.state.is_open(),
            Media::VideoNote => asked_to_play,
            Media::ThumbedDocument => app.privacy.extra.file_open.is_some(),
            Media::SpoilerPhoto | Media::SpoilerAlbumTile => app
                .message_ui
                .revealed
                .spoiler_shown(&quill::media_spoiler::media_key(ChatId(11), MessageId(ID))),
        })
    }
}

const ALL: [Media; 10] = [
    Media::Photo,
    Media::RemotePhoto,
    Media::Gif,
    Media::Video,
    Media::VideoNote,
    Media::PictureFile,
    Media::ThumbedDocument,
    Media::AlbumTile,
    Media::SpoilerPhoto,
    Media::SpoilerAlbumTile,
];

fn states(media: Media) -> Vec<Out> {
    match media {
        // A round video message's media cannot be edited.
        Media::VideoNote => vec![Out::Sending, Out::Failed],
        _ => vec![Out::Sending, Out::Failed, Out::Editing],
    }
}

fn click_beside_disc_acts(cx: &mut TestAppContext, media: Media) {
    for out in states(media) {
        let mut case = Case::new(cx, media, out);
        assert!(!case.acted(), "{media:?} {out:?}: acted on its own");
        case.click_beside_disc();
        assert!(
            case.acted(),
            "{media:?} {out:?}: a click beside the disc did nothing"
        );
    }
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_photo(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::Photo);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_photo_that_is_not_here(cx: &mut TestAppContext) {
    let case = Case::new(cx, Media::RemotePhoto, Out::Failed);
    let here = case.app.read_with(&case.vcx, |app, _| {
        app.session()
            .and_then(|session| session.file(quill::ids::FileId(9801)))
            .is_some_and(|file| file.usable_path().is_some())
    });
    assert!(!here, "the fixture has no local copy");
    drop(case);
    click_beside_disc_acts(cx, Media::RemotePhoto);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_gif(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::Gif);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_video(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::Video);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_plays_an_uploading_round_video(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::VideoNote);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_picture_file(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::PictureFile);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_thumbed_document(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::ThumbedDocument);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_album_tile(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::AlbumTile);
}

#[gpui_kit::test]
fn a_click_beside_the_disc_reveals_an_uploading_spoiler(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::SpoilerPhoto);
    click_beside_disc_acts(cx, Media::SpoilerAlbumTile);
}

#[gpui_kit::test]
fn the_link_under_an_uploading_documents_name_opens_it(cx: &mut TestAppContext) {
    for out in states(Media::ThumbedDocument) {
        let mut case = Case::new(cx, Media::ThumbedDocument, out);
        let selector: &'static str = format!("doc-action-{ID}").leak();
        let link = case.vcx.debug_bounds(selector).expect(selector);
        case.click(link.center());
        assert!(case.acted(), "{out:?}: the link did nothing");
    }
}

#[gpui_kit::test]
fn a_click_on_the_disc_does_not_also_act_on_the_media(cx: &mut TestAppContext) {
    for media in ALL {
        for out in states(media) {
            let mut case = Case::new(cx, media, out);
            let disc = case.disc();
            case.click(disc.center());
            assert!(!case.acted(), "{media:?} {out:?}");
            // A pending send asks before it cancels; a failed one retries.
            let asked = case
                .app
                .read_with(&case.vcx, |app, _| app.cancel_upload_asked());
            assert_eq!(asked, out != Out::Failed, "{media:?} {out:?}");
        }
    }
}

#[gpui_kit::test]
fn the_disc_is_the_only_button_and_tab_stop_of_uploading_media(cx: &mut TestAppContext) {
    for media in ALL {
        // An album holds two tiles, each with its own disc.
        let controls = match media {
            Media::AlbumTile | Media::SpoilerAlbumTile => 2,
            // A round video has "Transcribe" under it.
            Media::VideoNote => 2,
            _ => 1,
        };
        for out in states(media) {
            let mut case = Case::new(cx, media, out);
            // A file that is here has "Quick Look" under its name.
            let quick_look = matches!(media, Media::ThumbedDocument)
                && case.vcx.update(|window, _| window.can_preview_files());
            let controls = controls + usize::from(quick_look);
            let disc = case.disc();
            let tree = draw_a11y_tree(&mut case.vcx);
            let list = find_history_list(&tree).id;
            let buttons: Vec<_> = subtree_ids(&tree, list)
                .into_iter()
                .filter_map(|id| find_node(&tree, id))
                .filter(|node| node.role == Role::Button)
                // The row's own buttons: its menu, and on a delivered
                // message (under edit) reply and react.
                .filter(|node| {
                    ![
                        keys::Q_MEDIA_MESSAGE_ACTIONS,
                        keys::Q_MEDIA_REPLY,
                        keys::Q_MEDIA_REACT_2,
                    ]
                    .into_iter()
                    .any(|key| node.label.as_deref() == Some(tr(key)))
                })
                .collect();
            let labels: Vec<_> = buttons
                .iter()
                .filter_map(|node| node.label.clone())
                .collect();
            assert_eq!(buttons.len(), controls, "{media:?} {out:?}: {labels:?}");
            assert!(
                buttons
                    .iter()
                    .any(|node| node.bounds.is_some_and(|b| b.contains(&disc.center()))),
                "{media:?} {out:?}: {labels:?}"
            );
            assert_eq!(
                tab_stops(&mut case),
                controls,
                "{media:?} {out:?}: {labels:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn no_badge_sits_under_the_upload_sizes(cx: &mut TestAppContext) {
    for (media, badge) in [(Media::Gif, "gif-badge"), (Media::PictureFile, "file-pill")] {
        for out in states(media) {
            let mut case = Case::new(cx, media, out);
            assert!(
                case.shows(format!("upload-status-{ID}")),
                "{media:?} {out:?}: the sizes"
            );
            assert!(!case.shows(badge.into()), "{media:?} {out:?}: a badge");
            case.finish_upload(out);
            let id = if out == Out::Editing { ID } else { ID + 100 };
            assert!(
                !case.shows(format!("upload-status-{id}")),
                "{media:?} {out:?}: still uploading"
            );
            assert!(case.shows(badge.into()), "{media:?} {out:?}: no badge back");
        }
    }
}

/// How many Tab presses stay inside the history once focus is on it.
fn tab_stops(case: &mut Case) -> usize {
    let history = case
        .app
        .read_with(&case.vcx, |app, _| app.message_ui.history_focus.clone());
    // The keyboard is the last input.
    case.vcx.simulate_keystrokes("tab");
    frames(&mut case.vcx);
    case.vcx.update(|window, cx| {
        window.focus(&history, cx);
        window.draw(cx).clear(cx);
        let mut stops = 0;
        while stops < 20 {
            window.focus_next(cx);
            if history.is_focused(window) || !history.contains_focused(window, cx) {
                break;
            }
            stops += 1;
        }
        stops
    })
}
