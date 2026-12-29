//! What the message values of a style file change, measured in the drawn
//! window: the time in the corner, pictures to the edges and code.

use super::message_tests::{open, send, set};
use super::tests::{Named, bounds, follow, frames};
use super::time_and_gradient_tests::to_the_end;
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use crate::ui::history::saved_sender::saved_chrome;
use crate::ui::history_row::RowChrome;
use crate::ui::message_text::code_look;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use quill::density::Density;

const BASES: [&str; 2] = ["classic", "floating"];
const EDITED: &str = r#","edit_date":1790700100"#;
const VIEWS: &str = r#","interaction_info":{"@type":"messageInteractionInfo","view_count":12400,"forward_count":0}"#;

fn file(id: u64) -> String {
    format!(
        r#"{{"@type":"file","id":{id},"size":461000,"expected_size":461000,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":461000}}}}"#
    )
}

fn caption(text: &str) -> String {
    format!(r#""caption":{{"@type":"formattedText","text":"{text}","entities":[]}}"#)
}

fn document(id: u64, name: &str, text: &str) -> String {
    format!(
        r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"{name}","mime_type":"application/zip","document":{}}},{}}}"#,
        file(id),
        caption(text)
    )
}

fn voice(id: u64) -> String {
    format!(
        r#"{{"@type":"messageVoiceNote","voice_note":{{"@type":"voiceNote","duration":42,"waveform":"","mime_type":"audio/ogg","voice":{}}},{},"is_listened":false}}"#,
        file(id),
        caption("")
    )
}

fn audio(id: u64) -> String {
    format!(
        r#"{{"@type":"messageAudio","audio":{{"@type":"audio","duration":200,"title":"A song with a long name that fills the line","performer":"Somebody","file_name":"a.mp3","mime_type":"audio/mpeg","audio":{}}},{}}}"#,
        file(id),
        caption("")
    )
}

fn named(vcx: &mut VisualTestContext, name: String) -> Option<Bounds<Pixels>> {
    vcx.debug_bounds(name.leak())
}

fn time(vcx: &mut VisualTestContext, id: u64, what: &str) -> Bounds<Pixels> {
    vcx.update(|window, _| {
        let row = window.within(("row", id));
        row.try_find("time-place")
            .unwrap_or_else(|| panic!("no time: {what}"))
            .bounds()
    })
}

fn height(vcx: &mut VisualTestContext, id: u64) -> f32 {
    f32::from(bounds(vcx, ("row", id)).size.height)
}

fn covers(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.left() < b.right() && b.left() < a.right() && a.top() < b.bottom() && b.top() < a.bottom()
}

/// The pieces of row `id` that its time must leave alone.
fn parts(vcx: &mut VisualTestContext, id: u64) -> Vec<Bounds<Pixels>> {
    [
        format!("doc-meta-{id}"),
        format!("voice-meta-{id}"),
        format!("waveform-{id}"),
        format!("transcribe-{id}"),
    ]
    .into_iter()
    .filter_map(|name| named(vcx, name))
    .collect()
}

fn place(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    file: &Named,
    base: &str,
    stand: &str,
) {
    file.write(&format!("base: {base}; message.time.place: {stand};"));
    follow(app, vcx, file);
    to_the_end(app, vcx);
}

