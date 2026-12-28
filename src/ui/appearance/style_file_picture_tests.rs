//! What a style file moves around pictures: their time, their reactions, an
//! album in its bubble and in the chat list, the pinned message's picture and
//! the chat's own in a narrow window. On both bases, 380 wide and in Compact.

use super::message_tests::{open, send, set};
use super::tests::{Named, bounds, chat_row, follow, frames};
use super::time_and_gradient_tests::{part_of_bubble, to_the_end};
use crate::ui::app::QuillApp;
use crate::ui::appearance::own_appearance_prefs;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, px,
    size,
};
use quill::density::Density;

const BASES: [&str; 2] = ["classic", "floating"];
const HEBREW: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5dc}\u{5db}\u{5d5}\u{5dc}\u{5dd}";
const REACTIONS: &str = r#","interaction_info":{"@type":"messageInteractionInfo","view_count":0,"forward_count":0,"reactions":{"@type":"messageReactions","reactions":[{"@type":"messageReaction","type":{"@type":"reactionTypeEmoji","emoji":"👍"},"total_count":3,"is_chosen":false,"recent_sender_ids":[]},{"@type":"messageReaction","type":{"@type":"reactionTypeEmoji","emoji":"🔥"},"total_count":12,"is_chosen":true,"recent_sender_ids":[]}],"are_tags":false,"can_get_added_reactions":false}}"#;

fn file(id: u64) -> String {
    format!(
        r#"{{"@type":"file","id":{id},"size":10,"expected_size":10,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"x","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":10}}}}"#
    )
}

fn photo(id: u64, (w, h): (i32, i32), caption: &str, more: &str) -> String {
    let mini = crate::ui::demo::DEMO_MINITHUMB;
    format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":{{"@type":"minithumbnail","width":40,"height":30,"data":"{mini}"}},"sizes":[{{"@type":"photoSize","type":"m","photo":{},"width":{w},"height":{h},"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"{caption}","entities":[]}},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}{more}"#,
        file(id)
    )
}

fn named(vcx: &mut VisualTestContext, name: String) -> Option<Bounds<Pixels>> {
    vcx.debug_bounds(name.leak())
}

fn wide(vcx: &mut VisualTestContext, width: f32) {
    vcx.simulate_resize(size(px(width), px(900.)));
    frames(vcx);
}

/// One column with the chat on screen.
fn narrow(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    wide(vcx, 380.);
    to_the_end(app, vcx);
}

#[gpui_kit::test]
fn the_time_of_a_picture_stands_beside_it(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-beside");
    let file = Named::new("beside");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let mut id = 2000;
    for base in BASES {
        for narrow_window in [false, true] {
            for density in [Density::Standard, Density::Compact] {
                wide(vcx, 1100.);
                set(&app, vcx, density, 14);
                for ours in [false, true] {
                    id += 1;
                    send(&app, vcx, id, ours, &photo(id, (400, 300), "", ""));
                    file.write(&format!("base: {base};"));
                    follow(&app, vcx, &file);
                    if narrow_window {
                        narrow(&app, vcx);
                    }
                    to_the_end(&app, vcx);
                    let what = format!("{base} {narrow_window} {density:?} {ours}");
                    let picture = named(vcx, format!("photo-{id}")).expect("a photo");
                    let time = named(vcx, "media-time".into()).expect("its time");
                    assert!(picture.contains(&time.center()), "on it: {what}");

                    file.write(&format!("base: {base}; message.media.time: beside;"));
                    follow(&app, vcx, &file);
                    to_the_end(&app, vcx);
                    let picture = named(vcx, format!("photo-{id}")).expect("a photo");
                    let time = named(vcx, "media-time".into()).expect("its time");
                    let row = bounds(vcx, ("row", id));
                    match ours {
                        true => assert!(time.right() < picture.left(), "{what}"),
                        false => assert!(time.left() > picture.right(), "{what}"),
                    }
                    assert_eq!(time.bottom(), picture.bottom(), "{what}");
                    assert!(row.left() <= time.left().min(picture.left()), "{what}");
                    assert!(row.right() >= time.right().max(picture.right()), "{what}");
                    assert!(picture.size.width >= px(120.), "{what}");
                    // The row is as wide as what is in it.
                    let both = picture.size.width + time.size.width;
                    let drawn = part_of_bubble(vcx, id).size.width;
                    assert!(
                        (drawn - both - px(6.)).abs() < px(1.5),
                        "{what} {drawn:?} {both:?}"
                    );
                }
            }
        }
    }
}

