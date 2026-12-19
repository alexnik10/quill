//! A chat granted for reading only is open: the chat list still takes an
//! agent's clicks (the way out of it), while nothing goes into the chat.
use super::tests::{
    click, drive, grant, message_box, new_app, read_tree, refused, settle, turn_on,
};
use crate::ui::agent_state::TEST_LOCK;
use gpui_kit::TestAppContext;
use quill::agent::activity;
use quill::agent::grants::Scope;
use quill::agent::ui_driver::bridge::{Target, UiReply};
use quill::agent::ui_driver::redact::chat_of_tag;

#[gpui_kit::test]
fn the_chat_list_takes_clicks_while_a_read_only_chat_is_open(cx: &mut TestAppContext) {
    let _guard = quill::locks::lock_or_recover(&TEST_LOCK);
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    turn_on();
    // The demo opens chat 11.
    grant(11, Scope::Read);
    grant(13, Scope::ReadWrite);
    let _presence = activity::connect("Test agent");
    settle(vcx);
    let tree = read_tree(&app, vcx);

    // Inside the open chat: refused, with the way out named.
    let reply = drive(&app, vcx, click(Target::Node(message_box(&tree))));
    assert!(refused(&reply, "reading only"), "{reply:?}");

    // The chat list's row for chat 13 opens it.
    let row = tree
        .nodes
        .iter()
        .find(|n| n.role == "ListBoxOption" && n.tag.as_deref().and_then(chat_of_tag) == Some(13))
        .map(|n| n.id.clone())
        .unwrap_or_else(|| panic!("chat 13's row"));
    let reply = drive(&app, vcx, click(Target::Node(row)));
    assert!(
        matches!(&reply, Ok(UiReply::Done { refusals, .. }) if refusals.is_empty()),
        "{reply:?}"
    );
    assert_eq!(
        vcx.update(|_, cx| app.read(cx).open_chat_id().map(|c| c.0)),
        Some(13)
    );
}