#[gpui_kit::test]
fn the_time_shares_the_last_line_and_covers_nothing(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-time-place");
    let style = Named::new("time-place");
    let (app, mut vcx) = open(cx, 1400.);
    let vcx = &mut vcx;
    let rows: [(u64, bool, String, &str); 6] = [
        (5001, false, document(9001, "report.zip", ""), ""),
        (5002, true, document(9002, "report.zip", ""), EDITED),
        (5003, false, voice(9003), ""),
        (5004, true, voice(9004), VIEWS),
        (5005, false, audio(9005), EDITED),
        (5006, true, document(9006, "notes.zip", "A caption"), VIEWS),
    ];
    for (id, ours, content, more) in &rows {
        send(&app, vcx, *id, *ours, &format!("{content}{more}"));
    }
    for base in BASES {
        for width in [1100., 380.] {
            for density in [Density::Standard, Density::Compact] {
                for setting in [12, 20] {
                    vcx.simulate_resize(size(px(width), px(1400.)));
                    set(&app, vcx, density, setting);
                    for (id, ..) in &rows {
                        let what = format!("{base} {width} {density:?} {setting} {id}");
                        place(&app, vcx, &style, base, "own_line");
                        let usual = height(vcx, *id);
                        place(&app, vcx, &style, base, "in_corner");
                        let low = height(vcx, *id);
                        assert!(low <= usual, "{what}: {low} {usual}");
                        let time = time(vcx, *id, &what);
                        for part in parts(vcx, *id) {
                            assert!(!covers(time, part), "{what}: {time:?} {part:?}");
                        }
                        let row = bounds(vcx, ("row", *id));
                        assert!(row.contains(&time.center()), "{what}");
                        // Measuring and drawing agree: another frame moves nothing.
                        frames(vcx);
                        assert_eq!(height(vcx, *id), low, "{what}");
                    }
                }
            }
        }
    }
    // Right to left, the text's time keeps its own line under it; with the
    // style's own text size at both ends nothing covers it either.
    let hebrew = 5007;
    let words = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5dc}\u{5db}\u{5d5}\u{5dc}\u{5dd}";
    send(
        &app,
        vcx,
        hebrew,
        false,
        &document(9007, "report.zip", words),
    );
    for size in [10, 18] {
        style.write(&format!(
            "base: floating; message.time.place: in_corner; message.text.size: {size};"
        ));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        for (id, ..) in &rows {
            let time = time(vcx, *id, "text size");
            for part in parts(vcx, *id) {
                assert!(!covers(time, part), "{size} {id}: {time:?} {part:?}");
            }
        }
        vcx.update(|window, _| {
            let row = window.within(("row", hebrew));
            assert!(
                row.try_find("time-place").is_none(),
                "{size}: right to left"
            );
        });
    }
    // Where there is room the bubble is lower by about a line of the time.
    vcx.simulate_resize(size(px(1100.), px(1400.)));
    set(&app, vcx, Density::Standard, 14);
    for (id, ..) in &rows {
        place(&app, vcx, &style, "classic", "own_line");
        let usual = height(vcx, *id);
        place(&app, vcx, &style, "classic", "in_corner");
        assert!(height(vcx, *id) < usual - 8., "{id}: {usual}");
    }
}

const REPLY: &str = r#","reply_to":{"@type":"messageReplyToMessage","chat_id":11,"message_id":101,"checklist_task_id":0,"poll_option_id":""}"#;

/// Under a reply a photo's time goes onto the picture, and the line under it
/// goes.
#[gpui_kit::test]
fn a_photo_under_a_reply_carries_its_time(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-time-photo");
    let style = Named::new("time-photo");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let id = 5100;
    let photo = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{},"width":400,"height":300,"progressive_sizes":[]}}]}},{},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}{REPLY}"#,
        file(9100),
        caption("")
    );
    send(&app, vcx, id, false, &photo);
    for base in BASES {
        place(&app, vcx, &style, base, "own_line");
        let usual = height(vcx, id);
        place(&app, vcx, &style, base, "in_corner");
        assert!(height(vcx, id) < usual - 8., "{base}: {usual}");
        let picture = named(vcx, format!("photo-{id}")).expect("the photo");
        let pill = named(vcx, "media-time".into()).expect("its time");
        assert!(picture.contains(&pill.center()), "{base}");
    }
}

/// With `message.media.edge: to_edge` a photo under a reply is as wide as its
/// bubble, with the reply's strip clear of the edges.
#[gpui_kit::test]
fn a_photo_under_a_reply_goes_to_the_edges(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-media-edge");
    let style = Named::new("media-edge");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let id = 5200;
    let photo = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{},"width":400,"height":300,"progressive_sizes":[]}}]}},{},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}{REPLY}"#,
        file(9200),
        caption("")
    );
    send(&app, vcx, id, false, &photo);
    let gap = |vcx: &mut VisualTestContext| {
        let picture = named(vcx, format!("photo-{id}")).expect("the photo");
        let bubble = vcx.update(|window, _| {
            window
                .within(("row", id))
                .find(("bubble-extra", id))
                .bounds()
        });
        let headers = named(vcx, format!("row-headers-{id}")).expect("the reply");
        (
            picture.left() - bubble.left(),
            headers.left() - picture.left(),
        )
    };
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let picture = named(vcx, format!("photo-{id}")).expect("the photo");
        let strip = named(vcx, format!("row-headers-{id}")).expect("the reply");
        assert_eq!(picture.left(), strip.left(), "{base}: in the paddings");
        style.write(&format!("base: {base}; message.media.edge: to_edge;"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let (in_bubble, strip_inset) = gap(vcx);
        assert!(in_bubble.abs() < px(1.5), "{base}: {in_bubble:?}");
        assert!(strip_inset > px(4.), "{base}: {strip_inset:?}");
    }
}

