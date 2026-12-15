//! Connect-driver tests: message widgets' queries and public data polls
//! (recorded JSON, nothing live).
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::message_widget::{QueryFailure, QueryOutcome, WidgetAnswer, WidgetKey};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

type Recorder = Arc<RecordingSender>;

const KEY: WidgetKey = WidgetKey::Message {
    chat_id: ChatId(-100),
    message_id: MessageId(7 << 20),
};

fn driver_parts() -> (
    ConnectDriver<Recorder>,
    Recorder,
    Arc<dyn DiagnosticSink>,
    AtomicU64,
) {
    let store = MemorySecretStore::new();
    let (_dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let driver = ready_driver(&recorder, prepared, &sink, &seq);
    (driver, recorder, sink, seq)
}

fn feed(
    driver: &mut ConnectDriver<Recorder>,
    seq: &AtomicU64,
    sink: &Arc<dyn DiagnosticSink>,
    value: serde_json::Value,
) {
    driver
        .ingest(copy_and_parse(&value.to_string(), seq, sink).unwrap())
        .unwrap();
}

#[test]
fn a_query_goes_out_as_plain_data_and_its_answer_comes_back_for_its_request() {
    let (mut driver, recorder, sink, seq) = driver_parts();
    let asked = driver.send_widget_query(KEY, b"vote:1").unwrap();
    let sent = sent_request(&recorder, "getWidgetQueryAnswer");
    assert_eq!(sent["chat_id"], -100);
    assert_eq!(sent["message_id"], 7 << 20);
    assert_eq!(sent["data"], "dm90ZTox");
    assert_eq!(
        sent["query_type"],
        json!({"@type": "widgetQueryTypeData", "with_wallet": false}),
        "never a wallet query"
    );
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "widgetQueryAnswer", "@extra": sent["@extra"], "data": "{\"votes\":4}"}),
    );
    assert_eq!(
        driver.take_widget_answers(),
        vec![WidgetAnswer::Query {
            key: KEY,
            request: asked,
            outcome: QueryOutcome::Answered("{\"votes\":4}".into()),
        }]
    );
    assert!(driver.take_widget_answers().is_empty(), "taken once");
}

#[test]
fn a_late_bot_is_a_timeout_and_a_flood_wait_is_rate_limited() {
    let (mut driver, recorder, sink, seq) = driver_parts();
    for (code, message, failure) in [
        (502, "Bot did not answer", QueryFailure::Timeout),
        (
            429,
            "Too Many Requests: retry after 8",
            QueryFailure::RateLimited,
        ),
        (400, "WIDGET_INVALID", QueryFailure::Failed),
    ] {
        let asked = driver.send_widget_query(KEY, b"x").unwrap();
        let sent = sent_request(&recorder, "getWidgetQueryAnswer");
        feed(
            &mut driver,
            &seq,
            &sink,
            json!({"@type": "error", "@extra": sent["@extra"], "code": code, "message": message}),
        );
        assert_eq!(
            driver.take_widget_answers(),
            vec![WidgetAnswer::Query {
                key: KEY,
                request: asked,
                outcome: QueryOutcome::Failed(failure),
            }],
            "error {code}"
        );
    }
}

#[test]
fn an_empty_or_oversized_query_is_refused_before_tdlib() {
    let (mut driver, recorder, _sink, _seq) = driver_parts();
    assert!(driver.send_widget_query(KEY, b"").is_err());
    assert!(driver.send_widget_query(KEY, &[b'x'; 65]).is_err());
    let pending = WidgetKey::Message {
        chat_id: ChatId(-100),
        message_id: MessageId(-5),
    };
    assert!(driver.send_widget_query(pending, b"x").is_err());
    assert!(
        recorder
            .snapshot()
            .iter()
            .all(|json| !json.contains("getWidgetQueryAnswer"))
    );
}

#[test]
fn a_public_data_poll_is_answered_by_its_own_request_and_its_period_is_held_to_bounds() {
    let (mut driver, recorder, sink, seq) = driver_parts();
    let first = driver.poll_widget_public_data(KEY).unwrap();
    let sent = sent_request(&recorder, "getWidgetPublicData");
    assert_eq!(sent["message_id"], 7 << 20);
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "widgetPublicData", "@extra": sent["@extra"], "data": "{\"n\":2}", "poll_period": 1}),
    );
    assert_eq!(
        driver.take_widget_answers(),
        vec![WidgetAnswer::PublicData {
            key: KEY,
            request: first,
            data: Some(("{\"n\":2}".into(), Duration::from_secs(5))),
        }]
    );
    let second = driver.poll_widget_public_data(KEY).unwrap();
    assert_ne!(second, first, "answered: may poll again");
    let again = sent_request(&recorder, "getWidgetPublicData");
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "error", "@extra": again["@extra"], "code": 400, "message": "MESSAGE_ID_INVALID"}),
    );
    assert_eq!(
        driver.take_widget_answers(),
        vec![WidgetAnswer::PublicData {
            key: KEY,
            request: second,
            data: None
        }]
    );
}

