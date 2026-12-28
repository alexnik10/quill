//! A link preview's site name, title and description take five lines
//! together, as Telegram Desktop's `linesMax`, and a selection still
//! copies what is cut. On the reaction chips demo.

use super::reaction_chip_tests::{bounds, frames, only, open, settle};
use crate::ui::app::QuillApp;
use crate::ui::paragraph_cache;
use crate::ui::selectable_text::selected_message_text;
use gpui_kit::base::TextSelection;
use gpui_kit::{
    Bounds, Entity, LongPressEvent, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    TouchPhase, VisualTestContext, point, px, size,
};
use quill::ids::{ChatId, FileId, MessageId};
use quill::telegram::envelope::{
    LinkPreview, LinkPreviewKind, MessageContent, PhotoContent, PhotoSizeView, TextContent,
};

const CHAT: ChatId = ChatId(11);
const ID: MessageId = MessageId(9_603);
const SITE: &str = "link-preview-text-9603-0";
const TITLE: &str = "link-preview-text-9603-1";
const BODY: &str = "link-preview-text-9603-2";

fn tags() -> String {
    let lines: Vec<String> = (1..=60).map(|i| format!("#tag{i}")).collect();
    lines.join("\n")
}

fn paragraph() -> String {
    "a long description of a video that goes on ".repeat(60)
}

fn preview(title: &str, description: &str, large: bool) -> MessageContent {
    let mut text = TextContent::plain("watch this");
    text.link_preview = Some(LinkPreview {
        url: "https://example.org/a".into(),
        display_url: "example.org/a".into(),
        site_name: "Example".into(),
        title: title.into(),
        description: description.into(),
        show_large_media: large,
        has_large_media: true,
        show_media_above_description: false,
        show_above_text: false,
        instant_view_version: 0,
        photo: Some(PhotoContent {
            has_stickers: false,
            caption: String::new(),
            caption_entities: Vec::new(),
            show_caption_above_media: false,
            sizes: vec![PhotoSizeView {
                type_name: "x".into(),
                width: 640,
                height: 640,
                file_id: FileId(1),
            }],
            is_secret: false,
            has_spoiler: false,
            minithumbnail: None,
        }),
        kind: LinkPreviewKind::Plain,
        view_button: None,
    });
    MessageContent::Text(text)
}

fn show(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, content: MessageContent) {
    only(app, vcx, &[ID.0]);
    app.update(vcx, |app, cx| {
        let message = app
            .demo_session
            .as_mut()
            .and_then(|session| session.histories.get_mut(&CHAT.0))
            .and_then(|history| history.messages.get_mut(&ID.0))
            .expect("the demo message");
        message.content = content;
        cx.notify();
    });
    settle(app, vcx);
}

/// The lines the title and the description are drawn on. The site name is
/// one line of the description's size; the title's lines are 14 to its 12.
fn lines(vcx: &mut VisualTestContext) -> (usize, usize) {
    let small = bounds(vcx, SITE).expect(SITE).size.height;
    let title = bounds(vcx, TITLE).expect(TITLE).size.height;
    let body = bounds(vcx, BODY).expect(BODY).size.height;
    (
        (title / (small * (14. / 12.))).round() as usize,
        (body / small).round() as usize,
    )
}

fn drag(vcx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) -> Option<String> {
    let none = Modifiers::none();
    vcx.simulate_mouse_move(from, None, none);
    vcx.simulate_mouse_down(from, MouseButton::Left, none);
    vcx.simulate_mouse_move(to, MouseButton::Left, none);
    vcx.simulate_mouse_up(to, MouseButton::Left, none);
    frames(vcx);
    vcx.update(selected_message_text).map(|(_, text)| text)
}

fn start_of(vcx: &mut VisualTestContext, name: &'static str) -> Point<Pixels> {
    let b = bounds(vcx, name).expect(name);
    point(b.left() + px(0.5), b.top() + px(4.))
}

#[gpui_kit::test]
fn a_cards_text_takes_five_lines(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    // Right-to-left text is wrapped by the bidirectional layout.
    let hebrew = "תיאור ארוך של סרטון שממשיך וממשיך ".repeat(60);
    for description in [tags(), paragraph(), hebrew] {
        for large in [true, false] {
            show(&app, &mut vcx, preview("A title", &description, large));
            assert_eq!(lines(&mut vcx), (1, 3), "large: {large}");
        }
    }
}

#[gpui_kit::test]
fn a_two_line_title_leaves_two_lines(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let title = "a title long enough to wrap onto more than one line ".repeat(4);
    for large in [true, false] {
        show(&app, &mut vcx, preview(&title, &tags(), large));
        assert_eq!(lines(&mut vcx), (2, 2), "large: {large}");
    }
}

#[gpui_kit::test]
fn a_short_description_is_not_cut(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    show(&app, &mut vcx, preview("A title", "one\ntwo", false));
    assert_eq!(lines(&mut vcx), (1, 2));
    let from = start_of(&mut vcx, BODY);
    let end = bounds(&mut vcx, BODY).expect(BODY);
    let to = point(end.right() + px(20.), end.bottom() - px(4.));
    assert_eq!(drag(&mut vcx, from, to).as_deref(), Some("one\ntwo"));
}

/// The description's box, and the height of one of its three lines.
fn three_lines(vcx: &mut VisualTestContext) -> (Bounds<Pixels>, Pixels) {
    let body = bounds(vcx, BODY).expect(BODY);
    (body, body.size.height / 3.)
}