/// Code takes a font that is installed, keeps the usual one otherwise, and a
/// block's header makes its row higher as measured.
#[gpui_kit::test]
fn code_has_its_own_font_line_and_header(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-code");
    let style = Named::new("code");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let id = 5300;
    let text = r#"{"@type":"messageText","text":{"@type":"formattedText","text":"run it\nlet x = 1;","entities":[{"@type":"textEntity","offset":0,"length":3,"type":{"@type":"textEntityTypeCode"}},{"@type":"textEntity","offset":7,"length":10,"type":{"@type":"textEntityTypePre"}}]}}"#;
    send(&app, vcx, id, false, text);
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let usual = height(vcx, id);
        let plain = code_look::font();
        assert_eq!(code_look::line_width(), 0.);
        style.write(&format!(
            "base: {base}; message.code.font: \"No Such Font\"; message.code_block.line: shown;
            message.code_block.header: always; message.code.color: soft_accent;"
        ));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        assert_eq!(code_look::font(), plain, "{base}: a missing font");
        assert_eq!(code_look::line_width(), 3.);
        assert!(code_look::header_always());
        let with_header = height(vcx, id);
        assert!(with_header > usual + 5., "{base}: {usual} {with_header}");
        frames(vcx);
        assert_eq!(height(vcx, id), with_header, "{base}");
    }
}

/// The forward line takes a small picture, and in Saved Messages the row gets
/// its sender's name.
#[gpui_kit::test]
fn a_forward_shows_who_it_is_from(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-forward");
    let style = Named::new("forward");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let id = 5400;
    let content = r#"{"@type":"messageText","text":{"@type":"formattedText","text":"words","entities":[]}},"forward_info":{"@type":"messageForwardInfo","origin":{"@type":"messageOriginHiddenUser","sender_name":"Ada Lovelace"},"date":1790600000,"source":null,"public_service_announcement_type":""}"#;
    send(&app, vcx, id, false, content);
    let line = |vcx: &mut VisualTestContext| {
        (
            named(vcx, "forward-photo".into()),
            vcx.update(|window, _| window.within(("row", id)).try_find("sender").is_some()),
        )
    };
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        assert_eq!(line(vcx), (None, false), "{base}");
        style.write(&format!(
            "base: {base}; message.forward.photo: shown; message.forward.color: accent;
            message.forward.text.size: 13; message.saved.sender: shown;"
        ));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let (photo, sender) = line(vcx);
        assert_eq!(photo.expect("a picture").size.width, px(15.), "{base}");
        // Not Saved Messages: nobody is named over the line.
        assert!(!sender, "{base}");
    }
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("a session");
        let me = match session.chats.get(&11).map(|chat| &chat.kind) {
            Some(quill::telegram::envelope::ChatKind::Private { user_id }) => user_id.0,
            other => panic!("chat 11 is private: {other:?}"),
        };
        session.my_user_id = Some(me);
        cx.notify();
    });
    frames(vcx);
    to_the_end(&app, vcx);
    let (_, sender) = line(vcx);
    assert!(sender, "Saved Messages names who it is from");
    // An open sublist holds one chat's messages: no row is named again.
    let renamed = |vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| {
            let session = app.demo_session.as_ref().expect("a session");
            let message = session
                .all_loaded_messages()
                .find(|message| message.id.0 == id as i64)
                .expect("the forward");
            let chrome = RowChrome {
                sender: None,
                outgoing: false,
                receipt: quill::state::OutboxReceiptView::None,
                sender_avatar: None,
                reply_header: None,
                forward_header: None,
                via_bot: None,
            };
            let mut look = quill::style::BubbleSizes::built_in().forward;
            look.saved_sender = quill::style::Shown::Shown;
            saved_chrome(&chrome, message, &look, Some(session), &[]).is_some()
        })
    };
    assert!(renamed(vcx));
    app.update(vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("a session");
        session.threads.saved.sublist = Some(quill::state::SavedSublistView {
            topic_id: 5,
            history: Default::default(),
        });
    });
    assert!(!renamed(vcx), "a sublist does not repeat the sender");
}