#[gpui_kit::test]
fn reactions_stand_on_a_picture_that_has_room(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-on-picture");
    let file = Named::new("on-picture");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let posts = [
        (3001, (400, 300), "", true),
        (3002, (400, 300), "A caption under it", true),
        (3003, (400, 300), HEBREW, true),
        (3004, (90, 60), "", false),
    ];
    for (id, frame, caption, _) in posts {
        send(&app, vcx, id, false, &photo(id, frame, caption, REACTIONS));
    }
    for base in BASES {
        for width in [1100., 380.] {
            wide(vcx, 1100.);
            for (id, _, _, room) in posts {
                for on in [false, true] {
                    let place = if on { "on_picture" } else { "under" };
                    file.write(&format!("base: {base}; message.media.reactions: {place};"));
                    follow(&app, vcx, &file);
                    if width < 600. {
                        narrow(&app, vcx);
                    }
                    app.update(vcx, |app, cx| {
                        let rows = &app.history.rows;
                        let at = rows.iter().position(|row| {
                            row.message(quill::ids::MessageId(id as i64)).is_some()
                        });
                        let at = at.expect("a row");
                        app.history.scroller.update(cx, |state, cx| {
                            state.scroll_to_item(at, cx);
                        });
                    });
                    frames(vcx);
                    let what = format!("{base} {width} {id} {place}");
                    let picture = named(vcx, format!("photo-{id}")).expect("a photo");
                    let chips = named(vcx, format!("reaction-chips-{id}")).expect("reactions");
                    match on && room {
                        true => {
                            assert!(chips.top() > picture.top(), "{what}");
                            assert!(chips.bottom() < picture.bottom(), "{what}");
                            assert!(chips.right() < picture.right(), "{what}");
                        }
                        false => assert!(chips.top() >= picture.bottom(), "{what}"),
                    }
                }
            }
        }
    }
}

/// The wheel over `at`, and how far the reactions of `id` went.
fn wheel(vcx: &mut VisualTestContext, at: Point<Pixels>, by: f32, id: u64) -> Pixels {
    let chips = |vcx: &mut VisualTestContext| {
        named(vcx, format!("reaction-chips-{id}")).expect("the reactions")
    };
    let before = chips(vcx).top();
    vcx.simulate_event(gpui_kit::ScrollEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
        ..Default::default()
    });
    frames(vcx);
    chips(vcx).top() - before
}

/// On a picture the reactions take what is meant for them, and no more: the
/// wheel goes to the history, and between two of them is the message.
#[gpui_kit::test]
fn reactions_on_a_picture_take_only_their_own_clicks(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-chip-clicks");
    let file = Named::new("chip-clicks");
    let (app, mut vcx) = open(cx, 700.);
    let vcx = &mut vcx;
    let id = 3101;
    send(&app, vcx, id, false, &photo(id, (400, 300), "", REACTIONS));
    // Below it, so that its reactions stay in view as the history scrolls.
    for below in 3102..3104 {
        send(&app, vcx, below, true, &photo(below, (90, 60), "", ""));
    }
    let message = quill::ids::MessageId(id as i64);
    for base in BASES {
        file.write(&format!(
            "base: {base}; message.media.reactions: on_picture;"
        ));
        follow(&app, vcx, &file);
        to_the_end(&app, vcx);
        let chip = |vcx: &mut VisualTestContext, index: usize| {
            named(vcx, format!("reaction-chip-{id}-{index}")).expect("a reaction")
        };
        let gap = |vcx: &mut VisualTestContext| {
            let (first, second) = (chip(vcx, 0), chip(vcx, 1));
            let between = (first.right() + second.left()) / 2.;
            assert!(first.right() < between && between < second.left(), "{base}");
            gpui_kit::point(between, first.center().y)
        };

        for by in [40., -40.] {
            let at = chip(vcx, 0).center();
            assert_eq!(wheel(vcx, at, by, id), px(by), "over a chip, {base}");
            let at = gap(vcx);
            assert_eq!(wheel(vcx, at, by, id), px(by), "over a gap, {base}");
        }

        // The message under the gap has its hover and its menu.
        let at = gap(vcx);
        vcx.simulate_mouse_move(at, None, Modifiers::default());
        frames(vcx);
        let buttons = format!("message-actions-{id}");
        let hovered = vcx.update(|window, _| window.try_find(buttons.clone()).is_some());
        assert!(hovered, "the message under the pointer, {base}");
        vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        frames(vcx);
        app.update(vcx, |app, cx| {
            assert!(app.message_ui.menu.is_open(), "its menu, {base}");
            app.close_message_menu();
            cx.notify();
        });
        frames(vcx);

        // A chip changes its reaction and leaves the picture alone.
        let chosen = |vcx: &VisualTestContext| {
            app.read_with(vcx, |app, _| {
                let session = app.session().expect("a session");
                let messages = &session.histories.get(&11).expect("the chat").messages;
                let message = messages.get(&message.0).expect("the photo");
                let chips = message.reaction_chips();
                chips.iter().map(|chip| chip.is_chosen).collect::<Vec<_>>()
            })
        };
        let before = chosen(vcx);
        let at = chip(vcx, 0).center();
        vcx.simulate_click(at, Modifiers::default());
        frames(vcx);
        let after = chosen(vcx);
        // The row has them by count: its first is the message's second.
        assert_ne!(after.get(1), before.get(1), "the reaction clicked, {base}");
        assert_eq!(after.first(), before.first(), "not the other, {base}");
        app.read_with(vcx, |app, _| {
            assert!(
                !app.viewer.state.is_open(),
                "the picture stays shut, {base}"
            );
        });
    }
}

