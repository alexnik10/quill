//! Mouse behaviour of media whose upload shows (pending or failed): a click
//! beside the round disc does what it does without the upload, while the
//! screen reader and the Tab key find only the disc.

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

const ID: i64 = 9800;

#[derive(Clone, Copy, Debug)]
enum Media {
    Photo,
    Gif,
    Video,
    VideoNote,
    PictureFile,
    ThumbedDocument,
    AlbumTile,
    SpoilerPhoto,
    SpoilerAlbumTile,
}

struct Case {
    media: Media,
    failed: bool,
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

fn sending(failed: bool) -> &'static str {
    if failed {
        r#"{"@type":"messageSendingStateFailed","error":{"@type":"error","code":400,"message":"FILE_PART_MISSING"},"can_retry":true,"need_another_sender":false,"need_another_reply_quote":false,"need_drop_reply":false,"required_paid_message_star_count":0,"retry_after":0}"#
    } else {
        r#"{"@type":"messageSendingStatePending","sending_id":1}"#
    }
}

fn update(id: i64, album: i64, failed: bool, content: &str) -> String {
    let album = match album {
        0 => String::new(),
        album => format!(r#","media_album_id":"{album}""#),
    };
    format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":11,"is_outgoing":true,"date":1790640000{album},"sending_state":{},"content":{content}}}}}"#,
        sending(failed)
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

fn photo(file: i32, spoiler: bool) -> String {
    let file = uploading_file(file, UPLOAD_SIZE / 2);
    format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"x","photo":{file},"width":640,"height":480,"progressive_sizes":[]}}]}},"caption":{CAPTION},"show_caption_above_media":false,"has_spoiler":{spoiler},"is_secret":false}}"#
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
    fn new(cx: &mut TestAppContext, media: Media, failed: bool) -> Self {
        let (app, mut vcx) = new_app_with_layout(cx, LayoutStyle::Floating, false);
        let file = 9801;
        let mut path = None;
        let updates = match media {
            Media::Photo => vec![update(ID, 0, failed, &photo(file, false))],
            Media::SpoilerPhoto => vec![update(ID, 0, failed, &photo(file, true))],
            Media::Video => vec![update(ID, 0, failed, &video(file, false))],
            Media::AlbumTile => (0..2)
                .map(|i| update(ID + i, ID, failed, &video(file + i as i32, false)))
                .collect(),
            Media::SpoilerAlbumTile => (0..2)
                .map(|i| update(ID + i, ID, failed, &video(file + i as i32, true)))
                .collect(),
            Media::Gif => {
                let file = uploading_file(file, UPLOAD_SIZE / 2);
                let content = format!(
                    r#"{{"@type":"messageAnimation","animation":{{"@type":"animation","duration":4,"width":640,"height":360,"file_name":"a.mp4","mime_type":"video/mp4","has_stickers":false,"minithumbnail":null,"thumbnail":null,"animation":{file}}},"caption":{CAPTION},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}"#
                );
                vec![update(ID, 0, failed, &content)]
            }
            Media::VideoNote => {
                // Inline playback, as with a decoder, on any machine.
                crate::ui::video_player::tests::queue_scripted_ready();
                let file = uploading_file(file, UPLOAD_SIZE / 2);
                let content = format!(
                    r#"{{"@type":"messageVideoNote","video_note":{{"@type":"videoNote","duration":6,"waveform":"","length":240,"minithumbnail":null,"thumbnail":null,"speech_recognition_result":null,"video":{file}}},"is_viewed":false,"is_secret":false}}"#
                );
                vec![update(ID, 0, failed, &content)]
            }
            Media::PictureFile => {
                let file = uploading_file(file, UPLOAD_SIZE / 2);
                vec![update(
                    ID,
                    0,
                    failed,
                    &document("d.png", "image/png", &file),
                )]
            }
            Media::ThumbedDocument => {
                // An executable: opening it asks first, in Quill's own box.
                let exe = std::env::temp_dir().join(format!(
                    "quill-upload-click-{}-{failed}-{:?}.exe",
                    std::process::id(),
                    std::thread::current().id()
                ));
                std::fs::write(&exe, b"x").expect("write document");
                let file = uploading_file(file, UPLOAD_SIZE / 2).replace(
                    &serde_json::to_string(
                        &crate::ui::demo::demo_media_allowlist()
                            .join("demo-clip-12s.mp4")
                            .to_string_lossy(),
                    )
                    .expect("path"),
                    &serde_json::to_string(&exe.to_string_lossy()).expect("path"),
                );
                path = Some(exe);
                vec![update(
                    ID,
                    0,
                    failed,
                    &document("setup.exe", "application/octet-stream", &file),
                )]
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
        });
        frames(&mut vcx);
        app.update(&mut vcx, |app, cx| app.jump_to_latest_messages(cx));
        frames(&mut vcx);
        Self {
            media,
            failed,
            app,
            vcx,
            asked_to_play: false,
            document: path,
        }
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
            Media::Photo | Media::Gif | Media::Video | Media::PictureFile | Media::AlbumTile => {
                app.viewer.state.is_open()
            }
            Media::VideoNote => asked_to_play,
            Media::ThumbedDocument => app.privacy.extra.file_open.is_some(),
            Media::SpoilerPhoto | Media::SpoilerAlbumTile => app
                .message_ui
                .revealed
                .spoiler_shown(&quill::media_spoiler::media_key(ChatId(11), MessageId(ID))),
        })
    }
}