/// File rows: a picture sent as a file as a row, smaller details, the file's
/// size under a voice message, and a name that keeps its height.
#[gpui_kit::test]
fn file_rows_take_the_style_s_values(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-files");
    let style = Named::new("files");
    let (app, mut vcx) = open(cx, 1100.);
    let vcx = &mut vcx;
    let (picture, long, note) = (5500, 5501, 5502);
    let thumb = format!(
        r#"{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":320,"height":240,"file":{}}}"#,
        file(9501)
    );
    let sent = format!(
        r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"holiday.png","mime_type":"image/png","thumbnail":{thumb},"document":{}}},{}}}"#,
        file(9500),
        caption("")
    );
    send(&app, vcx, picture, false, &sent);
    let name = "An exceedingly long name of a report that cannot fit its row.zip";
    send(&app, vcx, long, false, &document(9502, name, ""));
    send(&app, vcx, note, false, &voice(9503));
    let width =
        |vcx: &mut VisualTestContext, name: String| named(vcx, name).expect("drawn").size.width;
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        assert!(
            named(vcx, format!("picture-file-{picture}")).is_some(),
            "{base}"
        );
        let details = width(vcx, format!("doc-meta-{long}"));
        let meta = width(vcx, format!("voice-meta-{note}"));
        let tall = height(vcx, long);
        style.write(&format!(
            "base: {base}; message.file.picture: row; message.file.details: hidden;
            message.file.name.shorten: middle; message.audio.file_size: shown;"
        ));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        assert!(
            named(vcx, format!("picture-file-{picture}")).is_none(),
            "{base}"
        );
        assert!(height(vcx, picture) < 130., "{base}: a row, not a photo");
        assert!(width(vcx, format!("doc-meta-{long}")) < details, "{base}");
        assert!(width(vcx, format!("voice-meta-{note}")) > meta, "{base}");
        assert_eq!(height(vcx, long), tall, "{base}: one line still");
        style.write(&format!(
            "base: {base}; message.file.name.text.size: 10; message.file.gap: 4;
            message.file.top_padding: 0;"
        ));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        assert!(height(vcx, long) < tall, "{base}: {tall}");
    }
}

/// `message.media.time: on_hover`: the time of a photo without a bubble is out
/// of sight until the pointer is on the picture, and stays where it was.
#[gpui_kit::test]
fn a_photo_s_time_waits_for_the_pointer(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-on-hover");
    let style = Named::new("on-hover");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let id = 5600;
    let photo = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{},"width":400,"height":300,"progressive_sizes":[]}}]}},{},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}"#,
        file(9600),
        caption("")
    );
    send(&app, vcx, id, false, &photo);
    let pill = |vcx: &mut VisualTestContext| named(vcx, "media-time".into());
    // Whether the pill's dark ground is painted.
    let seen = |vcx: &mut VisualTestContext, at: Bounds<Pixels>| {
        vcx.update(|window, _| {
            let scale = window.scale_factor();
            window.painted_quads().into_iter().any(|quad| {
                quad.bounds == at.scale(scale)
                    && quad.background.as_solid().is_some_and(|fill| fill.a > 0.2)
            })
        })
    };
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let usual = (height(vcx, id), pill(vcx).expect("its time"));
        style.write(&format!("base: {base}; message.media.time: on_hover;"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        assert_eq!(height(vcx, id), usual.0, "{base}: the row is as high");
        assert_eq!(pill(vcx), Some(usual.1), "{base}: still in the tree");
        assert!(!seen(vcx, usual.1), "{base}: out of sight");
        let picture = named(vcx, format!("photo-{id}")).expect("the photo");
        vcx.simulate_mouse_move(picture.center(), None, Default::default());
        frames(vcx);
        assert_eq!(pill(vcx), Some(usual.1), "{base}: hovered");
        assert!(seen(vcx, usual.1), "{base}: shown under the pointer");
        vcx.simulate_mouse_move(gpui_kit::point(px(1.), px(1.)), None, Default::default());
        frames(vcx);
        assert!(!seen(vcx, usual.1), "{base}: gone with the pointer");
        // And the keyboard: Tab reaches the picture.
        let found = (0..300).any(|_| {
            // A real `Tab`: the pointer had the last input.
            vcx.simulate_keystrokes("tab");
            frames(vcx);
            pill(vcx) == Some(usual.1) && seen(vcx, usual.1)
        });
        assert!(found, "{base}: shown with the keyboard's focus");
    }
}