#[test]
fn a_deleted_widget_message_tells_the_ui_to_drop_its_storage() {
    let (mut driver, _recorder, sink, seq) = driver_parts();
    let widget = |id: i64| {
        json!({"@type": "updateNewMessage", "message": {
            "id": id, "chat_id": -100, "is_outgoing": false, "date": 1_700_000_000,
            "content": {
                "@type": "messageWidget", "width": 0, "height": 0, "html": "<p>hi</p>",
                "public_data": "", "chat_data": "", "widget_id": "0",
                "caption": {"@type": "formattedText", "text": "", "entities": []},
                "show_caption_above_media": false, "is_copy": false,
                "can_send_queries": false, "can_send_background_queries": false,
            },
        }})
    };
    feed(&mut driver, &seq, &sink, widget(7 << 20));
    feed(&mut driver, &seq, &sink, widget(8 << 20));
    let _ = driver.take_widget_answers();
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "updateDeleteMessages", "chat_id": -100, "message_ids": [7 << 20],
            "is_permanent": true, "from_cache": false}),
    );
    // Only dropped from TDLib's memory: it can come back, its data stays.
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "updateDeleteMessages", "chat_id": -100, "message_ids": [8 << 20],
            "is_permanent": false, "from_cache": true}),
    );
    assert_eq!(
        driver.take_widget_answers(),
        vec![WidgetAnswer::Deleted { key: KEY }]
    );
}

#[test]
fn bot_profile_widget_query_uses_bot_user_id_never_exposes_wallet_and_maps_502() {
    let (mut driver, recorder, sink, seq) = driver_parts();
    let key = WidgetKey::BotProfile { bot_user_id: 909 };

    // Invalid bot_user_id is refused before TDLib.
    assert!(
        driver
            .send_widget_query(WidgetKey::BotProfile { bot_user_id: 0 }, b"hi")
            .is_err()
    );

    let asked = driver.send_widget_query(key, b"ping").unwrap();
    let sent = sent_request(&recorder, "getBotProfileWidgetQueryAnswer");
    assert_eq!(sent["bot_user_id"], 909);
    assert_eq!(sent["data"], "cGluZw==");
    assert_eq!(
        sent["query_type"],
        json!({"@type": "widgetQueryTypeData", "with_wallet": false}),
        "with_wallet must always be false"
    );
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "widgetQueryAnswer", "@extra": sent["@extra"], "data": "{\"ok\":true}"}),
    );
    assert_eq!(
        driver.take_widget_answers(),
        vec![WidgetAnswer::Query {
            key,
            request: asked,
            outcome: QueryOutcome::Answered("{\"ok\":true}".into()),
        }]
    );

    // 502 timeout error maps identically to message widgets.
    let timed_out = driver.send_widget_query(key, b"slow").unwrap();
    let sent = sent_request(&recorder, "getBotProfileWidgetQueryAnswer");
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "error", "@extra": sent["@extra"], "code": 502, "message": "WIDGET_RESPONSE_TIMEOUT"}),
    );
    assert_eq!(
        driver.take_widget_answers(),
        vec![WidgetAnswer::Query {
            key,
            request: timed_out,
            outcome: QueryOutcome::Failed(QueryFailure::Timeout),
        }]
    );
}

#[test]
fn bot_profile_widget_public_data_poll_matches_request_id_and_clamps_period() {
    let (mut driver, recorder, sink, seq) = driver_parts();
    let key = WidgetKey::BotProfile { bot_user_id: 777 };

    assert!(
        driver
            .poll_widget_public_data(WidgetKey::BotProfile { bot_user_id: -1 })
            .is_err()
    );

    let first = driver.poll_widget_public_data(key).unwrap();
    let sent = sent_request(&recorder, "getBotProfileWidgetPublicData");
    assert_eq!(sent["bot_user_id"], 777);
    feed(
        &mut driver,
        &seq,
        &sink,
        json!({"@type": "widgetPublicData", "@extra": sent["@extra"], "data": "{\"count\":9}", "poll_period": 2}),
    );
    assert_eq!(
        driver.take_widget_answers(),
        vec![WidgetAnswer::PublicData {
            key,
            request: first,
            data: Some(("{\"count\":9}".into(), Duration::from_secs(5))),
        }]
    );
}
