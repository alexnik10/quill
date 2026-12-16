//! Connect-driver tests: B10 profile and contact panels.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::ChatId;
use crate::platform::MemorySecretStore;
use crate::state::{ProfileChatsFetch, ProfileChatsKind};
use crate::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn ingest(
    driver: &mut ConnectDriver<Arc<RecordingSender>>,
    json: &str,
    seq: &AtomicU64,
    sink: &Arc<dyn DiagnosticSink>,
) {
    driver
        .ingest(copy_and_parse(json, seq, sink).unwrap())
        .unwrap();
}

#[test]
fn share_contact_sends_input_message_contact_for_a_known_phone() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    ingest(
        &mut driver,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Target","type":{"@type":"chatTypePrivate","user_id":7}}}"#,
        &seq,
        &sink,
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateUser","user":{"id":31,"first_name":"Ada","last_name":"Lovelace","phone_number":"15550131","type":{"@type":"userTypeRegular"}}}"#,
        &seq,
        &sink,
    );
    driver
        .send_contact_message(ChatId(7), 31)
        .expect("contact sent");
    let sent = recorder.snapshot();
    let send = sent
        .iter()
        .find(|j| j.contains(r#""@type":"inputMessageContact""#))
        .expect("inputMessageContact in outbox");
    assert!(send.contains(r#""phone_number":"15550131""#));
    assert!(send.contains(r#""user_id":31"#));
    // A user whose phone is hidden has nothing to share.
    ingest(
        &mut driver,
        r#"{"@type":"updateUser","user":{"id":32,"first_name":"Hidden","last_name":"","phone_number":"","type":{"@type":"userTypeRegular"}}}"#,
        &seq,
        &sink,
    );
    assert!(driver.send_contact_message(ChatId(7), 32).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn profile_lists_are_deduped_and_failures_retry() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    let extra = driver
        .fetch_groups_in_common(31)
        .unwrap()
        .expect("first fetch sends");
    // In flight: no second request.
    assert!(driver.fetch_groups_in_common(31).unwrap().is_none());
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":500,"message":"X"}}"#,
            extra.0
        ),
        &seq,
        &sink,
    );
    assert!(matches!(
        driver
            .session
            .users_state
            .profile_chat_lists
            .get(&(ProfileChatsKind::GroupsInCommon, 31)),
        Some(ProfileChatsFetch::Failed(_))
    ));
    // Failed lists are retried.
    assert!(driver.fetch_groups_in_common(31).unwrap().is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn main_profile_tab_request_goes_out() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    assert!(
        driver
            .set_main_profile_tab(crate::profile_tab::ProfileTab::Files)
            .is_ok()
    );
    let sent = recorder.snapshot();
    assert_eq!(
        sent.iter()
            .filter(
                |j| j.contains(r#""@type":"setMainProfileTab""#) && j.contains("profileTabFiles")
            )
            .count(),
        1
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn supergroup_main_profile_tab_request_updates_state_and_enforces_guards() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    let tab = crate::profile_tab::ProfileTab::Posts;

    let private_chat = ChatId(5);
    ingest(
        &mut driver,
        r#"{"@type":"updateNewChat","chat":{"id":5,"title":"Alice","type":{"@type":"chatTypePrivate","user_id":5}}}"#,
        &seq,
        &sink,
    );
    assert!(
        driver
            .set_supergroup_main_profile_tab(private_chat, tab)
            .is_err()
    );

    let supergroup_chat = ChatId(-1_000_000_000_055);
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{},"title":"Group","type":{{"@type":"chatTypeSupergroup","supergroup_id":55,"is_channel":false}}}}}}"#,
            supergroup_chat.0
        ),
        &seq,
        &sink,
    );
    assert!(
        driver
            .set_supergroup_main_profile_tab(supergroup_chat, tab)
            .is_err()
    );

    let channel_chat = ChatId(-1_000_000_000_056);
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{},"title":"News","type":{{"@type":"chatTypeSupergroup","supergroup_id":56,"is_channel":true}}}}}}"#,
            channel_chat.0
        ),
        &seq,
        &sink,
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateSupergroupFullInfo","supergroup_id":56,"supergroup_full_info":{"description":""}}"#,
        &seq,
        &sink,
    );
    // Without can_change_info administrator right, refused locally.
    assert!(
        driver
            .set_supergroup_main_profile_tab(channel_chat, tab)
            .is_err()
    );

    ingest(
        &mut driver,
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":56,"status":{"@type":"chatMemberStatusCreator","is_anonymous":false,"custom_title":""}}}"#,
        &seq,
        &sink,
    );
    let ok_req = driver
        .set_supergroup_main_profile_tab(channel_chat, tab)
        .unwrap();
    let msg: serde_json::Value = recorder
        .snapshot()
        .iter()
        .filter_map(|j| serde_json::from_str(j).ok())
        .find(|v: &serde_json::Value| v["@type"] == "setSupergroupMainProfileTab")
        .expect("setSupergroupMainProfileTab in outbox");
    assert_eq!(msg["supergroup_id"], 56);
    assert_eq!(msg["main_profile_tab"]["@type"], "profileTabPosts");

    ingest(
        &mut driver,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, ok_req.as_extra()),
        &seq,
        &sink,
    );
    assert_eq!(
        driver.session.supergroup_main_profile_tab(channel_chat),
        Some(tab)
    );

    let err_req = driver
        .set_supergroup_main_profile_tab(channel_chat, crate::profile_tab::ProfileTab::Links)
        .unwrap();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"CHAT_ADMIN_REQUIRED"}}"#,
            err_req.as_extra()
        ),
        &seq,
        &sink,
    );
    assert!(!driver.session.chats_state.chat_action_error.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn birthdate_is_validated_before_sending() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    assert!(driver.set_birthdate(Some((32, 1, None))).is_err());
    assert!(driver.set_birthdate(Some((1, 13, None))).is_err());
    assert!(driver.set_birthdate(Some((9, 10, Some(1990)))).is_ok());
    assert!(driver.set_birthdate(None).is_ok());
    let sent = recorder.snapshot();
    assert_eq!(
        sent.iter()
            .filter(|j| j.contains(r#""@type":"setBirthdate""#))
            .count(),
        2
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn opening_a_similar_channel_tells_tdlib_which_strip_it_came_from() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    driver
        .open_similar_chat(ChatId(13), ChatId(101))
        .expect("sent");
    let sent = recorder.snapshot();
    let request = sent
        .iter()
        .find(|j| j.contains(r#""@type":"openChatSimilarChat""#))
        .expect("openChatSimilarChat in outbox");
    assert!(request.contains(r#""chat_id":13"#));
    assert!(request.contains(r#""opened_chat_id":101"#));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_follow_up_page_that_fails_ends_the_groups_in_common_list() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    driver.session.users_state.profile_chat_lists.insert(
        (ProfileChatsKind::GroupsInCommon, 31),
        ProfileChatsFetch::Loaded {
            ids: vec![-5, -6],
            more: crate::state::MorePage::Idle,
        },
    );
    let extra = driver
        .fetch_more_groups_in_common(31)
        .unwrap()
        .expect("the next page is asked for");
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"Wrong offset_chat_id"}}"#,
            extra.0
        ),
        &seq,
        &sink,
    );
    // The listed groups stay and Load more cannot repeat the failure.
    assert!(matches!(
        driver
            .session
            .users_state
            .profile_chat_lists
            .get(&(ProfileChatsKind::GroupsInCommon, 31)),
        Some(ProfileChatsFetch::Loaded { ids, .. }) if ids.len() == 2
    ));
    assert!(driver.fetch_more_groups_in_common(31).unwrap().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// A list whose send is refused is failed, not absent: the strip that asks
/// for it while drawing sees it as asked and does not send again.
#[test]
fn a_refused_profile_list_send_leaves_the_list_failed() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    recorder.refuse_sends(true);
    assert!(driver.fetch_similar_chats(ChatId(5)).is_err());
    assert!(matches!(
        driver
            .session
            .users_state
            .profile_chat_lists
            .get(&(ProfileChatsKind::SimilarChats, 5)),
        Some(ProfileChatsFetch::Failed(_))
    ));
    recorder.refuse_sends(false);
    assert!(driver.fetch_similar_chats(ChatId(5)).unwrap().is_some());
    let _ = std::fs::remove_dir_all(dir);
}

/// Sweep r3-11, 20-006: a personal-channel list the driver refuses to ask
/// for (chats path inactive) is a failed list, which the picker draws with
/// Retry, not a missing entry drawn as Loading.
#[test]
fn a_refused_personal_chats_ask_is_a_failed_list() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let session = crate::state::Session::new(crate::ids::AccountKey::primary(), sink);
    let mut driver = ConnectDriver::new(session, recorder, test_credentials(), prepared);
    assert!(driver.fetch_suitable_personal_chats().is_err());
    assert!(matches!(
        driver
            .session
            .users_state
            .profile_chat_lists
            .get(&(ProfileChatsKind::SuitablePersonalChats, 0)),
        Some(ProfileChatsFetch::Failed(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn suggest_user_birthdate_validates_eligibility_dates_and_errors() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    driver.session.my_user_id = Some(1);
    ingest(
        &mut driver,
        r#"{"@type":"updateUser","user":{"id":1,"first_name":"Me","type":{"@type":"userTypeRegular"}}}"#,
        &seq,
        &sink,
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateUser","user":{"id":71,"first_name":"Ada","type":{"@type":"userTypeRegular"}}}"#,
        &seq,
        &sink,
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateUserFullInfo","user_id":71,"user_full_info":{"bio":null,"birthdate":null}}"#,
        &seq,
        &sink,
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateUser","user":{"id":72,"first_name":"Bot","type":{"@type":"userTypeBot"}}}"#,
        &seq,
        &sink,
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateUserFullInfo","user_id":72,"user_full_info":{"bio":null,"birthdate":null}}"#,
        &seq,
        &sink,
    );

    assert!(driver.suggest_user_birthdate(1, (10, 5, None)).is_err());
    assert!(driver.suggest_user_birthdate(72, (10, 5, None)).is_err());
    assert!(driver.suggest_user_birthdate(71, (32, 5, None)).is_err());
    assert!(driver.suggest_user_birthdate(71, (10, 13, None)).is_err());

    let req = driver
        .suggest_user_birthdate(71, (14, 8, Some(1992)))
        .unwrap();
    let sent = recorder.snapshot();
    let msg: serde_json::Value = sent
        .iter()
        .filter_map(|j| serde_json::from_str(j).ok())
        .find(|v: &serde_json::Value| v["@type"] == "suggestUserBirthdate")
        .expect("suggestUserBirthdate request in outbox");
    assert_eq!(msg["user_id"], 71);
    assert_eq!(msg["birthdate"]["day"], 14);
    assert_eq!(msg["birthdate"]["month"], 8);
    assert_eq!(msg["birthdate"]["year"], 1992);

    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"USER_BIRTHDATE_SUGGEST_INVALID"}}"#,
            req.as_extra()
        ),
        &seq,
        &sink,
    );
    assert!(!driver.session.chats_state.chat_action_error.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