/// `reply.sticker.place: beside` stands a sticker's reply next to it, where
/// the window has room, so the row is lower.
#[gpui_kit::test]
fn a_sticker_s_reply_stands_beside_it(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-sticker-reply");
    let style = Named::new("sticker-reply");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let id = 5700;
    let sticker = format!(
        r#"{{"@type":"messageSticker","sticker":{{"@type":"sticker","id":"1","set_id":"0","width":512,"height":512,"emoji":"👍","format":{{"@type":"stickerFormatWebp"}},"full_type":{{"@type":"stickerFullTypeRegular","premium_animation":null}},"thumbnail":null,"sticker":{}}},"is_premium":false}}{REPLY}"#,
        file(9700)
    );
    send(&app, vcx, id, false, &sticker);
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let above = height(vcx, id);
        assert!(
            named(vcx, format!("sticker-reply-{id}")).is_none(),
            "{base}"
        );
        style.write(&format!("base: {base}; reply.sticker.place: beside;"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let beside = named(vcx, format!("sticker-reply-{id}")).expect("beside");
        assert!(height(vcx, id) < above - 20., "{base}: {above}");
        let row = bounds(vcx, ("row", id));
        assert!(row.contains(&beside.center()), "{base}");
        assert!(
            beside.left() > row.left() + px(100.),
            "{base}: after the sticker"
        );
        frames(vcx);
    }
}

/// A file album's captions and time take the style as other bubbles do.
#[gpui_kit::test]
fn a_file_album_takes_the_time_and_code_styles(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-file-album");
    let style = Named::new("file-album");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let ids = [5800_u64, 5801];
    for id in ids {
        let content = format!(
            r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"a.zip","mime_type":"application/zip","document":{}}},"caption":{{"@type":"formattedText","text":"run it","entities":[{{"@type":"textEntity","offset":0,"length":3,"type":{{"@type":"textEntityTypeCode"}}}}]}}}},"media_album_id":"77""#,
            file(id + 4000)
        );
        send(&app, vcx, id, false, &content);
    }
    // The fills behind inline code in the album, and whether its time has a
    // color of the style's.
    let drawn = |vcx: &mut VisualTestContext| {
        let album = named(vcx, "file-album-77".into()).expect("one album");
        let fill = gpui_kit::Hsla::from(crate::ui::chat_theme::fill_muted());
        let fills = vcx.update(|window, _| {
            let album = album.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background.as_solid() == Some(fill)
                        && album.contains(&quad.bounds.center())
                })
                .count()
        });
        let inked = named(vcx, "message-footer-time-inked".into()).is_some();
        (fills, inked)
    };
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        let (fills, inked) = drawn(vcx);
        assert!(fills >= 2 && !inked, "{base}: {fills} {inked}");
        style.write(&format!(
            "base: {base}; message.code.fill: none; message.time.color: accent;"
        ));
        follow(&app, vcx, &style);
        to_the_end(&app, vcx);
        assert_eq!(drawn(vcx), (0, true), "{base}");
    }
}

/// A picture file's row has one download control: the disc on the picture.
/// Without the style, a file with a cover keeps its link beside the disc.
#[gpui_kit::test]
fn a_picture_file_s_row_has_one_download_control(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-one-download");
    let style = Named::new("one-download");
    let (app, mut vcx) = open(cx, 1100.);
    let vcx = &mut vcx;
    let sent = |id: u64, name: &str, mime: &str, here: bool| {
        let thumb = file(id + 50);
        let whole = match here {
            true => file(id).replace(
                r#""is_downloading_completed":false"#,
                r#""is_downloading_completed":true"#,
            ),
            false => file(id),
        };
        format!(
            r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"{name}","mime_type":"{mime}","thumbnail":{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":320,"height":240,"file":{thumb}}},"document":{whole}}},{}}}"#,
            caption("")
        )
    };
    let rows = [
        (5700, true, "ours.png", "image/png"),
        (5701, false, "theirs.png", "image/png"),
        (5702, true, "cover.pdf", "application/pdf"),
    ];
    for (id, ours, name, mime) in rows {
        send(&app, vcx, id, ours, &sent(id + 4000, name, mime, false));
    }
    for base in BASES {
        style.write(&format!("base: {base};"));
        follow(&app, vcx, &style);
        for width in [1100., 380.] {
            vcx.simulate_resize(size(px(width), px(1400.)));
            for density in [Density::Standard, Density::Compact] {
                style.write(&format!("base: {base};"));
                follow(&app, vcx, &style);
                set(&app, vcx, density, 14);
                to_the_end(&app, vcx);
                assert!(named(vcx, "doc-thumb-5702".into()).is_some(), "{base}");
                assert!(named(vcx, "doc-action-5702".into()).is_some(), "{base}");
                style.write(&format!("base: {base}; message.file.picture: row;"));
                follow(&app, vcx, &style);
                to_the_end(&app, vcx);
                for (id, ..) in rows {
                    let what = format!("{base} {width} {density:?} {id}");
                    let disc = named(vcx, format!("doc-thumb-{id}"));
                    assert!(disc.is_some(), "{what}: the disc's picture");
                    let link = named(vcx, format!("doc-action-{id}"));
                    assert!(link.is_none(), "{what}: a second control");
                }
            }
        }
    }
}
