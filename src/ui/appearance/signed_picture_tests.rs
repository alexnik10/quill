//! A picture is as wide as the inside of its bubble in ordinary posts, with the
//! time on it or under it: a signature, views, a comments bar, buttons. On both
//! bases, and the inline player decodes for the same width.
//!
//! It does not hold for every post. With the time under the picture, a very
//! long time line (edited, pinned, with views, in the 12-hour clock) makes the
//! bubble slightly wider than a small picture, as it always did.
//!
//! A widget's time goes under a caption that reads from right to left.

use super::message_tests::{open, send, set};
use super::tests::{Named, follow, frames};
use super::time_and_gradient_tests::{part_of_bubble, speak, to_the_end};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::message_media::{MediaFrameKind, media_frame_for};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px};
use quill::clock_style::ClockStyle;
use quill::density::Density;
use quill::ids::MessageId;
use quill::telegram::envelope::ChatKind;

const SIGNED: &str = r#","author_signature":"An author with a long name""#;
const VIEWS: &str =
    r#","interaction_info":{"@type":"messageInteractionInfo","view_count":1234,"forward_count":0}"#;
const COMMENTS: &str = r#","interaction_info":{"@type":"messageInteractionInfo","view_count":1234,"forward_count":0,"reply_info":{"@type":"messageReplyInfo","reply_count":3,"recent_replier_ids":[],"last_read_inbox_message_id":0,"last_read_outbox_message_id":0,"last_message_id":0}}"#;
const BUTTON: &str = r#","reply_markup":{"@type":"replyMarkupInlineKeyboard","rows":[[{"@type":"inlineKeyboardButton","text":"Go","type":{"@type":"inlineKeyboardButtonTypeUrl","url":"https://example.org"}}]]}"#;
const EDITED: &str = r#","edit_date":1790700100,"is_pinned":true"#;

fn file(id: u64) -> String {
    format!(
        r#"{{"@type":"file","id":{id},"size":10,"expected_size":10,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":10}}}}"#
    )
}

/// A photo of 40 by 40 and a video of 200 by 120, with this caption and these fields.
fn post(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    ids: [u64; 2],
    (caption, above): (&str, bool),
    more: &str,
) {
    let rest = format!(
        r#""caption":{{"@type":"formattedText","text":"{caption}","entities":[]}},"show_caption_above_media":{above},"has_spoiler":false,"is_secret":false}}{more}"#
    );
    let [photo, video] = ids;
    let picture = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"m","photo":{},"width":40,"height":40,"progressive_sizes":[]}}]}},{rest}"#,
        file(photo)
    );
    send(app, vcx, photo, false, &picture);
    let clip = format!(
        r#"{{"@type":"messageVideo","video":{{"@type":"video","duration":12,"width":200,"height":120,"file_name":"c.mp4","mime_type":"video/mp4","has_stickers":false,"supports_streaming":true,"minithumbnail":null,"thumbnail":null,"video":{}}},"alternative_videos":[],"storyboards":[],"cover":null,"start_timestamp":0,{rest}"#,
        file(video)
    );
    send(app, vcx, video, false, &clip);
}

/// The width of the picture `photo-<id>` or `video-<id>`, after a check that
/// its bubble has nothing beside it.
fn width(vcx: &mut VisualTestContext, kind: &str, id: u64, what: &str) -> f32 {
    let selector: &'static str = format!("{kind}-{id}").leak();
    let picture = vcx.debug_bounds(selector).expect(selector).size.width;
    let inside = part_of_bubble(vcx, id).size.width;
    assert_eq!(picture, inside, "{what}: {kind} in its bubble");
    f32::from(picture)
}

/// The width the inline player decodes a row's video for.
fn decoded(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, id: u64) -> f32 {
    app.update(vcx, |app, cx| {
        let id = MessageId(id as i64);
        let mut rows = app.history.rows.iter();
        let row = rows.find(|row| row.message(id).is_some()).expect("a row");
        let message = row.message(id).expect("a message");
        let caption = app.inline_caption_width(message, Some(row.chrome()), cx);
        f32::from(media_frame_for(MediaFrameKind::Video, 200, 120, caption, 430).0)
    })
}

