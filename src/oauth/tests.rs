use super::*;
use crate::ids::RequestId;
use serde_json::{Value, json};

fn sample_info() -> OauthLinkInfo {
    OauthLinkInfo {
        user_id: 42,
        url: "https://oauth.telegram.org/auth?bot_id=7&origin=https://example.org".into(),
        domain: "example.org".into(),
        from_app: false,
        verified_app_name: String::new(),
        bot_user_id: 777,
        request_write_access: true,
        request_phone_number_access: true,
        request_ton_wallet_access: false,
        browser: "Safari 19".into(),
        platform: "macOS".into(),
        ip_address: "198.51.100.42".into(),
        location: "Amsterdam, Netherlands".into(),
        match_code_first: false,
        match_codes: Vec::new(),
    }
}

#[test]
fn accept_oauth_request_always_passes_null_ton_connect_data() {
    let payload: Value = serde_json::from_str(&accept_oauth_request(
        RequestId(9),
        "https://t.me/oauth?startapp=abc",
        "🔥",
        true,
        false,
    ))
    .unwrap();
    assert_eq!(
        payload.get("@type").and_then(Value::as_str),
        Some("acceptOauthRequest")
    );
    assert_eq!(payload.get("ton_connect_connect_data"), Some(&Value::Null));
    assert_eq!(payload.get("allow_write_access"), Some(&Value::Bool(true)));
    assert_eq!(
        payload.get("allow_phone_number_access"),
        Some(&Value::Bool(false))
    );
    assert_eq!(
        payload.get("match_code").and_then(Value::as_str),
        Some("🔥")
    );
}

#[test]
fn validate_redirect_url_allows_only_http_and_https() {
    assert_eq!(
        validate_redirect_url("https://example.org/callback?ok=1"),
        Some("https://example.org/callback?ok=1")
    );
    assert_eq!(
        validate_redirect_url("  http://localhost:3000/auth  "),
        Some("http://localhost:3000/auth")
    );
    assert_eq!(validate_redirect_url(""), None);
    assert_eq!(validate_redirect_url("   "), None);
    assert_eq!(validate_redirect_url("javascript:alert(1)"), None);
    assert_eq!(validate_redirect_url("file:///etc/passwd"), None);
    assert_eq!(validate_redirect_url("tg://resolve?domain=durov"), None);
    assert_eq!(validate_redirect_url("data:text/html,hi"), None);
}

#[test]
fn parse_oauth_link_info_handles_ton_flag_and_match_codes() {
    let raw = json!({
        "@type": "oauthLinkInfo",
        "user_id": 1001,
        "url": "https://t.me/oauth?hash=xyz",
        "domain": "dapp.example",
        "from_app": true,
        "verified_app_name": "",
        "bot_user_id": 888,
        "request_write_access": false,
        "request_phone_number_access": true,
        "request_ton_wallet_access": true,
        "dapp_client_id": "deadbeef",
        "ton_connect_manifest_url": "https://dapp.example/tonconnect-manifest.json",
        "ton_proof_payload": "secret-proof",
        "browser": "Chrome",
        "platform": "Linux",
        "ip_address": "203.0.113.5",
        "location": "Berlin, Germany",
        "match_code_first": true,
        "match_codes": ["🦊", "🌵", "🚀"]
    });
    let info = parse_oauth_link_info(&raw);
    assert!(info.from_app);
    assert_eq!(info.display_target(), "Unverified App");
    assert!(info.request_ton_wallet_access);
    assert!(info.match_code_first);
    assert_eq!(info.match_codes, vec!["🦊", "🌵", "🚀"]);
    assert_eq!(info.device_line(), "Chrome • Linux");
    assert_eq!(info.ip_line(), "203.0.113.5 • Berlin, Germany");
}

