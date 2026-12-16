//! Connect-driver tests: translation (`translateMessageText`,
//! `translateText`, `updateChatIsTranslatable`) against recorded TDLib JSON.
use super::super::*;
use super::*;
use crate::diagnostics::DiagnosticSink;
use crate::diagnostics::MemorySink;
use crate::ids::RequestId;
use crate::ids::{AccountKey, ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::{Session, Translation};
use crate::telegram::client::copy_and_parse;
use crate::text::TextEntityKind;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

type Driver = ConnectDriver<Arc<RecordingSender>>;

struct Harness {
    dir: std::path::PathBuf,
    driver: Driver,
    recorder: Arc<RecordingSender>,
    sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
}

impl Harness {
    fn new() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink = Arc::new(MemorySink::new());
        let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
        let recorder = Arc::new(RecordingSender::new());
        let session = Session::new(AccountKey::primary(), dyn_sink.clone());
        let mut driver =
            ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
        let seq = AtomicU64::new(0);
        seed_ready_alice(&mut driver, &seq, &dyn_sink);
        Self {
            dir,
            driver,
            recorder,
            sink: dyn_sink,
            seq,
        }
    }

    fn ingest(&mut self, json: &str) {
        let owned = copy_and_parse(json, &self.seq, &self.sink).expect("parse");
        self.driver.ingest(owned).expect("ingest");
    }

    fn sent_count(&self) -> usize {
        self.recorder.snapshot().len()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn extra_of(request: &serde_json::Value) -> RequestId {
    RequestId(
        request["@extra"]
            .as_str()
            .and_then(|id| id.parse().ok())
            .unwrap_or_default(),
    )
}

#[test]
fn translate_message_sends_the_request_and_keeps_the_entities() {
    let mut h = Harness::new();
    h.driver
        .translate_message(ChatId(7), MessageId(42), "en")
        .expect("translate request");
    let v = sent_request(&h.recorder, "translateMessageText");
    assert_eq!(v["chat_id"], 7);
    assert_eq!(v["message_id"], 42);
    assert_eq!(v["to_language_code"], "en");
    assert_eq!(v["tone"], "");
    assert_eq!(
        h.driver
            .session
            .message_translation(ChatId(7), MessageId(42), "en"),
        Some(&Translation::Pending {
            request: extra_of(&v),
            attempts: 0
        })
    );

    // Asking again while it is pending sends nothing new.
    let before = h.sent_count();
    h.driver
        .translate_message(ChatId(7), MessageId(42), "en")
        .expect("duplicate is a no-op");
    assert_eq!(h.sent_count(), before);

    let json = format!(
        r#"{{"@type":"formattedText","text":"Hello bold world","entities":[{{"@type":"textEntity","offset":6,"length":4,"type":{{"@type":"textEntityTypeBold"}}}}],"@extra":"{id}"}}"#,
        id = v["@extra"].as_str().unwrap(),
    );
    h.ingest(&json);
    match h
        .driver
        .session
        .message_translation(ChatId(7), MessageId(42), "en")
    {
        Some(Translation::Done { text, entities }) => {
            assert_eq!(text, "Hello bold world");
            assert_eq!(entities.len(), 1);
            assert_eq!(entities[0].kind, TextEntityKind::Bold);
            assert_eq!((entities[0].utf8_start, entities[0].utf8_end), (6, 10));
        }
        other => panic!("expected a finished translation, got {other:?}"),
    }
    // A translation into another language is a separate request.
    h.driver
        .translate_message(ChatId(7), MessageId(42), "de")
        .expect("another language");
    let v = sent_request(&h.recorder, "translateMessageText");
    assert_eq!(
        h.driver
            .session
            .message_translation(ChatId(7), MessageId(42), "de"),
        Some(&Translation::Pending {
            request: extra_of(&v),
            attempts: 0
        })
    );
}

#[test]
fn a_failed_translation_is_recorded_and_can_be_retried() {
    let mut h = Harness::new();
    h.driver
        .translate_message(ChatId(7), MessageId(5), "fr")
        .expect("request");
    let v = sent_request(&h.recorder, "translateMessageText");
    let json = format!(
        r#"{{"@type":"error","code":400,"message":"MESSAGE_ID_INVALID","@extra":"{id}"}}"#,
        id = v["@extra"].as_str().unwrap(),
    );
    h.ingest(&json);
    assert!(matches!(
        h.driver
            .session
            .message_translation(ChatId(7), MessageId(5), "fr"),
        Some(Translation::Failed { .. })
    ));
    let before = h.sent_count();
    h.driver
        .translate_message(ChatId(7), MessageId(5), "fr")
        .expect("retry");
    assert_eq!(h.sent_count(), before + 1);
}

#[test]
fn translate_selection_round_trips_a_text_job() {
    let mut h = Harness::new();
    let job = h
        .driver
        .translate_selection("Привет, мир", "en")
        .expect("request");
    let v = sent_request(&h.recorder, "translateText");
    assert_eq!(v["text"]["text"], "Привет, мир");
    assert_eq!(v["to_language_code"], "en");
    assert_eq!(
        h.driver.session.text_translation(job),
        Some(&Translation::Pending {
            request: job,
            attempts: 0
        })
    );
    assert_eq!(job, extra_of(&v));
    let json = format!(
        r#"{{"@type":"formattedText","text":"Hello, world","entities":[],"@extra":"{id}"}}"#,
        id = v["@extra"].as_str().unwrap(),
    );
    h.ingest(&json);
    assert_eq!(
        h.driver.session.text_translation(job),
        Some(&Translation::Done {
            text: "Hello, world".into(),
            entities: Vec::new(),
        })
    );
    assert!(h.driver.translate_selection("   ", "en").is_err());
}

#[test]
fn chat_translatable_flag_follows_the_update() {
    let mut h = Harness::new();
    assert!(!h.driver.session.chat_is_translatable(ChatId(7)));
    h.ingest(r#"{"@type":"updateChatIsTranslatable","chat_id":7,"is_translatable":true}"#);
    assert!(h.driver.session.chat_is_translatable(ChatId(7)));
    h.ingest(r#"{"@type":"updateChatIsTranslatable","chat_id":7,"is_translatable":false}"#);
    assert!(!h.driver.session.chat_is_translatable(ChatId(7)));
}

#[test]
fn chat_translated_to_toggles_and_bumps_the_revision() {
    let mut h = Harness::new();
    let before = h.driver.session.messages.translate.revision;
    h.driver
        .session
        .set_chat_translated_to(ChatId(7), Some("en"));
    assert_eq!(h.driver.session.chat_translated_to(ChatId(7)), Some("en"));
    assert!(h.driver.session.messages.translate.revision > before);
    let after = h.driver.session.messages.translate.revision;
    h.driver
        .session
        .set_chat_translated_to(ChatId(7), Some("en"));
    assert_eq!(
        h.driver.session.messages.translate.revision, after,
        "no change, no bump"
    );
    h.driver.session.set_chat_translated_to(ChatId(7), None);
    assert_eq!(h.driver.session.chat_translated_to(ChatId(7)), None);
}

#[test]
fn hiding_the_bar_sends_toggle_chat_is_translatable_and_rolls_back() {
    let mut h = Harness::new();
    h.ingest(r#"{"@type":"updateChatIsTranslatable","chat_id":7,"is_translatable":true}"#);
    let request = h
        .driver
        .toggle_chat_is_translatable(ChatId(7), false)
        .expect("request");
    h.driver.session.acks.expect(request);
    let v = sent_request(&h.recorder, "toggleChatIsTranslatable");
    assert_eq!(v["@extra"].as_str(), Some(request.as_extra().as_str()));
    assert_eq!(v["chat_id"], 7);
    assert_eq!(v["is_translatable"], false);
    assert!(!h.driver.session.chat_is_translatable(ChatId(7)));
    let json = format!(
        r#"{{"@type":"error","code":400,"message":"PEER_ID_INVALID","@extra":"{id}"}}"#,
        id = v["@extra"].as_str().unwrap(),
    );
    h.ingest(&json);
    assert!(
        matches!(
            h.driver.session.acks.take(request),
            Some(crate::state::Answer::Failed(_))
        ),
        "the refusal is the answer to the hide's own request"
    );
    assert!(
        h.driver.session.chat_is_translatable(ChatId(7)),
        "a refused hide puts the bar back"
    );
}

#[test]
fn channel_auto_translate_is_parsed_gated_and_toggled() {
    let mut h = Harness::new();
    h.ingest(
        r#"{"@type":"updateNewChat","chat":{"id":13,"title":"News","type":{"@type":"chatTypeSupergroup","supergroup_id":13,"is_channel":true},"unread_count":0}}"#,
    );
    h.ingest(
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":13,"has_automatic_translation":true,"status":{"@type":"chatMemberStatusMember"}}}"#,
    );
    assert!(h.driver.session.chat_auto_translate(ChatId(13)));
    // A plain member cannot change it.
    assert!(h.driver.toggle_auto_translate(ChatId(13), false).is_err());
    h.ingest(
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":13,"has_automatic_translation":true,"status":{"@type":"chatMemberStatusAdministrator","rights":{"@type":"chatAdministratorRights","can_change_info":true}}}}"#,
    );
    h.driver
        .toggle_auto_translate(ChatId(13), false)
        .expect("request");
    let v = sent_request(&h.recorder, "toggleSupergroupHasAutomaticTranslation");
    assert_eq!(v["supergroup_id"], 13);
    assert_eq!(v["has_automatic_translation"], false);
    assert!(!h.driver.session.chat_auto_translate(ChatId(13)));
    let json = format!(
        r#"{{"@type":"error","code":400,"message":"BOOSTS_REQUIRED","@extra":"{id}"}}"#,
        id = v["@extra"].as_str().unwrap(),
    );
    h.ingest(&json);
    assert!(h.driver.session.chat_auto_translate(ChatId(13)));
    // The Edit box that asked for it keeps its Settings error, so it does
    // not close as saved.
    let error = h
        .driver
        .session
        .groups
        .info_edit_errors
        .get(&13)
        .and_then(|errors| errors.first())
        .expect("the refusal is recorded for the Edit box");
    assert_eq!(error.field, crate::state::GroupInfoField::Settings);
}

/// `updateMessageContent` of message 42 with `text`.
fn edited(text: &str) -> String {
    format!(
        r#"{{"@type":"updateMessageContent","chat_id":7,"message_id":42,"new_content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}"#
    )
}

fn answer(extra: &str, text: &str) -> String {
    format!(r#"{{"@type":"formattedText","text":"{text}","entities":[],"@extra":"{extra}"}}"#)
}

fn translate_42(h: &mut Harness) -> String {
    h.driver
        .translate_message(ChatId(7), MessageId(42), "en")
        .expect("translate request");
    sent_request(&h.recorder, "translateMessageText")["@extra"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// tdesktop drops a message's translation when its text changes: the edit
/// shows, and a translated chat asks for the new text again.
#[test]
fn an_edit_drops_the_translation_of_the_old_text() {
    let mut h = Harness::new();
    let extra = translate_42(&mut h);
    h.ingest(&answer(&extra, "Hello"));
    assert!(matches!(
        h.driver
            .session
            .message_translation(ChatId(7), MessageId(42), "en"),
        Some(Translation::Done { .. })
    ));
    let revision = h.driver.session.messages.translate.revision;
    h.ingest(&edited("Hola de nuevo"));
    assert_eq!(
        h.driver
            .session
            .message_translation(ChatId(7), MessageId(42), "en"),
        None
    );
    assert!(h.driver.session.messages.translate.revision > revision);
    assert!(
        h.driver
            .session
            .needs_translation(ChatId(7), MessageId(42), "en")
    );
}

/// An answer for the text before the edit, landing after it, is not kept
/// as the translation of the new text.
#[test]
fn a_translation_in_flight_across_an_edit_is_dropped() {
    let mut h = Harness::new();
    let extra = translate_42(&mut h);
    h.ingest(&edited("Hola de nuevo"));
    h.ingest(&answer(&extra, "Hello"));
    assert_eq!(
        h.driver
            .session
            .message_translation(ChatId(7), MessageId(42), "en"),
        None
    );
}

#[test]
fn translate_message_rich_message_handles_tones_cache_and_secret_chat() {
    use crate::translate::TranslationTone;

    let mut h = Harness::new();
    h.ingest(
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Rich","type":{"@type":"chatTypeBasicGroup","basic_group_id":7},"unread_count":0}}"#,
    );

    // Neutral caches into session message translation and deduplicates in-flight asks.
    let first = h
        .driver
        .translate_message_rich_message(ChatId(7), MessageId(42), "en", TranslationTone::Neutral)
        .expect("neutral rich ask")
        .expect("request id");
    assert_eq!(
        h.driver
            .translate_message_rich_message(
                ChatId(7),
                MessageId(42),
                "en",
                TranslationTone::Neutral
            )
            .expect("duplicate"),
        None
    );
    let wire = sent_request(&h.recorder, "translateMessageRichMessage");
    assert_eq!(wire["to_language_code"], "en");
    assert_eq!(wire["tone"], "neutral");

    h.ingest(&format!(
        r#"{{"@type":"richMessage","blocks":[{{"@type":"pageBlockParagraph","text":{{"@type":"richTextPlain","text":"Neutral translation"}}}}],"is_full":true,"@extra":"{}"}}"#,
        first.as_extra()
    ));
    match h
        .driver
        .session
        .message_translation(ChatId(7), MessageId(42), "en")
    {
        Some(Translation::DoneRich(rich)) => assert_eq!(rich.copy_text(), "Neutral translation"),
        other => panic!("expected DoneRich, got {other:?}"),
    }

    // Formal settles into text_translations keyed by RequestId without clobbering Neutral cache.
    let formal = h
        .driver
        .translate_message_rich_message(ChatId(7), MessageId(42), "en", TranslationTone::Formal)
        .expect("formal rich ask")
        .expect("formal id");
    let formal_wire = sent_request(&h.recorder, "translateMessageRichMessage");
    assert_eq!(formal_wire["tone"], "formal");
    h.ingest(&format!(
        r#"{{"@type":"richMessage","blocks":[{{"@type":"pageBlockParagraph","text":{{"@type":"richTextPlain","text":"Formal translation"}}}}],"is_full":true,"@extra":"{}"}}"#,
        formal.as_extra()
    ));
    assert!(matches!(
        h.driver.session.text_translation(formal),
        Some(Translation::DoneRich(rich)) if rich.copy_text() == "Formal translation"
    ));
    assert!(matches!(
        h.driver.session.message_translation(ChatId(7), MessageId(42), "en"),
        Some(Translation::DoneRich(rich)) if rich.copy_text() == "Neutral translation"
    ));

    // Secret chat is strictly refused.
    h.ingest(
        r#"{"@type":"updateNewChat","chat":{"id":31,"title":"Secret","type":{"@type":"chatTypeSecret","secret_chat_id":31,"user_id":7},"unread_count":0}}"#,
    );
    assert!(
        h.driver
            .translate_message_rich_message(ChatId(31), MessageId(1), "en", TranslationTone::Casual)
            .is_err()
    );
}

#[test]
fn translate_rich_message_draft_round_trips_and_guards_secret_chat() {
    use crate::rich::RichBlock;
    use crate::translate::TranslationTone;

    let mut h = Harness::new();
    let blocks = vec![RichBlock::Paragraph {
        text: "Hola mundo".into(),
        entities: Vec::new(),
        buttons: Vec::new(),
    }];
    let job = h
        .driver
        .translate_rich_message(ChatId(7), &blocks, "en", TranslationTone::Casual)
        .expect("translateRichMessage");
    let wire = sent_request(&h.recorder, "translateRichMessage");
    assert_eq!(wire["to_language_code"], "en");
    assert_eq!(wire["tone"], "casual");

    h.ingest(&format!(
        r#"{{"@type":"richMessage","blocks":[{{"@type":"pageBlockParagraph","text":{{"@type":"richTextPlain","text":"Hey world"}}}}],"is_full":true,"@extra":"{}"}}"#,
        job.as_extra()
    ));
    assert!(matches!(
        h.driver.session.text_translation(job),
        Some(Translation::DoneRich(rich)) if rich.copy_text() == "Hey world"
    ));

    h.ingest(
        r#"{"@type":"updateNewChat","chat":{"id":31,"title":"Secret","type":{"@type":"chatTypeSecret","secret_chat_id":31,"user_id":7},"unread_count":0}}"#,
    );
    assert!(
        h.driver
            .translate_rich_message(ChatId(31), &blocks, "en", TranslationTone::Neutral)
            .is_err()
    );
}
