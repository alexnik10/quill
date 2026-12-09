use super::*;
use crate::telegram::envelope::TextContent;

#[test]
fn a_post_shows_its_text_trimmed() {
    let text = MessageContent::Text(TextContent::plain("  Launch day  "));
    assert_eq!(card_text(&text), "Launch day");
}

#[test]
fn text_reposts_but_not_what_quill_cannot_show() {
    assert!(reposts(&MessageContent::Text(TextContent::plain("hi"))));
    assert!(!reposts(&MessageContent::Unsupported {
        type_name: String::new()
    }));
}
