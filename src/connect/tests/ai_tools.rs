//! Connect-driver tests: rich-text composer AI tools (`fixTextWithAi`,
//! `composeTextWithAi`, `composeRichMessageWithAi`,
//! `createRichMessageWithAi`, `fixRichMessageWithAi`).
use super::super::*;
use super::*;
use crate::diagnostics::DiagnosticSink;
use crate::diagnostics::MemorySink;
use crate::ids::{AccountKey, ChatId};
use crate::platform::MemorySecretStore;
use crate::rich::RichBlock;
use crate::state::Session;
use crate::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

type AiHarness = (
    std::path::PathBuf,
    ConnectDriver<Arc<RecordingSender>>,
    Arc<RecordingSender>,
    Arc<MemorySink>,
    Arc<dyn DiagnosticSink>,
    AtomicU64,
);

fn ai_harness() -> AiHarness {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);
    (dir, driver, recorder, sink, dyn_sink, seq)
}

#[test]
fn two_ai_answers_in_one_batch_both_wait_for_their_drain() {
    let (dir, mut driver, _recorder, _sink, dyn_sink, seq) = ai_harness();
    for (chat, text) in [(7, "first"), (7, "second")] {
        let extra = driver.fix_text_with_ai(ChatId(chat), "teh").expect("fix");
        let json = format!(
            r#"{{"@type":"fixedText","text":{{"@type":"formattedText","text":"{text}","entities":[]}},"diff_text":{{"@type":"diffText","text":"","entities":[]}},"@extra":"{id}"}}"#,
            id = extra.0,
        );
        driver
            .ingest(copy_and_parse(&json, &seq, &dyn_sink).expect("parse"))
            .expect("ingest");
    }
    let texts: Vec<&str> = driver
        .session
        .messages
        .ai_answers
        .iter()
        .filter_map(|answer| match &answer.result {
            crate::state::AiResult::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["first", "second"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fix_text_with_ai_applies_fixed_text() {
    let (dir, mut driver, recorder, _sink, dyn_sink, seq) = ai_harness();
    let extra = driver
        .fix_text_with_ai(ChatId(7), "teh draft")
        .expect("fix request");
    let v = sent_request(&recorder, "fixTextWithAi");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["text"]["@type"], "formattedText");
    assert_eq!(v["text"]["text"], "teh draft");

    let json = format!(
        r#"{{"@type":"fixedText","text":{{"@type":"formattedText","text":"the draft","entities":[]}},"diff_text":{{"@type":"diffText","text":"teh → the","entities":[]}},"@extra":"{id}"}}"#,
        id = extra.0,
    );
    let owned = copy_and_parse(&json, &seq, &dyn_sink).expect("parse fixedText");
    driver.ingest(owned).expect("ingest fixedText");
    assert_eq!(
        driver.session.messages.ai_answers,
        vec![crate::state::AiAnswer {
            request: extra,
            window: None,
            chat: ChatId(7),
            result: crate::state::AiResult::Text("the draft".to_string()),
        }]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn create_rich_message_with_ai_round_trips_blocks() {
    let (dir, mut driver, recorder, _sink, dyn_sink, seq) = ai_harness();
    let extra = driver
        .create_rich_message_with_ai(ChatId(7), "haiku about rain")
        .expect("create request");
    let v = sent_request(&recorder, "createRichMessageWithAi");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["prompt"], "haiku about rain");
    assert_eq!(v["language_code"], "en");
    assert_eq!(v["add_emojis"], false);

    let json = format!(
        r#"{{"@type":"richMessage","is_full":true,"is_rtl":false,"blocks":[{{"@type":"pageBlockParagraph","text":{{"@type":"richTextPlain","text":"rain falls"}}}},{{"@type":"pageBlockDivider"}}],"@extra":"{id}"}}"#,
        id = extra.0,
    );
    let owned = copy_and_parse(&json, &seq, &dyn_sink).expect("parse richMessage");
    driver.ingest(owned).expect("ingest richMessage");
    let answer = driver
        .session
        .messages
        .ai_answers
        .pop()
        .expect("blocks stored");
    assert_eq!(answer.request, extra);
    let crate::state::AiResult::Blocks(rich, note) = answer.result else {
        panic!("a rich answer");
    };
    assert_eq!(answer.chat, ChatId(7));
    assert_eq!(note, "AI created the draft");
    assert!(rich.is_full);
    assert!(matches!(
        rich.blocks.as_slice(),
        [RichBlock::Paragraph { text, .. }, RichBlock::Divider] if text == "rain falls"
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn create_rich_message_with_ai_sends_user_language_code() {
    let (dir, mut driver, recorder, _sink, _dyn_sink, _seq) = ai_harness();
    driver.session.settings.language_prefs.system_language_code = "es".to_string();
    driver
        .create_rich_message_with_ai(ChatId(7), "haiku about rain")
        .expect("create request");
    let v = sent_request(&recorder, "createRichMessageWithAi");
    assert_eq!(v["language_code"], "es");
    let _ = std::fs::remove_dir_all(&dir);
}

fn ingest_rich_paragraph(
    driver: &mut ConnectDriver<Arc<RecordingSender>>,
    dyn_sink: &Arc<dyn DiagnosticSink>,
    seq: &AtomicU64,
    extra: crate::ids::RequestId,
) {
    let json = format!(
        r#"{{"@type":"richMessage","is_full":true,"is_rtl":false,"blocks":[{{"@type":"pageBlockParagraph","text":{{"@type":"richTextPlain","text":"rain falls"}}}}],"@extra":"{id}"}}"#,
        id = extra.0,
    );
    let owned = copy_and_parse(&json, seq, dyn_sink).expect("parse richMessage");
    driver.ingest(owned).expect("ingest richMessage");
}

#[test]
fn rich_ai_draft_notes_match_the_method() {
    let (dir, mut driver, _recorder, _sink, dyn_sink, seq) = ai_harness();
    let fixed = driver
        .fix_rich_message_with_ai(ChatId(7), &[RichBlock::Divider])
        .expect("fix rich request");
    ingest_rich_paragraph(&mut driver, &dyn_sink, &seq, fixed);
    assert_eq!(
        driver
            .session
            .messages
            .ai_answers
            .pop()
            .map(|answer| match answer.result {
                crate::state::AiResult::Blocks(_, note) => note,
                _ => "",
            }),
        Some("AI fixed the draft")
    );

    let rewritten = driver
        .compose_rich_message_with_ai(ChatId(7), &[RichBlock::Divider])
        .expect("rewrite rich request");
    ingest_rich_paragraph(&mut driver, &dyn_sink, &seq, rewritten);
    assert_eq!(
        driver
            .session
            .messages
            .ai_answers
            .pop()
            .map(|answer| match answer.result {
                crate::state::AiResult::Blocks(_, note) => note,
                _ => "",
            }),
        Some("AI rewrote the draft")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compose_text_with_ai_uses_honest_defaults() {
    let (dir, mut driver, recorder, _sink, _dyn_sink, _seq) = ai_harness();
    let extra = driver
        .compose_text_with_ai(ChatId(7), "draft")
        .expect("compose request");
    let v = sent_request(&recorder, "composeTextWithAi");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["text"]["text"], "draft");
    assert_eq!(v["translate_to_language_code"], "");
    assert_eq!(v["style_name"], "");
    assert_eq!(v["add_emojis"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fix_rich_message_with_ai_sends_input_rich_message() {
    let (dir, mut driver, recorder, _sink, _dyn_sink, _seq) = ai_harness();
    let blocks = [RichBlock::Divider];
    let extra = driver
        .fix_rich_message_with_ai(ChatId(7), &blocks)
        .expect("fix rich request");
    let v = sent_request(&recorder, "fixRichMessageWithAi");
    assert_eq!(v["@extra"], extra.0.to_string());
    assert_eq!(v["message"]["@type"], "inputRichMessage");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ai_tools_refused_in_secret_chat() {
    let (dir, mut driver, _recorder, _sink, dyn_sink, seq) = ai_harness();
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateNewChat","chat":{"id":31,"title":"Secret","type":{"@type":"chatTypeSecret","secret_chat_id":31,"user_id":7},"unread_count":0}}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert_invalid(driver.fix_text_with_ai(ChatId(31), "draft"));
    assert_invalid(driver.compose_text_with_ai(ChatId(31), "draft"));
    assert_invalid(driver.create_rich_message_with_ai(ChatId(31), "prompt"));
    assert_invalid(driver.fix_rich_message_with_ai(ChatId(31), &[RichBlock::Divider]));
    assert_invalid(driver.compose_rich_message_with_ai(ChatId(31), &[RichBlock::Divider]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ai_tools_refuse_empty_draft() {
    let (dir, mut driver, _recorder, _sink, _dyn_sink, _seq) = ai_harness();
    assert_invalid(driver.fix_text_with_ai(ChatId(7), "   "));
    assert_invalid(driver.compose_text_with_ai(ChatId(7), ""));
    assert_invalid(driver.create_rich_message_with_ai(ChatId(7), ""));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ai_flood_premium_error_surfaces_premium_line() {
    let (dir, mut driver, _recorder, _sink, dyn_sink, seq) = ai_harness();
    let extra = driver
        .fix_text_with_ai(ChatId(7), "teh draft")
        .expect("fix request");
    let json = format!(
        r#"{{"@type":"error","code":400,"message":"AICOMPOSE_FLOOD_PREMIUM","@extra":"{id}"}}"#,
        id = extra.0,
    );
    let owned = copy_and_parse(&json, &seq, &dyn_sink).expect("parse error");
    driver.ingest(owned).expect("ingest error");
    let err = driver
        .session
        .messages
        .ai_error
        .take_all()
        .into_iter()
        .next()
        .expect("AI error stored");
    assert!(err.contains("Premium"), "premium line surfaced, got: {err}");
    // Never applied as a success: the failure is the request's answer, so
    // the composer leaves its ask.
    assert_eq!(
        driver.session.messages.ai_answers,
        vec![crate::state::AiAnswer {
            request: extra,
            window: None,
            chat: ChatId(7),
            result: crate::state::AiResult::FloodPremium,
        }]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
