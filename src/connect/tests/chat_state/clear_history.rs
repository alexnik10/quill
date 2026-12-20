//! Driver tests: "Clear history" sends `deleteChatHistory` with the revoke
//! flag the confirmation box chose, and keeps the chat in the list.
use super::*;

fn driver_with_chat(
    recorder: &Arc<ViewCtlSender>,
    dir_store: &MemorySecretStore,
) -> (ConnectDriver<Arc<ViewCtlSender>>, std::path::PathBuf) {
    let (dir, prepared) = prepared_tmp(dir_store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    for json in [
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":9,"title":"Old","type":{"@type":"chatTypePrivate","user_id":9},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
    ] {
        let Some(envelope) = copy_and_parse(json, &seq, &dyn_sink) else {
            panic!("fixture does not parse");
        };
        let Ok(_) = driver.ingest(envelope) else {
            panic!("fixture not ingested");
        };
    }
    (driver, dir)
}

fn sent_history_delete(recorder: &Arc<ViewCtlSender>) -> Value {
    let Some(delete) = recorder
        .snapshot()
        .into_iter()
        .find(|j| j.contains("deleteChatHistory"))
    else {
        panic!("deleteChatHistory not sent");
    };
    let Ok(value) = serde_json::from_str(&delete) else {
        panic!("request is not JSON");
    };
    value
}

#[test]
fn clearing_for_the_user_alone_does_not_revoke() {
    let store = MemorySecretStore::new();
    let recorder = ViewCtlSender::new();
    let (mut driver, dir) = driver_with_chat(&recorder, &store);
    assert!(matches!(
        driver.clear_chat_history(ChatId(9), false),
        Ok(Some(_))
    ));
    let value = sent_history_delete(&recorder);
    assert_eq!(value["chat_id"], 9);
    assert_eq!(value["remove_from_chat_list"], false);
    assert_eq!(value["revoke"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_checkbox_clears_for_everyone() {
    let store = MemorySecretStore::new();
    let recorder = ViewCtlSender::new();
    let (mut driver, dir) = driver_with_chat(&recorder, &store);
    assert!(matches!(
        driver.clear_chat_history(ChatId(9), true),
        Ok(Some(_))
    ));
    let value = sent_history_delete(&recorder);
    assert_eq!(value["remove_from_chat_list"], false);
    assert_eq!(value["revoke"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn delete_messages_by_date_enforces_chat_kinds_and_clamps_revoke() {
    let store = MemorySecretStore::new();
    let recorder = ViewCtlSender::new();
    let (mut driver, dir) = driver_with_chat(&recorder, &store);
    let seq = AtomicU64::new(50);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());

    // Inverted date bounds are rejected.
    assert!(
        driver
            .delete_chat_messages_by_date(ChatId(9), 200, 100, false)
            .is_err()
    );

    // Private chat with revoke flag sends `revoke: true`.
    let ok_req = driver
        .delete_chat_messages_by_date(ChatId(9), 1_700_000_000, 1_700_086_399, true)
        .unwrap()
        .unwrap();
    let by_date: Value = recorder
        .snapshot()
        .into_iter()
        .filter_map(|j| serde_json::from_str(&j).ok())
        .find(|v: &Value| v["@type"] == "deleteChatMessagesByDate")
        .expect("deleteChatMessagesByDate sent");
    assert_eq!(by_date["chat_id"], 9);
    assert_eq!(by_date["min_date"], 1_700_000_000);
    assert_eq!(by_date["max_date"], 1_700_086_399);
    assert_eq!(by_date["revoke"], true);

    // Duplicate in-flight for same chat returns Ok(None).
    assert!(matches!(
        driver.delete_chat_messages_by_date(ChatId(9), 1_700_000_000, 1_700_086_399, false),
        Ok(None)
    ));

    // Error surfaces in chat_action_error and clears the in-flight request.
    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"error","@extra":"{}","code":400,"message":"BAD_DATE"}}"#,
                    ok_req.as_extra()
                ),
                &seq,
                &sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert!(!driver.session.chats_state.chat_action_error.is_empty());

    // BasicGroup sends with `revoke: false` even if `revoke = true` was passed.
    for json in [
        r#"{"@type":"updateNewChat","chat":{"id":-10,"title":"Small Group","type":{"@type":"chatTypeBasicGroup","basic_group_id":10},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":999,"title":"Secret","type":{"@type":"chatTypeSecret","secret_chat_id":7,"user_id":9},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-100123,"title":"Super","type":{"@type":"chatTypeSupergroup","supergroup_id":123,"is_channel":false},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":false}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    }
    driver
        .delete_chat_messages_by_date(ChatId(-10), 1_700_000_000, 1_700_086_399, true)
        .unwrap()
        .unwrap();
    let group_req: Value = recorder
        .snapshot()
        .into_iter()
        .rev()
        .filter_map(|j| serde_json::from_str(&j).ok())
        .find(|v: &Value| v["@type"] == "deleteChatMessagesByDate")
        .unwrap();
    assert_eq!(group_req["chat_id"], -10);
    assert_eq!(group_req["revoke"], false);

    // Secret chats and supergroups/channels are refused locally.
    assert!(
        driver
            .delete_chat_messages_by_date(ChatId(999), 1_700_000_000, 1_700_086_399, false)
            .is_err()
    );
    assert!(
        driver
            .delete_chat_messages_by_date(ChatId(-100123), 1_700_000_000, 1_700_086_399, false)
            .is_err()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clear_history_on_secret_chats_follows_tdlib_flags() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    for json in [
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":1,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":101,"title":"SecretReady","type":{"@type":"chatTypeSecret","secret_chat_id":1,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":2,"user_id":2,"state":{"@type":"secretChatStatePending"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":102,"title":"SecretPending","type":{"@type":"chatTypeSecret","secret_chat_id":2,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":3,"user_id":2,"state":{"@type":"secretChatStateClosed"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":103,"title":"SecretClosed","type":{"@type":"chatTypeSecret","secret_chat_id":3,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":false}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    }

    let last_clear = |recorder: &Arc<ViewCtlSender>| -> Value {
        recorder
            .snapshot()
            .into_iter()
            .rev()
            .filter_map(|j| serde_json::from_str::<Value>(&j).ok())
            .find(|v| v["@type"] == "deleteChatHistory")
            .expect("deleteChatHistory sent")
    };

    // Active secret chats (Ready/Pending) have (only_for_self: false, for_all: true),
    // so clear history MUST send revoke=true even if caller passed false (TDLib rejects revoke=false).
    for id in [101, 102] {
        driver
            .clear_chat_history(ChatId(id), false)
            .unwrap()
            .unwrap();
        let v = last_clear(&recorder);
        assert_eq!(v["chat_id"], id);
        assert_eq!(v["remove_from_chat_list"], false);
        assert_eq!(v["revoke"], true, "active secret chat {id} must revoke");
    }

    // Closed secret chat has (only_for_self: true, for_all: false), so clear history clamps to false.
    driver
        .clear_chat_history(ChatId(103), true)
        .unwrap()
        .unwrap();
    let v = last_clear(&recorder);
    assert_eq!(v["chat_id"], 103);
    assert_eq!(v["remove_from_chat_list"], false);
    assert_eq!(v["revoke"], false);

    let _ = std::fs::remove_dir_all(&dir);
}
