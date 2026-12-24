//! Selecting across a message's own text and what hangs under it: a link
//! preview card and a fact check. On the reaction chips demo.

use super::reaction_chip_tests::{bounds, frames, only, open, settle};
use crate::ui::app::QuillApp;
use crate::ui::selectable_text::selected_message_text;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use quill::ids::{ChatId, FileId, MessageId};
use quill::platform::os_launch_attempts;
use quill::telegram::envelope::{
    DocumentContent, FactCheck, LinkPreview, LinkPreviewKind, MessageContent, TextContent,
};

const CHAT: ChatId = ChatId(11);
const ID: MessageId = MessageId(9_603);

fn show(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, content: MessageContent, check: &str) {
    only(app, vcx, &[ID.0]);
    app.update(vcx, |app, cx| {
        let message = app
            .demo_session
            .as_mut()
            .and_then(|session| session.histories.get_mut(&CHAT.0))
            .and_then(|history| history.messages.get_mut(&ID.0))
            .expect("the demo message");
        message.content = content;
        message.extras.fact_check = (!check.is_empty()).then(|| FactCheck::plain(check, "US"));
        cx.notify();
    });
    settle(app, vcx);
}

/// A drag from `from` to `to`, then what a copy would take.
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

fn end_of(vcx: &mut VisualTestContext, name: &'static str) -> Point<Pixels> {
    let b = bounds(vcx, name).expect(name);
    point(b.right() - px(0.5), b.bottom() - px(4.))
}

fn preview(above: bool) -> MessageContent {
    let mut text = TextContent::plain("read this");
    text.link_preview = Some(LinkPreview {
        url: "https://example.org/a".into(),
        display_url: "example.org/a".into(),
        site_name: "Example".into(),
        title: "A title".into(),
        description: "Words about it".into(),
        show_large_media: false,
        has_large_media: false,
        show_media_above_description: false,
        show_above_text: above,
        instant_view_version: 0,
        photo: None,
        kind: LinkPreviewKind::Plain,
        view_button: None,
    });
    MessageContent::Text(text)
}

#[gpui_kit::test]
fn a_caption_and_its_fact_check_are_copied_together(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    let document = MessageContent::Document(DocumentContent {
        file_name: "a.pdf".into(),
        mime_type: "application/pdf".into(),
        caption: "the caption".into(),
        caption_entities: Vec::new(),
        file_id: FileId(1),
        thumbnail: None,
        minithumbnail: None,
        size: 1,
    });
    show(&app, &mut vcx, document, "checked");
    // Within the caption alone: the unselected fact check must not clear it.
    let from = start_of(&mut vcx, "msg-par-9603-1-0");
    let to = end_of(&mut vcx, "msg-par-9603-1-0");
    assert_eq!(drag(&mut vcx, from, to).as_deref(), Some("the caption"));
    let to = end_of(&mut vcx, "fact-check-text-9603");
    assert_eq!(
        drag(&mut vcx, from, to).as_deref(),
        Some("the caption\nchecked")
    );
}

#[gpui_kit::test]
fn a_link_preview_card_is_selected_with_the_text_in_reading_order(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    show(&app, &mut vcx, preview(false), "");
    let title = start_of(&mut vcx, "link-preview-text-9603-1");
    let end = end_of(&mut vcx, "link-preview-text-9603-2");
    assert_eq!(
        drag(&mut vcx, title, end).as_deref(),
        Some("A title\nWords about it")
    );
    let text = start_of(&mut vcx, "msg-par-9603-0-0");
    let copied = drag(&mut vcx, text, end);
    assert_eq!(
        copied.as_deref(),
        Some("read this\nExample\nA title\nWords about it")
    );

    show(&app, &mut vcx, preview(true), "");
    let site = start_of(&mut vcx, "link-preview-text-9603-0");
    let end = end_of(&mut vcx, "msg-par-9603-0-0");
    assert_eq!(
        drag(&mut vcx, site, end).as_deref(),
        Some("Example\nA title\nWords about it\nread this")
    );
}

#[gpui_kit::test]
fn a_click_on_a_card_opens_its_link_and_a_drag_does_not(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    show(&app, &mut vcx, preview(false), "");
    let before = os_launch_attempts();
    let from = start_of(&mut vcx, "link-preview-text-9603-2");
    let to = end_of(&mut vcx, "link-preview-text-9603-2");
    assert_eq!(drag(&mut vcx, from, to).as_deref(), Some("Words about it"));
    assert_eq!(os_launch_attempts(), before, "a drag opened the link");
    vcx.simulate_click(from, Modifiers::none());
    frames(&mut vcx);
    assert_eq!(os_launch_attempts(), before + 1, "a click did not");
}

const SAME: &str = "Rust is out";

/// The message and its card's title read the same.
fn same_words(above: bool) -> MessageContent {
    let mut content = preview(above);
    if let MessageContent::Text(text) = &mut content {
        text.text = SAME.into();
        if let Some(card) = &mut text.link_preview {
            card.title = SAME.into();
        }
    }
    content
}

/// Selects all of `name`, opens the menu there and picks Reply: what the
/// menu would copy, and what the reply quotes.
fn reply_over(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    name: &'static str,
) -> (Option<String>, Option<String>) {
    let from = start_of(vcx, name);
    let to = end_of(vcx, name);
    assert_eq!(drag(vcx, from, to).as_deref(), Some(SAME), "{name}");
    let at = bounds(vcx, name).expect(name).center();
    vcx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    vcx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    settle(app, vcx);
    let copies = app.read_with(vcx, |app, _| app.message_ui.menu.selection_text());
    vcx.update(|window, cx| window.click("menu-reply", cx));
    settle(app, vcx);
    let quote = app.read_with(vcx, |app, _| {
        let reply = app.chat_ui.reply().expect("replying");
        reply.quote.as_ref().map(|quote| quote.text.clone())
    });
    (copies, quote)
}

fn quote_over(content: MessageContent, check: &str, name: &'static str, cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    show(&app, &mut vcx, content, check);
    let (copies, quote) = reply_over(&app, &mut vcx, name);
    assert_eq!(copies.as_deref(), Some(SAME), "Copy Selected Text stays");
    assert_eq!(quote, None, "quoted the message's line for {name}");
}

#[gpui_kit::test]
fn reply_over_a_card_below_quotes_nothing(cx: &mut TestAppContext) {
    quote_over(same_words(false), "", "link-preview-text-9603-1", cx);
}

#[gpui_kit::test]
fn reply_over_a_card_above_quotes_nothing(cx: &mut TestAppContext) {
    quote_over(same_words(true), "", "link-preview-text-9603-1", cx);
}

#[gpui_kit::test]
fn reply_over_a_fact_check_quotes_nothing(cx: &mut TestAppContext) {
    let text = MessageContent::Text(TextContent::plain(SAME));
    quote_over(text, SAME, "fact-check-text-9603", cx);
}

#[gpui_kit::test]
fn reply_over_the_messages_own_text_quotes_it(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    show(&app, &mut vcx, same_words(false), "");
    let (_, quote) = reply_over(&app, &mut vcx, "msg-par-9603-0-0");
    assert_eq!(quote.as_deref(), Some(SAME));
}
