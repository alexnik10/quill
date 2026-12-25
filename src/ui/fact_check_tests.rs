//! A fact check keeps its formatting through an edit, and a refused save is
//! said.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use super::task_rig_tests::*;
use gpui_kit::TestAppContext;
use quill::ids::MessageId;
use serde_json::json;

#[gpui_kit::test]
fn an_edited_fact_check_keeps_its_formatting_and_says_a_refusal(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(CHANNEL);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        let markup = quill::composer::entities_to_markup(
            "read the source",
            &[quill::text::TextEntity {
                utf8_start: 0,
                utf8_end: 4,
                kind: quill::text::TextEntityKind::Bold,
            }],
        );
        app.open_fact_check(CHANNEL, MessageId(1_048_576), markup, window, cx);
        if let Some(dialog) = app.message_ui.fact_check_dialog.as_ref() {
            dialog.input.clone().update(cx, |input, cx| {
                let edited = format!("{} now", input.value());
                input.set_value(edited, window, cx);
            });
        }
        app.submit_fact_check(cx);
    });
    frames(&mut rig.vcx);
    let sent = rig.sent("setMessageFactCheck");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["text"]["text"], "read the source now");
    assert_eq!(
        sent[0]["text"]["entities"][0]["type"]["@type"],
        "textEntityTypeBold"
    );
    rig.answer(
        "setMessageFactCheck",
        json!({"@type": "error", "code": 400, "message": "CHAT_ADMIN_REQUIRED"}),
    );
    let noted = rig
        .app
        .read_with(&rig.vcx, |app, _| app.connection.status_note().to_string());
    assert!(noted.contains("Couldn't save the fact check"), "{noted}");
}

/// The limit counts what is read: link addresses do not, and nothing is cut.
#[gpui_kit::test]
fn the_fact_check_limit_is_on_the_text_not_the_markup(cx: &mut TestAppContext) {
    let mut rig = Live::new(cx);
    rig.open(CHANNEL);
    let link = format!("[word](https://example.com/{})", "a".repeat(80));
    // 5 links of 4 shown characters each, then filler up to `total`.
    let markup = |total: usize| format!("{}{}", link.repeat(5), "x".repeat(total - 20));
    let submit = |rig: &mut Live, text: String| {
        rig.app.update_in(&mut rig.vcx, |app, window, cx| {
            app.open_fact_check(CHANNEL, MessageId(1_048_576), String::new(), window, cx);
            if let Some(dialog) = app.message_ui.fact_check_dialog.as_ref() {
                dialog
                    .input
                    .clone()
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            }
            app.submit_fact_check(cx);
        });
        frames(&mut rig.vcx);
        rig.app.read_with(&rig.vcx, |app, _| {
            app.message_ui.fact_check_dialog.is_some()
        })
    };
    assert!(!submit(&mut rig, markup(1000)), "saved");
    let sent = rig.sent("setMessageFactCheck");
    assert_eq!(sent.len(), 1);
    let shown = sent[0]["text"]["text"].as_str().expect("text");
    assert_eq!(shown.chars().count(), 1000);
    assert_eq!(
        sent[0]["text"]["entities"].as_array().map(Vec::len),
        Some(5)
    );
    assert!(submit(&mut rig, markup(1025)), "refused, the box stays");
    assert_eq!(rig.sent("setMessageFactCheck").len(), 1);
}
