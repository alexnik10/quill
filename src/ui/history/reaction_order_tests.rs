//! UI tests of the chips' order, on the same demo.

use super::reaction_chip_tests::{bounds, only, open, settle};
use crate::ui::app::QuillApp;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use quill::ids::{ChatId, MessageId};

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
fn the_most_reacted_chip_leads(cx: &mut TestAppContext) {
    let (app, mut vcx) = open(cx);
    only(&app, &mut vcx, &[COUNTS]);
    react(&app, &mut vcx, &[("🔥", 1, &[]), ("👍", 12, &[])]);
    let first = bounds(&mut vcx, "reaction-chip-9603-0").expect("first");
    vcx.simulate_click(first.center(), Default::default());
    settle(&app, &mut vcx);
    let chose = |emoji: &str| {
        app.read_with(&vcx, |app, _| {
            app.session()
                .and_then(|s| s.loaded_message(CHAT, MessageId(COUNTS)))
                .is_some_and(|m| {
                    m.chosen_reaction(&quill::state::ReactionChoice::Emoji(emoji.into()))
                })
        })
    };
    assert!(chose("👍") && !chose("🔥"), "👍 is the first chip");
}
