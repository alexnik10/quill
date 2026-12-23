//! UI tests of chips showing photos or counts, on the same demo.

use super::reaction_chip_tests::{bounds, only, open, settle};
use crate::ui::app::QuillApp;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::ChatId;
use quill::telegram::envelope::ChatKind;

const CHAT: ChatId = ChatId(11);
const COUNTS: i64 = 9_603;

/// Give the message under the counts these reactions, in TDLib's order.
fn react(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, reactions: &[(&str, i32, &[i64])]) {
    let reactions: Vec<String> = reactions
        .iter()
        .map(|(emoji, count, senders)| {
            let senders: Vec<String> = senders
                .iter()
                .map(|id| format!(r#"{{"@type":"messageSenderUser","user_id":{id}}}"#))
                .collect();
            format!(
                r#"{{"@type":"messageReaction","type":{{"@type":"reactionTypeEmoji","emoji":"{emoji}"}},"total_count":{count},"is_chosen":false,"recent_sender_ids":[{}]}}"#,
                senders.join(",")
            )
        })
        .collect();
    let json = format!(
        r#"{{"@type":"updateMessageInteractionInfo","chat_id":11,"message_id":{COUNTS},"interaction_info":{{"@type":"messageInteractionInfo","reactions":{{"@type":"messageReactions","reactions":[{}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}}}}}}"#,
        reactions.join(",")
    );
    app.update(vcx, |app, cx| {
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
        let update = quill::telegram::client::copy_and_parse(&json, &app.demo_ui.seq, &sink)
            .expect("parses");
        app.demo_session.as_mut().expect("demo").apply(update);
        cx.notify();
    });
    settle(app, vcx);
}

#[gpui_kit::test]
fn a_private_chat_shows_photos_however_many(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    only(&app, &mut vcx, &[COUNTS]);
    app.update(&mut vcx, |app, _| {
        let session = app.demo_session.as_mut().expect("demo");
        if let Some(chat) = session.chats.get_mut(&CHAT.0) {
            chat.kind = ChatKind::Private {
                user_id: quill::ids::UserId(11),
            };
        }
    });
    react(&app, &mut vcx, &[("👍", 2, &[])]);
    assert!(bounds(&mut vcx, "reaction-userpics-9603-0").is_some());
}

#[gpui_kit::test]
fn past_three_reactions_a_group_shows_counts(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    only(&app, &mut vcx, &[COUNTS]);
    react(&app, &mut vcx, &[("👍", 3, &[1, 2, 3]), ("🔥", 1, &[1])]);
    for name in ["reaction-userpics-9603-0", "reaction-userpics-9603-1"] {
        assert!(bounds(&mut vcx, name).is_none(), "{name}");
    }
    react(&app, &mut vcx, &[("👍", 2, &[1, 2]), ("🔥", 1, &[1])]);
    assert!(
        bounds(&mut vcx, "reaction-userpics-9603-1").is_some(),
        "three"
    );
}