#[gpui_kit::test]
fn a_picture_fills_the_bubble_of_an_ordinary_post(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-signed");
    let _clock = ClockStyle::Hour12.pin();
    speak("ru");
    let file = Named::new("signed");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("a session");
        let chat = session.chats.get_mut(&11).expect("the chat");
        // A channel, whose posts have comments.
        chat.kind = ChatKind::Supergroup {
            supergroup_id: 4242,
            is_channel: true,
        };
    });
    // The width main gives each, and whether the time stands on the picture.
    let posts = [
        (
            "signed, a short caption",
            ("Look", false),
            format!("{SIGNED}{VIEWS}"),
            false,
        ),
        (
            "signed, comments",
            ("", false),
            format!("{SIGNED}{COMMENTS}"),
            false,
        ),
        (
            "signed, a caption and comments",
            ("Look", false),
            format!("{SIGNED}{COMMENTS}"),
            false,
        ),
        (
            "signed, a button",
            ("", false),
            format!("{SIGNED}{VIEWS}{BUTTON}"),
            false,
        ),
        (
            "signed, the caption above",
            ("Look", true),
            format!("{SIGNED}{VIEWS}"),
            false,
        ),
        (
            "edited, the caption above",
            ("Look", true),
            EDITED.to_string(),
            true,
        ),
        (
            "signed alone",
            ("", false),
            format!("{SIGNED}{VIEWS}"),
            true,
        ),
    ];
    for (nth, (what, caption, more, on_picture)) in posts.into_iter().enumerate() {
        let ids = [1300 + 2 * nth as u64, 1301 + 2 * nth as u64];
        post(&app, vcx, ids, caption, &more);
        for base in ["classic", "floating"] {
            for large in [false, true] {
                let body = if large {
                    "message.time.text.size: 16;"
                } else {
                    ""
                };
                file.write(&format!("base: {base}; {body}"));
                follow(&app, vcx, &file);
                set(&app, vcx, Density::Standard, 14);
                to_the_end(&app, vcx);
                let what = format!("{what}, {base}, large {large}");
                for (kind, id) in ["photo", "video"].into_iter().zip(ids) {
                    let drawn = width(vcx, kind, id, &what);
                    match on_picture {
                        // As on main, whatever the signature is.
                        false if !large => assert_eq!(drawn, 200., "{what}: {kind}"),
                        true if large => assert!(drawn > 200., "{what}: {kind} {drawn}"),
                        _ => {}
                    }
                }
                let drawn = width(vcx, "video", ids[1], &what);
                assert_eq!(decoded(&app, vcx, ids[1]), drawn, "{what}: decoded");
                if on_picture {
                    let pill = vcx.debug_bounds("media-time").expect("a time");
                    assert!(pill.size.width + px(12.) <= px(drawn), "{what}: {pill:?}");
                }
            }
        }
    }
    frames(vcx);
}

/// The time shares the last line of a widget's caption, but not of one that
/// reads from right to left: there it has a line of its own.
#[gpui_kit::test]
fn a_widget_s_time_goes_under_a_right_to_left_caption(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-widget-caption");
    let _clock = ClockStyle::Hour24.pin();
    let file = Named::new("widget-caption");
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    let captions = ["Look here", "שלום", "مرحبا"];
    for (id, caption) in (1400..).zip(captions) {
        let content = format!(
            r#"{{"@type":"messageWidget","width":320,"height":100,"html":"<p>hi</p>","public_data":"","chat_data":"","caption":{{"@type":"formattedText","text":"{caption}","entities":[]}}}}"#
        );
        send(&app, vcx, id, false, &content);
    }
    for base in ["classic", "floating"] {
        file.write(&format!("base: {base};"));
        follow(&app, vcx, &file);
        to_the_end(&app, vcx);
        let shares_a_line = |vcx: &mut VisualTestContext, id: u64| {
            vcx.update(|window, _| {
                let row = window.within(("row", id));
                row.try_find("time-place").is_some()
            })
        };
        assert!(shares_a_line(vcx, 1400), "{base}: left to right");
        for id in [1401, 1402] {
            assert!(!shares_a_line(vcx, id), "{base}: {id}");
            assert!(row_height(vcx, id) > row_height(vcx, 1400), "{base}: {id}");
        }
    }
}

fn row_height(vcx: &mut VisualTestContext, id: u64) -> f32 {
    f32::from(super::tests::bounds(vcx, ("row", id)).size.height)
}
