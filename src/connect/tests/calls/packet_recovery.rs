//! Deterministic unit and connect-driver tests for TDLib 1.8.72
//! `callPacketRecoveryModel` / `getCallPacketRecoveryModel(1)` and Opus 1.6 DRED
//! engine wiring.
use super::*;
use crate::calls::engine::read_opus_dnn_weights;
use crate::ids::{FileId, RequestId};
use crate::state::PacketRecoveryModelState;
use crate::telegram::envelope::{CallsPayload, EnvelopePayload, parse_envelope};
use crate::telegram::requests::{
    CALL_PACKET_RECOVERY_MODEL_VERSION, get_call_packet_recovery_model,
};
use std::path::PathBuf;

const AUTH_READY_JSON: &str = r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#;
const AUTH_LOGGING_OUT_JSON: &str = r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateLoggingOut"}}"#;
const AUTH_CLOSED_JSON: &str = r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateClosed"}}"#;

fn packet_recovery_model_json(
    extra: RequestId,
    version: i32,
    file_id: i32,
    local_path: &str,
    completed: bool,
) -> String {
    serde_json::json!({
        "@type": "callPacketRecoveryModel",
        "@extra": extra.as_extra(),
        "version": version,
        "model": {
            "@type": "document",
            "file_name": "dred_weights.bin",
            "mime_type": "application/octet-stream",
            "document": {
                "@type": "file",
                "id": file_id,
                "size": 16,
                "expected_size": 16,
                "local": {
                    "@type": "localFile",
                    "path": local_path,
                    "can_be_downloaded": true,
                    "can_be_deleted": true,
                    "is_downloading_active": false,
                    "is_downloading_completed": completed,
                    "download_offset": 0,
                    "downloaded_prefix_size": if completed { 16 } else { 0 },
                    "downloaded_size": if completed { 16 } else { 0 },
                },
                "remote": {
                    "@type": "remoteFile",
                    "id": "remote-model",
                    "unique_id": "unique-model",
                    "is_uploading_active": false,
                    "is_uploading_completed": true,
                    "uploaded_size": 16,
                }
            }
        }
    })
    .to_string()
}

fn update_file_json(file_id: i32, local_path: &str, active: bool, completed: bool) -> String {
    serde_json::json!({
        "@type": "updateFile",
        "file": {
            "@type": "file",
            "id": file_id,
            "size": 16,
            "expected_size": 16,
            "local": {
                "@type": "localFile",
                "path": local_path,
                "can_be_downloaded": true,
                "can_be_deleted": true,
                "is_downloading_active": active,
                "is_downloading_completed": completed,
                "download_offset": 0,
                "downloaded_prefix_size": if completed { 16 } else { 0 },
                "downloaded_size": if completed { 16 } else { 0 },
            },
            "remote": {
                "@type": "remoteFile",
                "id": "remote-model",
                "unique_id": "unique-model",
                "is_uploading_active": false,
                "is_uploading_completed": true,
                "uploaded_size": 16,
            }
        }
    })
    .to_string()
}

fn sent_of_type(recorder: &RecordingSender, ty: &str) -> Vec<Value> {
    recorder
        .snapshot()
        .into_iter()
        .filter_map(|raw| serde_json::from_str::<Value>(&raw).ok())
        .filter(|val| val.get("@type").and_then(Value::as_str) == Some(ty))
        .collect()
}

#[test]
fn packet_recovery_request_and_envelope_round_trip() {
    let req_id = RequestId(9);
    let raw = get_call_packet_recovery_model(req_id, CALL_PACKET_RECOVERY_MODEL_VERSION);
    let parsed: Value = serde_json::from_str(&raw).expect("valid json");
    assert_eq!(parsed["@type"], "getCallPacketRecoveryModel");
    assert_eq!(parsed["@extra"], req_id.as_extra());
    assert_eq!(parsed["version"], 1);

    let response = packet_recovery_model_json(req_id, 1, 701, "/tmp/dred.bin", true);
    let envelope = parse_envelope(&response).expect("parse callPacketRecoveryModel");
    assert_eq!(envelope.extra, Some(req_id));
    match envelope.payload {
        EnvelopePayload::Calls(CallsPayload::CallPacketRecoveryModel { version, file }) => {
            assert_eq!(version, 1);
            assert_eq!(file.id, FileId(701));
            assert_eq!(file.size, 16);
            assert_eq!(file.usable_path(), Some("/tmp/dred.bin"));
        }
        other => panic!("expected CallPacketRecoveryModel, got {other:?}"),
    }
}