const ALBUM: &str = r#","media_album_id":"9300""#;

#[gpui_kit::test]
fn an_album_under_a_reply_reaches_the_bubble_s_edge(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-edge");
    let file = Named::new("album-edge");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let reply = r#","reply_to":{"@type":"messageReplyToMessage","chat_id":11,"message_id":101,"checklist_task_id":0,"poll_option_id":""}"#;
    for (at, id) in [4001, 4002, 4003].into_iter().enumerate() {
        let caption = if at == 0 { "A caption" } else { "" };
        let more = format!("{ALBUM}{reply}");
        send(&app, vcx, id, true, &photo(id, (400, 300), caption, &more));
    }
    for base in BASES {
        for width in [1100., 380.] {
            wide(vcx, 1100.);
            let mut inside = |edge: &str| {
                file.write(&format!("base: {base}; message.album.edge: {edge};"));
                follow(&app, vcx, &file);
                if width < 600. {
                    narrow(&app, vcx);
                }
                to_the_end(&app, vcx);
                let mosaic = named(vcx, "album-mosaic-9300".into()).expect("the album");
                let header = named(vcx, "row-headers-4001".into()).expect("the reply");
                assert!(header.bottom() <= mosaic.top(), "{base} {width} {edge}");
                (mosaic, header)
            };
            let (padded, _) = inside("padded");
            let (whole, header) = inside("to_edge");
            assert!(whole.size.width >= padded.size.width, "{base} {width}");
            // The reply keeps its distance from the bubble's edge.
            assert!(header.left() - whole.left() >= px(6.), "{base} {width}");
        }
    }
}

/// `chat`'s last messages: an album whose first picture has the caption.
fn album_in_the_list(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, caption: &str) {
    app.update(vcx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            app.demo_ui.sink.clone();
        let session = app.demo_session.as_mut().expect("a session");
        for (at, id) in [5001_u64, 5002, 5003, 5004].into_iter().enumerate() {
            let caption = if at == 0 { caption } else { "" };
            let content = photo(id, (400, 300), caption, ALBUM);
            let message = format!(
                r#"{{"id":{id},"chat_id":12,"is_outgoing":false,"date":1790700000,"content":{content}}}"#
            );
            for json in [
                format!(r#"{{"@type":"updateNewMessage","message":{message}}}"#),
                format!(
                    r#"{{"@type":"updateChatLastMessage","chat_id":12,"last_message":{message},"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"5000","is_pinned":false,"source":null}}]}}"#
                ),
            ] {
                let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
                let update = quill::telegram::client::copy_and_parse(&json, &seq, &sink);
                session.apply(update.expect("the update is read"));
            }
        }
        cx.notify();
    });
    frames(vcx);
}

#[gpui_kit::test]
fn a_row_shows_three_pictures_of_an_album_and_its_caption(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-album");
    let file = Named::new("album-row");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    for caption in [
        "Four from the lake, with a caption far too long for a row",
        HEBREW,
        "",
    ] {
        album_in_the_list(&app, vcx, caption);
        for base in BASES {
            for density in [Density::Standard, Density::Compact] {
                set(&app, vcx, density, 14);
                file.write(&format!("base: {base};"));
                follow(&app, vcx, &file);
                let before = bounds(vcx, chat_row(12));
                let album = |vcx: &mut VisualTestContext| {
                    vcx.update(|window, _| {
                        window
                            .try_find(("preview-album", 12_u64))
                            .map(|album| album.bounds())
                    })
                };
                assert_eq!(album(vcx), None);
                file.write(&format!("base: {base}; chat_row.album: three;"));
                follow(&app, vcx, &file);
                let row = bounds(vcx, chat_row(12));
                assert_eq!(row, before, "the row keeps its size");
                let pictures = album(vcx).expect("the album's pictures");
                let side = pictures.size.height;
                assert_eq!(pictures.size.width, side * 3. + px(4.));
                let text = bounds(vcx, ("row-preview", 12_u64));
                assert!(pictures.right() < text.left() && text.right() <= row.right());
                assert!(row.contains(&pictures.origin));
                // A screen reader hears the caption the row shows.
                let spoken = vcx.update(|window, cx| {
                    window.set_a11y_forced(true);
                    window.draw(cx).clear(cx);
                    format!("{:?}", window.a11y_tree_snapshot().expect("a tree"))
                });
                let photo = quill::lang::tr(quill::lang::keys::IN_DLG_PHOTO);
                let heard = match caption {
                    "" => format!("{photo}, "),
                    caption => format!("{photo}, {caption}"),
                };
                assert!(spoken.contains(&heard), "{base} {density:?}: {heard}");
            }
        }
        app.read_with(vcx, |app, _| {
            let session = app.session().expect("a session");
            let chat = session.chats.get(&12).expect("the chat");
            let album = session.last_album(chat).expect("an album");
            assert_eq!(album.pictures.len(), 3);
            assert_eq!(
                album.caption.map(|(text, _)| text).unwrap_or_default(),
                caption
            );
        });
    }
}

