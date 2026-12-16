//! Connect-driver integration tests for Telegram OAuth authorization approval.
//! Confirms `updateNewOauthRequest` -> `getOauthLinkInfo` -> `checkOauthRequestMatchCode` ->
//! `acceptOauthRequest` (strictly `ton_connect_connect_data: null`), `declineOauthRequest`,
//! redirect URL scheme validation, and stale RequestId rejection.

use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::oauth::{OauthOutcome, OauthStage};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

type Recorder = Arc<RecordingSender>;
type Parts = (
    ConnectDriver<Recorder>,
    Recorder,
    Arc<dyn DiagnosticSink>,
    AtomicU64,
);

fn parts() -> Parts {
    let (_dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let driver = ready_driver(&recorder, prepared, &sink, &seq);
    (driver, recorder, sink, seq)
}

fn feed(p: &mut Parts, json: Value) {
    let (driver, _, sink, seq) = p;
    driver
        .ingest(copy_and_parse(&json.to_string(), seq, sink).unwrap())
        .unwrap();
}

#[test]
fn oauth_update_match_code_and_strict_non_ton_accept_flow() {
    let mut p = parts();
    feed(
        &mut p,
        json!({
            "@type": "updateNewOauthRequest",
            "domain": "dapp.example",
            "location": "Berlin, Germany",
            "url": "https://oauth.telegram.org/auth?bot_id=77"
        }),
    );

    let req = sent_request(&p.1, "getOauthLinkInfo");
    assert_eq!(req["in_app_origin"], "");
    assert_eq!(req["url"], "https://oauth.telegram.org/auth?bot_id=77");

    // Stale info answer with wrong @extra must be ignored.
    feed(
        &mut p,
        json!({
            "@type": "oauthLinkInfo",
            "@extra": "999999",
            "user_id": 1,
            "url": "https://oauth.telegram.org/wrong",
            "domain": "wrong.example",
            "from_app": false,
            "verified_app_name": "",
            "bot_user_id": 77,
            "request_write_access": false,
            "request_phone_number_access": false,
            "request_ton_wallet_access": false,
            "browser": "",
            "platform": "",
            "ip_address": "",
            "location": "",
            "match_code_first": false,
            "match_codes": []
        }),
    );
    assert!(matches!(
        p.0.session.auth_state.oauth.stage,
        OauthStage::Loading { .. }
    ));

    // Real info answer with TON wallet access requested and match_code_first: true.
    feed(
        &mut p,
        json!({
            "@type": "oauthLinkInfo",
            "@extra": req["@extra"],
            "user_id": 1,
            "url": "https://oauth.telegram.org/auth?bot_id=77",
            "domain": "dapp.example",
            "from_app": true,
            "verified_app_name": "",
            "bot_user_id": 77,
            "request_write_access": true,
            "request_phone_number_access": true,
            "request_ton_wallet_access": true,
            "dapp_client_id": "deadbeef",
            "ton_connect_manifest_url": "https://dapp.example/manifest.json",
            "ton_proof_payload": "proof",
            "browser": "Firefox 140",
            "platform": "Linux",
            "ip_address": "198.51.100.7",
            "location": "Berlin, Germany",
            "match_code_first": true,
            "match_codes": ["🦊", "🌵"]
        }),
    );
    assert!(matches!(
        p.0.session.auth_state.oauth.stage,
        OauthStage::MatchCode { .. }
    ));

    // Must not allow acceptOauthRequest while still in MatchCode stage.
    assert_invalid(p.0.accept_oauth_request());

    let check_id = p.0.check_oauth_match_code("🌵").unwrap();
    let check_req = sent_request(&p.1, "checkOauthRequestMatchCode");
    assert_eq!(check_req["match_code"], "🌵");
    feed(
        &mut p,
        json!({"@type": "ok", "@extra": check_id.as_extra()}),
    );

    match &p.0.session.auth_state.oauth.stage {
        OauthStage::Confirming {
            info,
            verified_match_code,
            ..
        } => {
            assert!(info.request_ton_wallet_access);
            assert_eq!(info.display_target(), "Unverified App");
            assert_eq!(verified_match_code.as_deref(), Some("🌵"));
        }
        other => panic!("expected Confirming, got {other:?}"),
    }

    p.0.session.auth_state.oauth.set_allow_phone(false);
    let accept_id = p.0.accept_oauth_request().unwrap();
    let accept_req = sent_request(&p.1, "acceptOauthRequest");
    assert_eq!(accept_req["ton_connect_connect_data"], Value::Null);
    assert_eq!(accept_req["allow_write_access"], true);
    assert_eq!(accept_req["allow_phone_number_access"], false);
    assert_eq!(accept_req["match_code"], "🌵");

    feed(
        &mut p,
        json!({
            "@type": "httpUrl",
            "@extra": accept_id.as_extra(),
            "url": "https://dapp.example/callback?ok=1"
        }),
    );
    assert!(!p.0.session.auth_state.oauth.is_open());
    assert_eq!(
        p.0.session.auth_state.oauth.take_outcome(),
        Some(OauthOutcome::AcceptedOpenUrl {
            url: "https://dapp.example/callback?ok=1".into(),
            domain: "Unverified App".into(),
            phone_requested: true,
            phone_shared: false,
        })
    );
}

#[test]
fn oauth_decline_and_blocked_redirect_scheme_work() {
    let mut p = parts();
    let load_id =
        p.0.open_oauth_link("https://oauth.telegram.org/d", "example.com", "")
            .unwrap();
    feed(
        &mut p,
        json!({
            "@type": "oauthLinkInfo",
            "@extra": load_id.as_extra(),
            "user_id": 1,
            "url": "https://oauth.telegram.org/d",
            "domain": "example.com",
            "from_app": false,
            "verified_app_name": "",
            "bot_user_id": 0,
            "request_write_access": false,
            "request_phone_number_access": false,
            "request_ton_wallet_access": false,
            "browser": "Safari",
            "platform": "macOS",
            "ip_address": "203.0.113.1",
            "location": "",
            "match_code_first": false,
            "match_codes": []
        }),
    );
    let accept_id = p.0.accept_oauth_request().unwrap();
    feed(
        &mut p,
        json!({
            "@type": "httpUrl",
            "@extra": accept_id.as_extra(),
            "url": "javascript:alert(1)"
        }),
    );
    assert_eq!(
        p.0.session.auth_state.oauth.take_outcome(),
        Some(OauthOutcome::AcceptedBlockedRedirect {
            domain: "example.com".into(),
            phone_requested: false,
            phone_shared: false,
        })
    );

    // Second request: decline settles cleanly.
    let load_id =
        p.0.open_oauth_link("https://oauth.telegram.org/e", "example.org", "")
            .unwrap();
    feed(
        &mut p,
        json!({
            "@type": "oauthLinkInfo",
            "@extra": load_id.as_extra(),
            "user_id": 1,
            "url": "https://oauth.telegram.org/e",
            "domain": "example.org",
            "from_app": false,
            "verified_app_name": "",
            "bot_user_id": 0,
            "request_write_access": false,
            "request_phone_number_access": false,
            "request_ton_wallet_access": false,
            "browser": "",
            "platform": "",
            "ip_address": "",
            "location": "",
            "match_code_first": false,
            "match_codes": []
        }),
    );
    let decline_id = p.0.decline_oauth_request().unwrap().unwrap();
    let decline_req = sent_request(&p.1, "declineOauthRequest");
    assert_eq!(decline_req["url"], "https://oauth.telegram.org/e");
    feed(
        &mut p,
        json!({"@type": "ok", "@extra": decline_id.as_extra()}),
    );
    assert_eq!(
        p.0.session.auth_state.oauth.take_outcome(),
        Some(OauthOutcome::Declined)
    );
}