#[gpui_kit::test]
fn a_selection_past_the_cut_copies_the_whole_description(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    for large in [true, false] {
        show(&app, &mut vcx, preview("A title", &tags(), large));
        let (body, line) = three_lines(&mut vcx);
        let whole = format!("watch this\nExample\nA title\n{}", tags());
        // Within what is shown: only that.
        let from = point(body.left() + px(0.5), body.top() + line / 2.);
        let to = point(body.right(), body.top() + line * 1.5);
        assert_eq!(drag(&mut vcx, from, to).as_deref(), Some("#tag1\n#tag2"));
        // Onto the ellipsis, and right of it: still only what is shown.
        let end = point(body.right() - px(0.5), body.bottom() - line / 2.);
        assert_eq!(
            drag(&mut vcx, from, end).as_deref(),
            Some("#tag1\n#tag2\n#tag3"),
            "large: {large}"
        );
        // Upwards from the ellipsis: the same.
        assert_eq!(
            drag(&mut vcx, end, from).as_deref(),
            Some("#tag1\n#tag2\n#tag3"),
            "upwards, large: {large}"
        );
        // From the message's text to below the description: all of it.
        let text = start_of(&mut vcx, "msg-par-9603-0-0");
        let below = point(body.right(), body.bottom() + px(6.));
        assert_eq!(drag(&mut vcx, text, below), Some(whole.clone()));
        // And upwards: from below it, all the rest; from its end, what is shown.
        assert_eq!(drag(&mut vcx, below, text), Some(whole), "large: {large}");
    }
}

#[gpui_kit::test]
fn a_drag_upwards_from_under_the_card_copies_the_whole_description(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let mut content = preview("A title", &tags(), false);
    if let MessageContent::Text(text) = &mut content
        && let Some(card) = &mut text.link_preview
    {
        card.show_above_text = true;
    }
    show(&app, &mut vcx, content);
    let (body, line) = three_lines(&mut vcx);
    let from = point(body.left() + px(0.5), body.top() + line / 2.);
    let text = bounds(&mut vcx, "msg-par-9603-0-0").expect("text");
    let end = point(text.right() - px(0.5), text.center().y);
    assert_eq!(
        drag(&mut vcx, end, from),
        Some(format!("{}\nwatch this", tags()))
    );
}

#[gpui_kit::test]
fn select_all_of_a_cut_description_copies_all_of_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    show(&app, &mut vcx, preview("A title", &tags(), true));
    let (body, line) = three_lines(&mut vcx);
    // A long press selects a word and brings up the touch selection.
    let at = point(body.left() + px(4.), body.top() + line / 2.);
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        vcx.simulate_event(LongPressEvent {
            position: at,
            start_position: at,
            phase,
        });
        frames(&mut vcx);
    }
    vcx.update(TextSelection::select_all);
    frames(&mut vcx);
    assert_eq!(
        vcx.update(selected_message_text).map(|(_, text)| text),
        Some(tags().trim().to_string())
    );
}

/// Trial layouts of a long right-to-left description stay out of the shared
/// paragraph cache, which keeps the messages' own.
#[gpui_kit::test]
fn a_cut_fills_the_paragraph_cache_with_nothing_but_what_is_drawn(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let hebrew = "תיאור ארוך של סרטון שממשיך וממשיך ".repeat(60);
    paragraph_cache::reset_in_tests();
    for width in [1000., 900., 640.] {
        vcx.simulate_resize(size(px(width), px(900.)));
        show(&app, &mut vcx, preview("A title", &hebrew, true));
    }
    assert_eq!(lines(&mut vcx), (1, 3));
    let held = paragraph_cache::held_in_tests(false);
    // The drawn prefix at each window width: one text a width at most.
    assert!(held.drawn + held.waiting <= 3, "{held:?}");
}

#[gpui_kit::test]
fn the_largest_font_in_a_narrow_window_stays_within_five_lines(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    app.update(&mut vcx, |app, cx| {
        app.set_appearance(cx, |a| a.font_size_px = quill::settings::FONT_SIZE_MAX);
    });
    vcx.simulate_resize(size(px(640.), px(900.)));
    let long = "a title long enough to wrap onto more than one line ".repeat(4);
    let hebrew = "תיאור ארוך של סרטון שממשיך וממשיך ".repeat(60);
    for title in ["A title", long.as_str()] {
        for description in [tags(), paragraph(), hebrew.clone()] {
            let mut content = preview(title, &description, true);
            if let MessageContent::Text(text) = &mut content
                && let Some(card) = &mut text.link_preview
            {
                card.view_button = Some("View channel");
            }
            show(&app, &mut vcx, content);
            let (title_lines, description_lines) = lines(&mut vcx);
            assert_eq!(1 + title_lines + description_lines, 5);
            for (text, drawn) in [
                (SITE, "drawn-link-preview-text-9603-0"),
                (TITLE, "drawn-link-preview-text-9603-1"),
                (BODY, "drawn-link-preview-text-9603-2"),
            ] {
                let kept = bounds(&mut vcx, text).expect(text).size.height;
                let drawn = bounds(&mut vcx, drawn).expect(drawn).size.height;
                assert_eq!(drawn, kept, "{text} wrapped again");
            }
        }
    }
}