#[test]
fn unsupported_opus_dred_sends_zero_requests() {
    let (dir, mut driver, recorder, sink, seq) = call_driver();
    let mock = MockEngine::new();
    mock.set_supports_opus_dred(false);
    driver.set_call_engine(Box::new(mock));

    ingest_call_json(&mut driver, &seq, &sink, AUTH_READY_JSON);

    assert!(sent_of_type(&recorder, "getCallPacketRecoveryModel").is_empty());
    assert_eq!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Idle
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn supported_opus_dred_already_downloaded_transitions_straight_to_ready() {
    let (dir, mut driver, recorder, sink, seq) = call_driver();
    let mock = MockEngine::new();
    mock.set_supports_opus_dred(true);
    let handle = mock.clone();
    driver.set_call_engine(Box::new(mock));

    ingest_call_json(&mut driver, &seq, &sink, AUTH_READY_JSON);

    let sent = sent_of_type(&recorder, "getCallPacketRecoveryModel");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["version"], 1);
    let request_id = match driver.session.calls.packet_recovery_model {
        PacketRecoveryModelState::Fetching { request } => request,
        ref other => panic!("expected Fetching, got {other:?}"),
    };

    let model_path = dir.join("dred-ready.bin");
    std::fs::write(&model_path, b"opus-dred-weights-v1").unwrap();
    let model_path_str = model_path.to_string_lossy().to_string();

    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &packet_recovery_model_json(request_id, 1, 702, &model_path_str, true),
    );

    assert_eq!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Ready {
            version: 1,
            file_id: FileId(702),
            local_path: model_path.clone(),
        }
    );
    assert!(driver.session.media.files.contains_key(&702));
    assert!(sent_of_type(&recorder, "downloadFile").is_empty());
    assert_eq!(handle.opus_dnn_weights_path(), Some(model_path));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn supported_opus_dred_downloads_file_and_advances_on_update_file() {
    let (dir, mut driver, recorder, sink, seq) = call_driver();
    let mock = MockEngine::new();
    mock.set_supports_opus_dred(true);
    let handle = mock.clone();
    // Authorize BEFORE installing the engine to verify the late-engine path too.
    ingest_call_json(&mut driver, &seq, &sink, AUTH_READY_JSON);
    assert!(sent_of_type(&recorder, "getCallPacketRecoveryModel").is_empty());

    driver.set_call_engine(Box::new(mock));
    let sent = sent_of_type(&recorder, "getCallPacketRecoveryModel");
    assert_eq!(sent.len(), 1);
    let request_id = match driver.session.calls.packet_recovery_model {
        PacketRecoveryModelState::Fetching { request } => request,
        ref other => panic!("expected Fetching, got {other:?}"),
    };

    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &packet_recovery_model_json(request_id, 1, 703, "", false),
    );
    assert_eq!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Downloading {
            version: 1,
            file_id: FileId(703),
        }
    );
    let downloads = sent_of_type(&recorder, "downloadFile");
    assert_eq!(downloads.len(), 1);
    assert_eq!(downloads[0]["file_id"], 703);
    assert_eq!(downloads[0]["priority"], 1);
    assert_eq!(downloads[0]["synchronous"], false);
    assert_eq!(handle.opus_dnn_weights_path(), None);

    let model_path = dir.join("dred-downloaded.bin");
    std::fs::write(&model_path, b"downloaded-weights").unwrap();
    let model_path_str = model_path.to_string_lossy().to_string();
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &update_file_json(703, &model_path_str, false, true),
    );

    assert_eq!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Ready {
            version: 1,
            file_id: FileId(703),
            local_path: model_path.clone(),
        }
    );
    assert_eq!(handle.opus_dnn_weights_path(), Some(model_path));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stale_request_id_dropped_error_transitions_to_failed_and_sign_out_resets() {
    let (dir, mut driver, recorder, sink, seq) = call_driver();
    let mock = MockEngine::new();
    mock.set_supports_opus_dred(true);
    let handle = mock.clone();
    driver.set_call_engine(Box::new(mock));

    ingest_call_json(&mut driver, &seq, &sink, AUTH_READY_JSON);
    let request_id = match driver.session.calls.packet_recovery_model {
        PacketRecoveryModelState::Fetching { request } => request,
        ref other => panic!("expected Fetching, got {other:?}"),
    };

    // Stale answer with a different RequestId is ignored.
    let stale_id = RequestId(request_id.0 + 999);
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &packet_recovery_model_json(stale_id, 1, 704, "/tmp/stale.bin", true),
    );
    assert_eq!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Fetching {
            request: request_id,
        }
    );

    // Matching error transitions cleanly to Failed with no retry loop.
    let err_json = serde_json::json!({
        "@type": "error",
        "@extra": request_id.as_extra(),
        "code": 400,
        "message": "MODEL_UNAVAILABLE",
    })
    .to_string();
    ingest_call_json(&mut driver, &seq, &sink, &err_json);
    assert!(matches!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Failed { ref reason } if !reason.is_empty()
    ));
    assert_eq!(
        sent_of_type(&recorder, "getCallPacketRecoveryModel").len(),
        1
    );

    // Sign-out resets the state machine back to Idle.
    ingest_call_json(&mut driver, &seq, &sink, AUTH_LOGGING_OUT_JSON);
    assert_eq!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Idle
    );
    assert_eq!(handle.opus_dnn_weights_path(), None);

    // Closed also leaves it Idle.
    ingest_call_json(&mut driver, &seq, &sink, AUTH_CLOSED_JSON);
    assert_eq!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Idle
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn download_abort_update_transitions_downloading_to_failed() {
    let (dir, mut driver, _recorder, sink, seq) = call_driver();
    let mock = MockEngine::new();
    mock.set_supports_opus_dred(true);
    driver.set_call_engine(Box::new(mock));

    ingest_call_json(&mut driver, &seq, &sink, AUTH_READY_JSON);
    let request_id = match driver.session.calls.packet_recovery_model {
        PacketRecoveryModelState::Fetching { request } => request,
        ref other => panic!("expected Fetching, got {other:?}"),
    };
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &packet_recovery_model_json(request_id, 1, 705, "", false),
    );
    assert!(matches!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Downloading {
            file_id: FileId(705),
            ..
        }
    ));

    // TDLib reports the file went idle without completing.
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &update_file_json(705, "", false, false),
    );
    assert!(matches!(
        driver.session.calls.packet_recovery_model,
        PacketRecoveryModelState::Failed { .. }
    ));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_to_one_call_connect_passes_downloaded_weights_and_handles_missing_file() {
    let (dir, mut driver, _recorder, sink, seq) = call_driver();
    let mock = MockEngine::new();
    mock.set_supports_opus_dred(true);
    let handle = mock.clone();
    driver.set_call_engine(Box::new(mock));

    ingest_call_json(&mut driver, &seq, &sink, AUTH_READY_JSON);
    let request_id = match driver.session.calls.packet_recovery_model {
        PacketRecoveryModelState::Fetching { request } => request,
        ref other => panic!("expected Fetching, got {other:?}"),
    };

    let model_path = dir.join("dred-call.bin");
    let expected_bytes = b"dred-neural-weights-payload".to_vec();
    std::fs::write(&model_path, &expected_bytes).unwrap();
    let model_path_str = model_path.to_string_lossy().to_string();

    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &packet_recovery_model_json(request_id, 1, 706, &model_path_str, true),
    );

    // Connecting a 1:1 call passes the downloaded weights bytes.
    ingest_call_json(&mut driver, &seq, &sink, READY_CALL_JSON);
    let connects = handle.connects();
    assert_eq!(connects.len(), 1);
    assert_eq!(
        connects[0].1.opus_dnn_weights.as_deref(),
        Some(expected_bytes.as_slice())
    );

    // If the file disappears on disk before a new call connects, fall back to None gracefully.
    std::fs::remove_file(&model_path).unwrap();
    assert_eq!(read_opus_dnn_weights(&model_path), None);
    assert_eq!(read_opus_dnn_weights(&PathBuf::from(&dir)), None);

    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateCall","call":{"@type":"call","id":77,"unique_id":"99","user_id":41,"is_outgoing":true,"is_video":false,"state":{"@type":"callStateDiscarded","reason":{"@type":"callDiscardReasonHungUp"},"need_rating":false,"need_debug_information":false,"need_log":false}}}"#,
    );
    let next_ready = READY_CALL_JSON.replace(r#""id":77"#, r#""id":78"#);
    ingest_call_json(&mut driver, &seq, &sink, &next_ready);
    let connects = handle.connects();
    assert_eq!(connects.len(), 2);
    assert_eq!(connects[1].0, 78);
    assert_eq!(connects[1].1.opus_dnn_weights, None);

    let _ = std::fs::remove_dir_all(&dir);
}
