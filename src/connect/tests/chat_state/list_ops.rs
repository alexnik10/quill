//! Driver tests: mark read, pinned order, recent chats, archive settings and private chats.
use super::*;

#[test]
fn cl1_mark_chat_as_read_sends_view_plus_untoggle() {
    // Slice CL1: "Mark as read" follows Telegram X
    // (`Tdlib.markChatAsRead` with `MessageSourceChatList`) —
    // `viewMessages` over the newest known message reads real
    // unread history, and the manual marked-unread flag is cleared.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateChatIsMarkedAsUnread","chat_id":7,"is_marked_as_unread":true}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();

    let sent = driver.mark_chat_as_read(ChatId(7)).expect("send");
    assert!(sent.is_some(), "something to read");
    let snapshot = recorder.snapshot();
    let view = snapshot
        .iter()
        .find(|j| j.contains("\"viewMessages\""))
        .expect("viewMessages sent");
    let view_value: Value = serde_json::from_str(view).unwrap();
    assert_eq!(view_value["source"]["@type"], "messageSourceChatList");
    assert_eq!(view_value["message_ids"], serde_json::json!([11]));
    assert_eq!(view_value["force_read"], true);
    let untoggle = snapshot
        .iter()
        .find(|j| j.contains("\"toggleChatIsMarkedAsUnread\""))
        .expect("untoggle sent");
    let untoggle_value: Value = serde_json::from_str(untoggle).unwrap();
    assert_eq!(untoggle_value["is_marked_as_unread"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl1_mark_chat_as_read_noop_when_nothing_unread() {
    // Slice CL1: "Mark as read" on a fully-read chat sends nothing
    // (honest noop, like TGX skipping when there is nothing to do).
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    // ready_private_chat seeds unread_count=1; mark it read first.
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateChatReadInbox","chat_id":7,"last_read_inbox_message_id":11,"unread_count":0}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();

    assert_eq!(driver.mark_chat_as_read(ChatId(7)).expect("send"), None);
    assert!(
        recorder
            .snapshot()
            .iter()
            .all(|j| !j.contains("viewMessages") && !j.contains("toggleChatIsMarkedAsUnread")),
        "noop must not send read requests"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_set_pinned_chat_order_sends_full_list_and_rolls_back() {
    // Slice CL2: the pin drag reorder sends the full reordered id
    // list via `setPinnedChats` (TGX `ChatsAdapter.movePinnedChat`
    // semantics), applies optimistically, and restores the old
    // order on refusal.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateNewChat","chat":{"id":9,"title":"Bob","type":{"@type":"chatTypePrivate","user_id":9},"unread_count":0}}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    for (id, order) in [(7i64, 300i64), (9, 200)] {
        let chat = driver.session.chats.get_mut(&id).expect("chat");
        chat.main.get_or_insert_with(Default::default);
        chat.main.get_or_insert_with(Default::default).is_pinned = true;
        chat.main.get_or_insert_with(Default::default).order = order;
    }

    let sent = driver
        .set_pinned_chat_order(false, vec![9, 7])
        .expect("send");
    assert!(sent.is_some(), "order actually changed");
    let snapshot = recorder.snapshot();
    let set_pinned = snapshot
        .iter()
        .find(|j| j.contains("\"setPinnedChats\""))
        .expect("setPinnedChats sent");
    let set_pinned_value: Value = serde_json::from_str(set_pinned).unwrap();
    assert_eq!(set_pinned_value["chat_list"]["@type"], "chatListMain");
    assert_eq!(set_pinned_value["chat_ids"], serde_json::json!([9, 7]));
    // Optimistic: the model order flipped before the answer.
    assert_eq!(driver.session.chats.get(&9).expect("chat").order(), 300);
    assert_eq!(driver.session.chats.get(&7).expect("chat").order(), 200);

    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"error","@extra":"{}","code":400,"message":"CHAT_NOT_MODIFIED"}}"#,
                    sent.unwrap().0
                ),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(driver.session.chats.get(&7).expect("chat").order(), 300);
    assert_eq!(driver.session.chats.get(&9).expect("chat").order(), 200);
    assert_eq!(
        driver.session.chats_state.chat_action_error.last(),
        Some("could not reorder pinned chats (error 400)")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_set_pinned_chat_order_id_mismatch_is_noop() {
    // Slice CL2: a drag order whose id set doesn't match the
    // current pins sends nothing — `setPinnedChats` requires the
    // complete list.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    let chat = driver.session.chats.get_mut(&7).expect("chat");
    chat.main.get_or_insert_with(Default::default);
    chat.main.get_or_insert_with(Default::default).is_pinned = true;

    assert_eq!(
        driver
            .set_pinned_chat_order(false, vec![7, 999])
            .expect("send"),
        None
    );
    assert!(
        recorder
            .snapshot()
            .iter()
            .all(|j| !j.contains("setPinnedChats")),
        "mismatched order must not send"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_mark_all_chats_as_read_sends_read_chat_list() {
    // Slice CL2: \"Mark all as read\" sends `readChatList`; badges
    // clear via the server updates, nothing is faked locally.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver
        .session
        .chats
        .get_mut(&7)
        .expect("chat")
        .main
        .get_or_insert_with(Default::default);

    let sent = driver.mark_all_chats_as_read(false).expect("send");
    assert!(sent.is_some(), "chat 7 is unread");
    let snapshot = recorder.snapshot();
    let read_list = snapshot
        .iter()
        .find(|j| j.contains("\"readChatList\""))
        .expect("readChatList sent");
    let read_list_value: Value = serde_json::from_str(read_list).unwrap();
    assert_eq!(read_list_value["chat_list"]["@type"], "chatListMain");
    // Second call while the first is in flight is a no-op.
    assert_eq!(driver.mark_all_chats_as_read(false).expect("send"), None);
    assert_eq!(
        snapshot
            .iter()
            .filter(|j| j.contains("\"readChatList\""))
            .count(),
        1
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_mark_all_chats_as_read_noop_when_all_read() {
    // Slice CL2: no unread chats means no `readChatList` — honest
    // no-op.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    let chat = driver.session.chats.get_mut(&7).expect("chat");
    chat.main.get_or_insert_with(Default::default);
    chat.unread_count = 0;

    assert_eq!(driver.mark_all_chats_as_read(false).expect("send"), None);
    assert!(
        recorder
            .snapshot()
            .iter()
            .all(|j| !j.contains("readChatList")),
        "all-read must not send"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_clear_recently_found_chats_optimistic_clear() {
    // Slice CL2: \"Clear recents\" sends `clearRecentlyFoundChats`
    // and clears the local empty-search recents immediately (TGX
    // `SearchManager` clears locally too).
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver.session.search.search.surface = crate::state::SearchSurface::Recents;
    driver.session.search.search.chat_ids = vec![ChatId(7)];

    let sent = driver.clear_recently_found_chats().expect("send");
    assert!(sent.is_some(), "recents were non-empty");
    assert!(
        recorder
            .snapshot()
            .iter()
            .any(|j| j.contains("\"clearRecentlyFoundChats\"")),
        "clearRecentlyFoundChats sent"
    );
    assert!(driver.session.search.search.chat_ids.is_empty());
    // A refusal surfaces — the next recents fetch restores truth.
    driver
        .ingest(
            copy_and_parse(
                &format!(
                    r#"{{"@type":"error","@extra":"{}","code":500,"message":"CLEAR_FAILED"}}"#,
                    sent.unwrap().0
                ),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(
        driver.session.chats_state.chat_action_error.last(),
        Some("could not clear recent searches (error 500)")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_archive_chat_list_settings_fetch_and_set() {
    // Slice CL2: `getArchiveChatListSettings` fills the session
    // cache; a toggle sends `setArchiveChatListSettings` with the
    // three schema fields and flips optimistically.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);

    let sent = driver.fetch_archive_chat_list_settings().expect("send");
    assert!(sent.is_some(), "settings not fetched yet");
    assert!(
        recorder
            .snapshot()
            .iter()
            .any(|j| j.contains("\"getArchiveChatListSettings\"")),
        "getArchiveChatListSettings sent"
    );
    driver
            .ingest(
                copy_and_parse(
                    &format!(
                        r#"{{"@type":"archiveChatListSettings","@extra":"{}","archive_and_mute_new_chats_from_unknown_users":true,"keep_unmuted_chats_archived":false,"keep_chats_from_folders_archived":true}}"#,
                        sent.unwrap().0
                    ),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    assert!(
        driver
            .session
            .chat_list
            .archive_chat_list_settings()
            .is_some()
    );
    assert!(!driver.session.chat_list.archive_settings_loading());

    let mut next = driver
        .session
        .chat_list
        .archive_chat_list_settings()
        .expect("fetched");
    next.keep_unmuted_chats_archived = true;
    let sent = driver.set_archive_chat_list_settings(next).expect("send");
    assert!(sent.is_some(), "a field actually changed");
    let snapshot = recorder.snapshot();
    let set = snapshot
        .iter()
        .find(|j| j.contains("\"setArchiveChatListSettings\""))
        .expect("setArchiveChatListSettings sent");
    let set_value: Value = serde_json::from_str(set).unwrap();
    assert_eq!(set_value["settings"]["keep_unmuted_chats_archived"], true);
    assert!(
        driver
            .session
            .chat_list
            .archive_chat_list_settings()
            .expect("cached")
            .keep_unmuted_chats_archived,
        "optimistic flip applied"
    );
    driver
            .ingest(
                copy_and_parse(
                    &format!(
                        r#"{{"@type":"error","@extra":"{}","code":400,"message":"ARCHIVE_SETTINGS_INVALID"}}"#,
                        sent.unwrap().0
                    ),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    assert!(
        !driver
            .session
            .chat_list
            .archive_chat_list_settings()
            .expect("cached")
            .keep_unmuted_chats_archived,
        "refusal restored the old settings"
    );
    assert_eq!(
        driver.session.chats_state.chat_action_error.last(),
        Some("could not save archive settings (error 400)")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_create_private_chat_answer_opens_through_select_chat() {
    // Slice CL2: the `createPrivateChat` answer is a bare `chat`
    // object (schema 1.8.67, line 13312), parsed as `UpdateNewChat`.
    // The driver opens it through the normal `select_chat` flow —
    // `openChat` + history — never by poking `session.open_chat`.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver.session.my_user_id = Some(777);

    let extra = driver
        .create_private_chat_with_self()
        .expect("send")
        .expect("request sent");
    assert!(
        recorder
            .snapshot()
            .iter()
            .any(|j| j.contains("\"createPrivateChat\"")),
        "createPrivateChat sent"
    );
    driver
            .ingest(
                copy_and_parse(
                    &format!(
                        r#"{{"@type":"chat","@extra":"{}","id":777001,"title":"Saved Messages","type":{{"@type":"chatTypePrivate","user_id":777}},"unread_count":0}}"#,
                        extra.0
                    ),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    assert_eq!(driver.session.open_chat_id(), Some(ChatId(777001)));
    assert!(
        driver.session.chats.contains_key(&777001),
        "created chat inserted into the model"
    );
    let snapshot = recorder.snapshot();
    assert!(
        snapshot.iter().any(|j| {
            let v: Value = serde_json::from_str(j).unwrap();
            v["@type"] == "openChat" && v["chat_id"] == 777001
        }),
        "openChat sent for the created chat"
    );
    assert!(
        snapshot.iter().any(|j| {
            let v: Value = serde_json::from_str(j).unwrap();
            v["@type"] == "getChatHistory" && v["chat_id"] == 777001
        }),
        "history requested for the created chat"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl2_create_private_chat_refusal_opens_nothing() {
    // Slice CL2: a refused `createPrivateChat` must not open
    // anything — the refusal surfaces on the chat-action error
    // line instead of silently doing nothing.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver.session.my_user_id = Some(777);

    let extra = driver
        .create_private_chat_with_self()
        .expect("send")
        .expect("request sent");
    driver
            .ingest(
                copy_and_parse(
                    &format!(
                        r#"{{"@type":"error","@extra":"{}","code":400,"message":"CHAT_CREATE_FAILED"}}"#,
                        extra.0
                    ),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    assert_eq!(
        driver.session.open_chat_id(),
        None,
        "nothing opened on refusal"
    );
    assert_eq!(
        driver.session.chats_state.chat_action_error.last(),
        Some("could not open Saved Messages (error 400)")
    );
    assert!(
        !recorder
            .snapshot()
            .iter()
            .any(|j| j.contains("\"openChat\"")),
        "no openChat sent on refusal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r2_35_create_private_chat_is_deduped_by_user_not_by_purpose() {
    // A creation for another user in flight must not swallow the Saved
    // Messages request; only a second request for the same user is deduped.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver.session.my_user_id = Some(777);

    let other = driver
        .create_private_chat_for(555)
        .expect("send")
        .expect("request sent");
    let own = driver
        .create_private_chat_with_self()
        .expect("send")
        .expect("the own chat is asked while another user's is in flight");
    assert_ne!(other, own);
    assert!(
        driver.create_private_chat_for(555).expect("send").is_none(),
        "the same user is not asked twice"
    );
    assert!(
        driver
            .create_private_chat_with_self()
            .expect("send")
            .is_none(),
        "the own chat is not asked twice"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cl1_remove_chat_from_list_sends_delete_history() {
    // Slice CL1: chat-list "Delete chat" is `deleteChatHistory`
    // with `remove_from_chat_list: true` (Telegram X
    // `Tdlib.deleteChat`), never the destructive `deleteChat`.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
    driver
            .ingest(
                copy_and_parse(
                    r#"{"@type":"updateNewChat","chat":{"id":9,"title":"Old","type":{"@type":"chatTypePrivate","user_id":9},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":false}}"#,
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();

    driver
        .remove_chat_from_list(ChatId(9), false)
        .expect("send")
        .expect("removable");
    let delete = recorder
        .snapshot()
        .into_iter()
        .find(|j| j.contains("deleteChatHistory"))
        .expect("deleteChatHistory sent");
    let value: Value = serde_json::from_str(&delete).unwrap();
    assert_eq!(value["@type"], "deleteChatHistory");
    assert_eq!(value["chat_id"], 9);
    assert_eq!(value["remove_from_chat_list"], true);
    assert_eq!(value["revoke"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_chat_from_list_honors_and_clamps_revoke_across_chat_kinds() {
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
        r#"{"@type":"updateUser","user":{"id":1,"first_name":"Self","is_bot":false,"is_support":false,"type":{"@type":"userTypeRegular"}}}"#,
        r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"1"}}"#,
        r#"{"@type":"updateUser","user":{"id":2,"first_name":"Bob","is_bot":false,"is_support":false,"type":{"@type":"userTypeRegular"}}}"#,
        r#"{"@type":"updateUser","user":{"id":3,"first_name":"Bot","is_bot":true,"is_support":false,"type":{"@type":"userTypeBot"}}}"#,
        r#"{"@type":"updateUser","user":{"id":4,"first_name":"Support","is_bot":true,"is_support":true,"type":{"@type":"userTypeBot"}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":1,"title":"Saved Messages","type":{"@type":"chatTypePrivate","user_id":1},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":2,"title":"Bob","type":{"@type":"chatTypePrivate","user_id":2},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":3,"title":"Helper Bot","type":{"@type":"chatTypePrivate","user_id":3},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":4,"title":"Telegram Support","type":{"@type":"chatTypePrivate","user_id":4},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":5,"title":"OnlyAll","type":{"@type":"chatTypePrivate","user_id":5},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":6,"title":"SelfOnly","type":{"@type":"chatTypePrivate","user_id":6},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":false}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":701,"title":"SecretReady","type":{"@type":"chatTypeSecret","secret_chat_id":7,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":7,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":702,"title":"SecretClosed","type":{"@type":"chatTypeSecret","secret_chat_id":8,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":false}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":8,"user_id":2,"state":{"@type":"secretChatStateClosed"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-20,"title":"BasicGroup","type":{"@type":"chatTypeBasicGroup","basic_group_id":20},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":true}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    }

    let last_delete = |recorder: &ViewCtlSender| -> Value {
        recorder
            .snapshot()
            .into_iter()
            .rev()
            .filter_map(|j| serde_json::from_str::<Value>(&j).ok())
            .find(|v| v["@type"] == "deleteChatHistory")
            .expect("deleteChatHistory sent")
    };

    // Private chat with both flags honors revoke=true and revoke=false.
    let req = driver
        .remove_chat_from_list(ChatId(2), true)
        .unwrap()
        .unwrap();
    let v = last_delete(&recorder);
    assert_eq!(v["chat_id"], 2);
    assert_eq!(v["remove_from_chat_list"], true);
    assert_eq!(v["revoke"], true);
    driver
        .ingest(
            copy_and_parse(
                &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, req.as_extra()),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    driver
        .remove_chat_from_list(ChatId(2), false)
        .unwrap()
        .unwrap();
    assert_eq!(last_delete(&recorder)["revoke"], false);

    // Saved Messages, regular bot, self-only private, closed secret, and basic group clamp to false.
    for id in [1, 3, 6, 702, -20] {
        driver
            .remove_chat_from_list(ChatId(id), true)
            .unwrap()
            .unwrap();
        let v = last_delete(&recorder);
        assert_eq!(v["chat_id"], id);
        assert_eq!(v["remove_from_chat_list"], true);
        assert_eq!(v["revoke"], false, "chat {id} must clamp revoke to false");
    }

    // Support bot, all-only private, and ready secret chat allow/force revoke=true.
    for (id, arg) in [(4, true), (5, false), (701, true)] {
        driver
            .remove_chat_from_list(ChatId(id), arg)
            .unwrap()
            .unwrap();
        let v = last_delete(&recorder);
        assert_eq!(v["chat_id"], id);
        assert_eq!(v["remove_from_chat_list"], true);
        assert_eq!(v["revoke"], true, "chat {id} should send revoke=true");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_chat_from_list_secret_chat_sequences_close_and_revoke() {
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
        r#"{"@type":"updateUser","user":{"id":2,"first_name":"Bob","is_bot":false,"is_support":false,"type":{"@type":"userTypeRegular"}}}"#,
        // Real TDLib flags (MessagesManager::can_delete_dialog): active secret chats report
        // (only_for_self: false, for_all: true); closed ones report (true, false).
        // Cover both updateNewChat-before-updateSecretChat (801/802) and
        // updateSecretChat-before-updateNewChat (803/805/806), outbound and inbound.
        r#"{"@type":"updateNewChat","chat":{"id":801,"title":"SecretReadyRevoke","type":{"@type":"chatTypeSecret","secret_chat_id":81,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":81,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":802,"title":"SecretReadySelf","type":{"@type":"chatTypeSecret","secret_chat_id":82,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":82,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":false,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":83,"user_id":2,"state":{"@type":"secretChatStatePending"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":803,"title":"SecretPending","type":{"@type":"chatTypeSecret","secret_chat_id":83,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":804,"title":"SecretClosed","type":{"@type":"chatTypeSecret","secret_chat_id":84,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":false}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":84,"user_id":2,"state":{"@type":"secretChatStateClosed"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":85,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":805,"title":"SecretReadyBefore","type":{"@type":"chatTypeSecret","secret_chat_id":85,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateSecretChat","secret_chat":{"id":86,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"chat","id":806,"title":"SecretCreated","type":{"@type":"chatTypeSecret","secret_chat_id":86,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}"#,
        r#"{"@type":"updateNewChat","chat":{"id":807,"title":"SecretUnknown","type":{"@type":"chatTypeSecret","secret_chat_id":87,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    }

    let sent_after = |recorder: &ViewCtlSender, start: usize| -> Vec<Value> {
        recorder
            .snapshot()
            .into_iter()
            .skip(start)
            .filter_map(|j| serde_json::from_str::<Value>(&j).ok())
            .collect()
    };

    // 1. Ready + revoke=true: deleteChatHistory(remove=true, revoke=true) FIRST, then closeSecretChat.
    let start = recorder.snapshot().len();
    let req1 = driver
        .remove_chat_from_list(ChatId(801), true)
        .unwrap()
        .unwrap();
    let batch1 = sent_after(&recorder, start);
    assert_eq!(batch1.len(), 1);
    assert_eq!(batch1[0]["@type"], "deleteChatHistory");
    assert_eq!(batch1[0]["chat_id"], 801);
    assert_eq!(batch1[0]["remove_from_chat_list"], true);
    assert_eq!(batch1[0]["revoke"], true);
    driver
        .ingest(
            copy_and_parse(
                &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, req1.as_extra()),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let batch1_after = sent_after(&recorder, start + 1);
    assert_eq!(batch1_after.len(), 1);
    assert_eq!(batch1_after[0]["@type"], "closeSecretChat");
    assert_eq!(batch1_after[0]["secret_chat_id"], 81);

    // 2. Ready + revoke=false: closeSecretChat FIRST, then deleteChatHistory(remove=true, revoke=false).
    let start = recorder.snapshot().len();
    let req2 = driver
        .remove_chat_from_list(ChatId(802), false)
        .unwrap()
        .unwrap();
    let batch2 = sent_after(&recorder, start);
    assert_eq!(batch2.len(), 1);
    assert_eq!(batch2[0]["@type"], "closeSecretChat");
    assert_eq!(batch2[0]["secret_chat_id"], 82);
    driver
        .ingest(
            copy_and_parse(
                &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, req2.as_extra()),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let batch2_after = sent_after(&recorder, start + 1);
    assert_eq!(batch2_after.len(), 1);
    assert_eq!(batch2_after[0]["@type"], "deleteChatHistory");
    assert_eq!(batch2_after[0]["chat_id"], 802);
    assert_eq!(batch2_after[0]["remove_from_chat_list"], true);
    assert_eq!(batch2_after[0]["revoke"], false);

    // 3. Pending + revoke=true: clamps revoke to false; closeSecretChat FIRST, then deleteChatHistory.
    let start = recorder.snapshot().len();
    let req3 = driver
        .remove_chat_from_list(ChatId(803), true)
        .unwrap()
        .unwrap();
    let batch3 = sent_after(&recorder, start);
    assert_eq!(batch3.len(), 1);
    assert_eq!(batch3[0]["@type"], "closeSecretChat");
    assert_eq!(batch3[0]["secret_chat_id"], 83);
    driver
        .ingest(
            copy_and_parse(
                &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, req3.as_extra()),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let batch3_after = sent_after(&recorder, start + 1);
    assert_eq!(batch3_after.len(), 1);
    assert_eq!(batch3_after[0]["@type"], "deleteChatHistory");
    assert_eq!(batch3_after[0]["chat_id"], 803);
    assert_eq!(batch3_after[0]["revoke"], false);

    // 4. Closed + revoke=true: clamps revoke to false; deleteChatHistory directly (no closeSecretChat).
    let start = recorder.snapshot().len();
    driver
        .remove_chat_from_list(ChatId(804), true)
        .unwrap()
        .unwrap();
    let batch4 = sent_after(&recorder, start);
    assert_eq!(batch4.len(), 1);
    assert_eq!(batch4[0]["@type"], "deleteChatHistory");
    assert_eq!(batch4[0]["chat_id"], 804);
    assert_eq!(batch4[0]["remove_from_chat_list"], true);
    assert_eq!(batch4[0]["revoke"], false);

    // 5. Ready (updateSecretChat before updateNewChat) & 6. Ready (@type: "chat"):
    // both offer Revoke::Choose and send deleteChatHistory(remove=true, revoke=true) first.
    for (chat_id, secret_chat_id) in [(805, 85), (806, 86)] {
        let plan = driver
            .session
            .chats
            .get(&chat_id)
            .and_then(|c| driver.session.delete_chat_plan(c));
        assert_eq!(
            plan,
            Some(crate::clear_history::DeleteChatPlan {
                target: crate::clear_history::DeleteChatTarget::Private,
                revoke: crate::clear_history::Revoke::Choose,
            }),
            "chat {chat_id} must offer Revoke::Choose"
        );
        let start = recorder.snapshot().len();
        let req = driver
            .remove_chat_from_list(ChatId(chat_id), true)
            .unwrap()
            .unwrap();
        let first = sent_after(&recorder, start);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0]["@type"], "deleteChatHistory");
        assert_eq!(first[0]["chat_id"], chat_id);
        assert_eq!(first[0]["remove_from_chat_list"], true);
        assert_eq!(first[0]["revoke"], true);
        driver
            .ingest(
                copy_and_parse(
                    &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, req.as_extra()),
                    &seq,
                    &dyn_sink,
                )
                .unwrap(),
            )
            .unwrap();
        let second = sent_after(&recorder, start + 1);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0]["@type"], "closeSecretChat");
        assert_eq!(second[0]["secret_chat_id"], secret_chat_id);
    }

    // 7. Unknown secret state (secret_state: None, active TDLib flags): clamps revoke to false;
    // closeSecretChat FIRST, then deleteChatHistory(remove=true, revoke=false).
    let start = recorder.snapshot().len();
    let req7 = driver
        .remove_chat_from_list(ChatId(807), true)
        .unwrap()
        .unwrap();
    let batch7 = sent_after(&recorder, start);
    assert_eq!(batch7.len(), 1);
    assert_eq!(batch7[0]["@type"], "closeSecretChat");
    assert_eq!(batch7[0]["secret_chat_id"], 87);
    driver
        .ingest(
            copy_and_parse(
                &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, req7.as_extra()),
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let batch7_after = sent_after(&recorder, start + 1);
    assert_eq!(batch7_after.len(), 1);
    assert_eq!(batch7_after[0]["@type"], "deleteChatHistory");
    assert_eq!(batch7_after[0]["chat_id"], 807);
    assert_eq!(batch7_after[0]["revoke"], false);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_closed_secret_chat_disables_sending_and_normalizes_delete_flags() {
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
        r#"{"@type":"updateSecretChat","secret_chat":{"id":91,"user_id":2,"state":{"@type":"secretChatStateReady"},"is_outbound":true,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":901,"title":"SecretLive","type":{"@type":"chatTypeSecret","secret_chat_id":91,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        // Closed arrives BEFORE updateNewChat carrying stale active flags.
        r#"{"@type":"updateSecretChat","secret_chat":{"id":92,"user_id":2,"state":{"@type":"secretChatStateClosed"},"is_outbound":false,"key_hash":"","layer":144}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":902,"title":"SecretAlreadyClosed","type":{"@type":"chatTypeSecret","secret_chat_id":92,"user_id":2},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    }
    assert!(driver.session.chats.get(&901).unwrap().can_post());

    // Remote peer deletes/closes chat 901: TDLib sends updateSecretChat(Closed)
    // without re-sending updateNewChat.
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateSecretChat","secret_chat":{"id":91,"user_id":2,"state":{"@type":"secretChatStateClosed"},"is_outbound":true,"key_hash":"","layer":144}}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();

    for id in [901, 902] {
        let chat = driver.session.chats.get(&id).unwrap();
        assert_eq!(
            chat.secret_state,
            Some(crate::telegram::envelope::SecretChatState::Closed)
        );
        assert!(!chat.can_post(), "closed secret chat {id} cannot post");
        assert!(chat.can_be_deleted_only_for_self);
        assert!(!chat.can_be_deleted_for_all_users);
        assert_eq!(
            chat.sidebar_line(),
            crate::state::SidebarLine::Text("Secret chat closed".into())
        );
        assert_eq!(
            driver.session.delete_chat_plan(chat),
            Some(crate::clear_history::DeleteChatPlan {
                target: crate::clear_history::DeleteChatTarget::Private,
                revoke: crate::clear_history::Revoke::Fixed(false),
            })
        );
        assert_eq!(
            crate::clear_history::plan(chat, false).map(|p| p.revoke),
            Some(crate::clear_history::Revoke::Fixed(false))
        );
    }

    // All send paths refuse to send into the closed secret chat.
    let place = driver.send_place(ChatId(901));
    let snap = crate::composer::ComposerSnapshot::capture(
        ChatId(901),
        driver.session.view_generation,
        "hi",
    );
    assert!(driver.send_text_snapshot(&snap).is_err());
    assert!(
        driver
            .send_sticker_to(
                ChatId(901),
                &place,
                crate::telegram::requests::StickerSend {
                    file_id: crate::ids::FileId(1),
                    width: 512,
                    height: 512,
                    emoji: "",
                    thumb: None,
                    reply_to: None,
                    topic_id: None,
                },
            )
            .is_err()
    );
    assert!(
        driver
            .send_animation_to(
                ChatId(901),
                &place,
                crate::telegram::requests::AnimationSend {
                    file_id: crate::ids::FileId(1),
                    duration: 1,
                    width: 100,
                    height: 100,
                    reply_to: None,
                    topic_id: None,
                },
            )
            .is_err()
    );
    // Deleting the closed chat removes locally without calling closeSecretChat again.
    let start = recorder.snapshot().len();
    driver
        .remove_chat_from_list(ChatId(901), true)
        .unwrap()
        .unwrap();
    let sent: Vec<Value> = recorder
        .snapshot()
        .into_iter()
        .skip(start)
        .filter_map(|j| serde_json::from_str::<Value>(&j).ok())
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["@type"], "deleteChatHistory");
    assert_eq!(sent[0]["chat_id"], 901);
    assert_eq!(sent[0]["remove_from_chat_list"], true);
    assert_eq!(sent[0]["revoke"], false);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn delete_chat_and_leave_channel_send_expected_requests() {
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
        r#"{"@type":"updateNewChat","chat":{"id":-100,"title":"OwnedChannel","type":{"@type":"chatTypeSupergroup","supergroup_id":100,"is_channel":true},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":true}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-101,"title":"MemberGroup","type":{"@type":"chatTypeSupergroup","supergroup_id":101,"is_channel":false},"unread_count":0,"can_be_deleted_only_for_self":false,"can_be_deleted_for_all_users":false}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    }

    driver.delete_chat(ChatId(-100)).unwrap().unwrap();
    driver.leave_channel(ChatId(-101)).unwrap();
    let sent: Vec<Value> = recorder
        .snapshot()
        .into_iter()
        .filter_map(|j| serde_json::from_str(&j).ok())
        .collect();
    assert!(
        sent.iter()
            .any(|v| v["@type"] == "deleteChat" && v["chat_id"] == -100)
    );
    assert!(
        sent.iter()
            .any(|v| v["@type"] == "leaveChat" && v["chat_id"] == -101)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn delete_and_leave_a_basic_group_leaves_then_deletes_the_history() {
    // tdesktop `ApiWrap::deleteConversation` and Telegram X
    // `Tdlib.deleteChat`: leave the basic group first, then delete the
    // history with `remove_from_chat_list`, whether leaving worked or not.
    for leave_answer in [
        r#"{"@type":"ok","@extra":"EXTRA"}"#,
        r#"{"@type":"error","@extra":"EXTRA","code":400,"message":"USER_NOT_PARTICIPANT"}"#,
    ] {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink = Arc::new(MemorySink::new());
        let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
        let recorder = ViewCtlSender::new();
        let session = Session::new(AccountKey::primary(), dyn_sink.clone());
        let mut driver =
            ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
        let seq = AtomicU64::new(0);
        for json in [
            r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
            r#"{"@type":"updateNewChat","chat":{"id":9,"title":"Club","type":{"@type":"chatTypeBasicGroup","basic_group_id":4},"unread_count":0,"can_be_deleted_only_for_self":true,"can_be_deleted_for_all_users":false}}"#,
        ] {
            driver
                .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
                .unwrap();
        }

        let extra = driver
            .delete_and_leave_basic_group(ChatId(9))
            .expect("send")
            .expect("sent");
        let sent_types = |recorder: &ViewCtlSender| -> Vec<String> {
            recorder
                .snapshot()
                .iter()
                .filter_map(|j| serde_json::from_str::<Value>(j).ok())
                .filter_map(|v| v["@type"].as_str().map(str::to_string))
                .filter(|t| t == "leaveChat" || t == "deleteChatHistory")
                .collect()
        };
        assert_eq!(
            sent_types(&recorder),
            ["leaveChat"],
            "the history is not deleted before the leave answers"
        );
        let answer = leave_answer.replace("EXTRA", &extra.0.to_string());
        driver
            .ingest(copy_and_parse(&answer, &seq, &dyn_sink).unwrap())
            .unwrap();
        assert_eq!(sent_types(&recorder), ["leaveChat", "deleteChatHistory"]);
        let delete = recorder
            .snapshot()
            .into_iter()
            .find(|j| j.contains("deleteChatHistory"))
            .expect("deleteChatHistory sent");
        let value: Value = serde_json::from_str(&delete).unwrap();
        assert_eq!(value["chat_id"], 9);
        assert_eq!(value["remove_from_chat_list"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn mark_chat_as_read_works_after_the_history_was_dropped() {
    // A closed chat's history can be dropped (`state::history_prune`): the
    // chat summary's last message is what the read marker views then.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    if let Some(chat) = driver.session.chats.get_mut(&7) {
        chat.last = Some(crate::state::LastPreview::plain(
            "",
            crate::state::ChatLastMessage {
                id: MessageId(11),
                date: 0,
                is_outgoing: false,
                sender: None,
                send_state: Default::default(),
            },
        ));
    }
    driver.session.histories.remove(&7);

    let sent = driver.mark_chat_as_read(ChatId(7)).expect("send");
    assert!(sent.is_some(), "the unread chat is marked read");
    let view = recorder
        .snapshot()
        .into_iter()
        .find(|j| j.contains("\"viewMessages\""))
        .expect("viewMessages sent");
    let view_value: Value = serde_json::from_str(&view).unwrap();
    assert_eq!(view_value["message_ids"], serde_json::json!([11]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_reply_bar_fetches_a_target_that_left_memory() {
    // A reply aimed at a message older than the kept tail of a closed chat
    // (or restored with a draft): `getMessage` is sent once, and the answer
    // is kept beside the history so the bar shows the real message.
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    assert!(
        driver
            .session
            .reply_target(ChatId(7), MessageId(5))
            .is_none()
    );

    assert!(
        driver
            .fetch_composer_reply_target(ChatId(7), MessageId(5))
            .expect("send")
    );
    assert!(
        !driver
            .fetch_composer_reply_target(ChatId(7), MessageId(5))
            .expect("no second send"),
        "asked once"
    );
    let request = recorder
        .snapshot()
        .into_iter()
        .find(|j| j.contains("\"getMessage\""))
        .expect("getMessage sent");
    let request: Value = serde_json::from_str(&request).unwrap();
    assert_eq!(request["chat_id"], 7);
    assert_eq!(request["message_id"], 5);
    let extra = request["@extra"].as_str().unwrap().to_string();

    let answer = format!(
        r#"{{"@type":"message","@extra":"{extra}","id":5,"chat_id":7,"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"the old one","entities":[]}}}}}}"#
    );
    driver
        .ingest(copy_and_parse(&answer, &seq, &dyn_sink).unwrap())
        .unwrap();
    let found = driver
        .session
        .reply_target(ChatId(7), MessageId(5))
        .expect("the fetched message backs the bar");
    assert_eq!(
        crate::state::effective_preview(found),
        "the old one",
        "the bar reads the real text"
    );
    assert!(
        !driver
            .session
            .histories
            .get(&7)
            .is_some_and(|history| history.messages.contains_key(&5)),
        "a lone old row never enters the contiguous window"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pin_counts_for_the_next_chats_limit_check_as_soon_as_it_is_sent() {
    // The UI's pin-limit pre-check counts pinned chats in the session; a
    // bulk Pin sends one request per chat, so each must see the ones
    // before it without waiting for their answers (sweep 08-073).
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateNewChat","chat":{"id":8,"title":"Bob","type":{"@type":"chatTypePrivate","user_id":8},"unread_count":0}}"#,
                &seq,
                &dyn_sink,
            )
            .unwrap(),
        )
        .unwrap();
    let pinned = |driver: &ConnectDriver<Arc<ViewCtlSender>>| {
        driver
            .session
            .chats
            .values()
            .filter(|chat| chat.is_pinned())
            .count()
    };
    // Both chats are in the main list, where a pin has a place.
    for id in [7, 8] {
        if let Some(chat) = driver.session.chats.get_mut(&id) {
            chat.main.get_or_insert_with(Default::default);
        }
    }
    driver.toggle_chat_pin(ChatId(7), true).unwrap();
    assert_eq!(pinned(&driver), 1);
    driver.toggle_chat_pin(ChatId(8), true).unwrap();
    assert_eq!(pinned(&driver), 2, "both count before any answer");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r2_35_a_second_window_gets_its_own_bot_thread_request() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = ViewCtlSender::new();
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    ready_private_chat(&mut driver, &seq, &dyn_sink);
    for json in [
        r#"{"@type":"updateUser","user":{"id":41,"first_name":"Bot","type":{"@type":"userTypeBot","has_topics":true,"allows_users_to_create_topics":true,"is_inline":false}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":41,"title":"Bot","type":{"@type":"chatTypePrivate","user_id":41},"unread_count":0}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    }
    let first = driver
        .start_bot_thread(ChatId(41), "New Chat")
        .expect("send")
        .expect("the first window's request");
    let second = driver
        .start_bot_thread(ChatId(41), "New Chat")
        .expect("send")
        .expect("the second window's own request, not a refusal");
    assert_ne!(first, second);
    let _ = std::fs::remove_dir_all(&dir);
}