const ALL: [Media; 9] = [
    Media::Photo,
    Media::Gif,
    Media::Video,
    Media::VideoNote,
    Media::PictureFile,
    Media::ThumbedDocument,
    Media::AlbumTile,
    Media::SpoilerPhoto,
    Media::SpoilerAlbumTile,
];

fn click_beside_disc_acts(cx: &mut TestAppContext, media: Media) {
    for failed in [false, true] {
        let mut case = Case::new(cx, media, failed);
        assert!(!case.acted(), "{media:?} failed={failed}: acted on its own");
        case.click_beside_disc();
        assert!(
            case.acted(),
            "{media:?} failed={failed}: a click beside the disc did nothing"
        );
    }
}

#[gpui_kit::test]
fn a_click_beside_the_disc_opens_an_uploading_photo(cx: &mut TestAppContext) {
    click_beside_disc_acts(cx, Media::Photo);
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
    for failed in [false, true] {
        let mut case = Case::new(cx, Media::ThumbedDocument, failed);
        let selector: &'static str = format!("doc-action-{ID}").leak();
        let link = case.vcx.debug_bounds(selector).expect(selector);
        case.click(link.center());
        assert!(case.acted(), "failed={failed}: the link did nothing");
    }
}

#[gpui_kit::test]
fn a_click_on_the_disc_does_not_also_act_on_the_media(cx: &mut TestAppContext) {
    for media in ALL {
        for failed in [false, true] {
            let mut case = Case::new(cx, media, failed);
            let disc = case.disc();
            case.click(disc.center());
            assert!(!case.acted(), "{media:?} failed={failed}");
            // A pending send asks before it cancels; a failed one retries.
            let asked = case
                .app
                .read_with(&case.vcx, |app, _| app.cancel_upload_asked());
            assert_eq!(asked, !case.failed, "{media:?} failed={failed}");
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
        for failed in [false, true] {
            let mut case = Case::new(cx, media, failed);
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
                // The row's own menu button, on every message.
                .filter(|node| node.label.as_deref() != Some(tr(keys::Q_MEDIA_MESSAGE_ACTIONS)))
                .collect();
            let labels: Vec<_> = buttons
                .iter()
                .filter_map(|node| node.label.clone())
                .collect();
            assert_eq!(
                buttons.len(),
                controls,
                "{media:?} failed={failed}: {labels:?}"
            );
            assert!(
                buttons
                    .iter()
                    .any(|node| node.bounds.is_some_and(|b| b.contains(&disc.center()))),
                "{media:?} failed={failed}: {labels:?}"
            );
            assert_eq!(
                tab_stops(&mut case),
                controls,
                "{media:?} failed={failed}: {labels:?}"
            );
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
