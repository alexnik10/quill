//! Enter keys the message field does not get to act on itself.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::forum_rig_tests::*;
use crate::ui::topic_jump_tests::Forum;
use gpui_kit::TestAppContext;

/// With "Send with Enter", Ctrl/Cmd+Enter starts a new line
/// (lib_ui `InputField::ShouldSubmit` is false for it, and
/// `keyPressEventInner` drops the modifier and lets the field break the line).
#[gpui_kit::test]
fn ctrl_enter_breaks_the_line_when_enter_sends(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    chat(&mut forum, CLUB, false, "Club");
    status(&mut forum, CLUB, false, member());
    open(&mut forum, CLUB);
    typed(&mut forum, "one");
    keys(&mut forum, "secondary-enter");
    typed(&mut forum, "two");
    assert!(
        sent(&mut forum, "sendMessage").is_empty(),
        "nothing is sent"
    );
    assert_eq!(field(&mut forum), "one\ntwo");
}