#[test]
fn state_match_code_first_flow_and_stale_request_isolation() {
    let mut state = OauthState::default();
    state.begin_load(
        "https://t.me/oauth?1".into(),
        "example.org".into(),
        "Paris".into(),
        RequestId(10),
    );
    assert!(state.is_open());

    // Stale info answer with wrong RequestId must be ignored.
    let mut info = sample_info();
    info.match_code_first = true;
    info.match_codes = vec!["🌟".into(), "🍀".into()];
    state.info_received(Some(RequestId(99)), info.clone());
    assert!(matches!(state.stage, OauthStage::Loading { .. }));

    // Matching info answer enters MatchCode first.
    state.info_received(Some(RequestId(10)), info);
    assert!(matches!(state.stage, OauthStage::MatchCode { .. }));

    state.begin_check_match_code("🍀".into(), RequestId(11));
    assert!(matches!(state.stage, OauthStage::CheckingMatchCode { .. }));

    // Wrong id does not advance.
    state.match_code_ok(RequestId(999));
    assert!(matches!(state.stage, OauthStage::CheckingMatchCode { .. }));

    // Matching id transitions to Confirming keeping verified_match_code.
    state.match_code_ok(RequestId(11));
    match &state.stage {
        OauthStage::Confirming {
            verified_match_code,
            allow_write_access,
            allow_phone_number_access,
            ..
        } => {
            assert_eq!(verified_match_code.as_deref(), Some("🍀"));
            assert!(*allow_write_access);
            assert!(*allow_phone_number_access);
        }
        other => panic!("expected Confirming, got {other:?}"),
    }

    state.set_allow_phone(false);
    state.begin_submit(OauthAction::Approve, RequestId(12));
    state.accept_ok(RequestId(12), "https://example.org/done".into());
    assert!(!state.is_open());
    assert_eq!(
        state.take_outcome(),
        Some(OauthOutcome::AcceptedOpenUrl {
            url: "https://example.org/done".into(),
            domain: "example.org".into(),
            phone_requested: true,
            phone_shared: false,
        })
    );
}

#[test]
fn blocked_redirect_and_empty_redirect_produce_safe_outcomes() {
    let mut state = OauthState::default();
    state.begin_load(
        "u".into(),
        "example.org".into(),
        String::new(),
        RequestId(1),
    );
    state.info_received(Some(RequestId(1)), sample_info());
    state.begin_submit(OauthAction::Approve, RequestId(2));
    state.accept_ok(RequestId(2), "javascript:alert(1)".into());
    assert_eq!(
        state.take_outcome(),
        Some(OauthOutcome::AcceptedBlockedRedirect {
            domain: "example.org".into(),
            phone_requested: true,
            phone_shared: true,
        })
    );

    let mut toast_state = OauthState::default();
    toast_state.begin_load(
        "u".into(),
        "example.org".into(),
        String::new(),
        RequestId(3),
    );
    toast_state.info_received(Some(RequestId(3)), sample_info());
    toast_state.begin_submit(OauthAction::Approve, RequestId(4));
    toast_state.accept_ok(RequestId(4), String::new());
    assert_eq!(
        toast_state.take_outcome(),
        Some(OauthOutcome::AcceptedToast {
            domain: "example.org".into(),
            phone_requested: true,
            phone_shared: true,
        })
    );
}

#[test]
fn decline_and_match_code_error_settle_cleanly() {
    let mut state = OauthState::default();
    state.begin_load(
        "u".into(),
        "example.org".into(),
        String::new(),
        RequestId(1),
    );
    state.info_received(Some(RequestId(1)), sample_info());
    state.begin_submit(OauthAction::Decline, RequestId(2));
    state.decline_ok(RequestId(2));
    assert!(!state.is_open());
    assert_eq!(state.take_outcome(), Some(OauthOutcome::Declined));

    let mut failed_match = OauthState::default();
    let mut info = sample_info();
    info.match_code_first = true;
    info.match_codes = vec!["🔥".into()];
    failed_match.begin_load(
        "u".into(),
        "example.org".into(),
        String::new(),
        RequestId(5),
    );
    failed_match.info_received(Some(RequestId(5)), info);
    failed_match.begin_check_match_code("🔥".into(), RequestId(6));
    failed_match.request_failed(RequestId(6), "Wrong code".into(), false);
    assert_eq!(
        failed_match.stage,
        OauthStage::Failed {
            url: sample_info().url,
            domain_hint: "example.org".into(),
            error: "Wrong code".into(),
            retryable: false,
        }
    );
}