#[gpui_kit::test]
fn the_pinned_bar_shows_the_message_s_picture(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-pinned-picture");
    let file = Named::new("pinned-picture");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    let more = r#","is_pinned":true"#;
    let long = "A pinned picture whose caption goes on and on, further than any bar is wide";
    send(&app, vcx, 6001, false, &photo(6001, (400, 300), long, more));
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("a session");
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let pinned =
            r#"{"@type":"updateMessageIsPinned","chat_id":11,"message_id":6001,"is_pinned":true}"#;
        let seq = std::sync::atomic::AtomicU64::new(session.last_seq);
        let update = quill::telegram::client::copy_and_parse(pinned, &seq, &sink);
        session.apply(update.expect("the update is read"));
        cx.notify();
    });
    for base in BASES {
        for density in [Density::Standard, Density::Compact] {
            for width in [1100., 380.] {
                wide(vcx, 1100.);
                set(&app, vcx, density, 14);
                file.write(&format!("base: {base};"));
                follow(&app, vcx, &file);
                if width < 600. {
                    narrow(&app, vcx);
                }
                let before = bounds(vcx, "pinned-message-bar");
                assert!(named(vcx, "pinned-message-picture".into()).is_none());
                file.write(&format!(
                    "base: {base}; pinned_bar.picture: shown; pinned_bar.preview.color: muted;"
                ));
                follow(&app, vcx, &file);
                let bar = bounds(vcx, "pinned-message-bar");
                assert_eq!(bar, before, "{base} {density:?} {width}");
                let picture = named(vcx, "pinned-message-picture".into()).expect("a picture");
                assert!(bar.top() <= picture.top() && picture.bottom() <= bar.bottom());
                assert_eq!(picture.size.width, picture.size.height);
            }
        }
    }
}

#[gpui_kit::test]
fn a_narrow_window_has_the_chat_s_picture_in_its_header(cx: &mut TestAppContext) {
    let _prefs = own_appearance_prefs("quill-style-prefs-header-photo");
    let file = Named::new("header-photo");
    let (app, mut vcx) = open(cx, 900.);
    let vcx = &mut vcx;
    app.update(vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("a session");
        let chat = session.chats.get_mut(&11).expect("the chat");
        chat.title = "A chat with a name that no narrow window has room for".into();
        cx.notify();
    });
    for base in BASES {
        for density in [Density::Standard, Density::Compact] {
            wide(vcx, 1100.);
            set(&app, vcx, density, 14);
            file.write(&format!("base: {base}; header.narrow_photo: shown;"));
            follow(&app, vcx, &file);
            assert!(
                named(vcx, "header-photo".into()).is_none(),
                "the list has it"
            );
            narrow(&app, vcx);
            let photo = named(vcx, "header-photo".into()).expect("the picture");
            let header = named(vcx, "conversation-header".into()).expect("the header");
            assert_eq!(photo.size, size(px(32.), px(32.)));
            assert!(header.top() < photo.top() && photo.bottom() < header.bottom());
            let identity = bounds(vcx, "conversation-identity");
            assert!(identity.contains(&photo.center()), "it opens the info too");
            let search = bounds(vcx, "chat-find");
            assert!(identity.right() <= search.left(), "the title gives way");

            file.write(&format!("base: {base};"));
            follow(&app, vcx, &file);
            assert!(named(vcx, "header-photo".into()).is_none());
            let without = named(vcx, "conversation-header".into()).expect("the header");
            assert_eq!(header.size, without.size, "{base} {density:?}");
        }
    }
}
