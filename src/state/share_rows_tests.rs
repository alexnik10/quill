//! Share box rows: order and second lines (tdesktop forward box).
use super::*;
use crate::diagnostics::MemorySink;
use crate::telegram::client::copy_and_parse;
use std::sync::atomic::AtomicU64;

static SEQ: AtomicU64 = AtomicU64::new(0);

fn session() -> Session {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    Session::new(crate::ids::AccountKey::primary(), sink)
}

fn apply(session: &mut Session, json: &str) {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let owned = copy_and_parse(json, &SEQ, &sink).expect("envelope");
    session.apply(owned);
}

fn listed(session: &mut Session, id: i64, title: &str, kind: &str, order: i64) {
    apply(
        session,
        &format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"{title}","type":{kind},"unread_count":0}}}}"#
        ),
    );
    apply(
        session,
        &format!(
            r#"{{"@type":"updateChatPosition","chat_id":{id},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"{order}","is_pinned":false}}}}"#
        ),
    );
}

fn user(session: &mut Session, id: i64, status: &str, kind: &str) {
    apply(
        session,
        &format!(
            r#"{{"@type":"updateUser","user":{{"@type":"user","id":{id},"first_name":"U{id}","last_name":"","usernames":null,"phone_number":"","status":{status},"profile_photo":null,"is_contact":true,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_scam":false,"is_fake":false,"type":{{"@type":"{kind}"}}}}}}"#
        ),
    );
}

fn private(id: i64) -> String {
    format!(r#"{{"@type":"chatTypePrivate","user_id":{id}}}"#)
}

fn ids(chats: &[&ChatSummary]) -> Vec<i64> {
    chats.iter().map(|chat| chat.id.0).collect()
}

#[test]
fn saved_messages_leads_the_list_wherever_the_chat_list_has_it() {
    let mut session = session();
    session.my_user_id = Some(5);
    listed(&mut session, 7, "Ada", &private(7), 30);
    listed(&mut session, 5, "Me", &private(5), 10);
    listed(&mut session, 8, "Bob", &private(8), 20);
    assert_eq!(ids(&session.share_destinations("")), [5, 7, 8]);
    // A query that leaves Saved Messages out keeps the plain order.
    assert_eq!(ids(&session.share_destinations("b")), [8]);
}

#[test]
fn rows_say_online_bot_members_and_nothing_for_saved_messages() {
    let mut session = session();
    session.my_user_id = Some(5);
    listed(&mut session, 5, "Me", &private(5), 10);
    listed(&mut session, 7, "Ada", &private(7), 30);
    listed(&mut session, 9, "Helper", &private(9), 25);
    user(
        &mut session,
        7,
        r#"{"@type":"userStatusOnline","expires":9999999999}"#,
        "userTypeRegular",
    );
    user(
        &mut session,
        9,
        r#"{"@type":"userStatusEmpty"}"#,
        "userTypeBot",
    );
    listed(
        &mut session,
        -100,
        "Team",
        r#"{"@type":"chatTypeBasicGroup","basic_group_id":100}"#,
        20,
    );
    apply(
        &mut session,
        r#"{"@type":"updateBasicGroup","basic_group":{"@type":"basicGroup","id":100,"member_count":12,"status":{"@type":"chatMemberStatusMember"},"is_active":true,"upgraded_to_supergroup_id":0}}"#,
    );
    let status = |session: &Session, id: i64| {
        session
            .chats
            .get(&id)
            .and_then(|chat| session.share_row_status(chat))
    };
    assert_eq!(status(&session, 5), None);
    assert_eq!(status(&session, 7).map(|(_, online)| online), Some(true));
    assert_eq!(status(&session, 9), Some(("bot".to_string(), false)));
    let (members, online) = status(&session, -100).expect("member line");
    assert!(members.contains("12"), "{members}");
    assert!(!online);
}

/// r2-18 06-007: the sender list lands only through the request the fetch
/// waits for, in either order of two in-flight asks, and an answer after the
/// lists were dropped does not bring one back.
#[test]
fn the_sender_list_lands_by_request() {
    let senders = |ids: &[i64]| -> String {
        let rows: Vec<String> = ids
            .iter()
            .map(|id| format!(r#"{{"@type":"chatMessageSender","sender":{{"@type":"messageSenderUser","user_id":{id}}},"needs_premium":false}}"#))
            .collect();
        rows.join(",")
    };
    let answer = |extra: RequestId, ids: &[i64]| {
        format!(
            r#"{{"@type":"chatMessageSenders","@extra":"{}","senders":[{}]}}"#,
            extra.0,
            senders(ids)
        )
    };
    let chat = ChatId(-100);
    let mut session = session();
    let old = session.request(RequestPurpose::GetChatAvailableMessageSenders, Some(chat));
    session.message_senders_loading(chat, old);
    let new = session.request(RequestPurpose::GetChatAvailableMessageSenders, Some(chat));
    session.message_senders_loading(chat, new);
    apply(&mut session, &answer(old, &[1]));
    assert!(session.available_message_senders(chat).is_empty());
    assert!(session.message_senders_fetch(chat).is_loading());
    apply(&mut session, &answer(new, &[2, 3]));
    assert_eq!(session.available_message_senders(chat).len(), 2);
    // The lists are dropped (an account change): a late answer stays out.
    let late = session.request(RequestPurpose::GetChatAvailableMessageSenders, Some(chat));
    session.chats_state.send_as_options.clear();
    apply(&mut session, &answer(late, &[4]));
    assert!(session.chats_state.send_as_options.is_empty());
}

#[test]
fn local_search_and_share_destinations_find_saved_messages_and_keep_secret_and_archived_intact() {
    use crate::lang::{PackValue, Snapshot, install, isolate_thread};

    isolate_thread();
    let mut pack = Snapshot::new("es", "es", false);
    let localized = PackValue::Ordinary("Mensajes guardados".into());
    pack.layer([("lng_saved_messages", &localized)]);
    install(Some(pack));

    let mut session = session();
    session.my_user_id = Some(5);
    apply(
        &mut session,
        r#"{"@type":"updateUser","user":{"@type":"user","id":5,"first_name":"Alice","last_name":"Park","usernames":{"@type":"usernames","active_usernames":["alicep"],"disabled_usernames":[],"editable_username":"alicep","collectible_usernames":[]},"phone_number":"","status":{"@type":"userStatusEmpty"},"profile_photo":null,"is_contact":true,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_scam":false,"is_fake":false,"type":{"@type":"userTypeRegular"}}}"#,
    );
    listed(&mut session, 7, "Ada", &private(7), 30);
    listed(&mut session, 5, "Alice Park", &private(5), 10);
    listed(
        &mut session,
        200,
        "Secret Alice",
        r#"{"@type":"chatTypeSecret","secret_chat_id":9,"user_id":7}"#,
        15,
    );
    // Archived regular chats stay out of main-list local_search_chats; archived
    // Saved Messages still matches.
    apply(
        &mut session,
        r#"{"@type":"updateNewChat","chat":{"id":300,"title":"Archived Friend","type":{"@type":"chatTypePrivate","user_id":300},"unread_count":0}}"#,
    );
    apply(
        &mut session,
        r#"{"@type":"updateChatPosition","chat_id":300,"position":{"@type":"chatPosition","list":{"@type":"chatListArchive"},"order":"50","is_pinned":false}}"#,
    );

    assert_eq!(ids(&session.local_search_chats("Saved Messages")), [5]);
    assert_eq!(ids(&session.local_search_chats("Mensajes")), [5]);
    assert_eq!(ids(&session.local_search_chats("@alicep")), [5]);
    assert_eq!(ids(&session.local_search_chats("Secret")), [200]);
    assert!(session.local_search_chats("Archived Friend").is_empty());

    assert_eq!(ids(&session.share_destinations("Saved Messages")), [5]);
    assert_eq!(ids(&session.share_destinations("Mensajes guardados")), [5]);
    assert_eq!(ids(&session.share_destinations("@alicep")), [5]);
    assert_eq!(ids(&session.share_destinations("Ada")), [7]);
    // Secret chats keep appearing intact; archived chats are included in share_destinations.
    assert_eq!(ids(&session.share_destinations("Secret")), [200]);
    assert_eq!(ids(&session.share_destinations("Archived Friend")), [300]);

    // Archive Saved Messages: still found by search and listed first when query is empty.
    apply(
        &mut session,
        r#"{"@type":"updateChatPosition","chat_id":5,"position":{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"0","is_pinned":false}}"#,
    );
    apply(
        &mut session,
        r#"{"@type":"updateChatPosition","chat_id":5,"position":{"@type":"chatPosition","list":{"@type":"chatListArchive"},"order":"20","is_pinned":false}}"#,
    );
    assert_eq!(ids(&session.local_search_chats("Saved")), [5]);
    assert_eq!(ids(&session.share_destinations("")), [5, 7, 200, 300]);
    assert_eq!(ids(&session.share_destinations("Saved")), [5]);

    install(None);
}

#[test]
fn share_destinations_in_folder_filters_folder_and_includes_archived_in_all() {
    let mut session = session();
    session.my_user_id = Some(5);
    listed(&mut session, 5, "Saved", &private(5), 10);
    listed(&mut session, 7, "Alice Main", &private(7), 30);
    listed(&mut session, 8, "Bob Main", &private(8), 20);
    apply(
        &mut session,
        r#"{"@type":"updateNewChat","chat":{"id":9,"title":"Archived Work","type":{"@type":"chatTypePrivate","user_id":9},"unread_count":0}}"#,
    );
    apply(
        &mut session,
        r#"{"@type":"updateChatPosition","chat_id":9,"position":{"@type":"chatPosition","list":{"@type":"chatListArchive"},"order":"40","is_pinned":false}}"#,
    );
    // Folder 1 ("Work") has Alice Main (7) and Archived Work (9).
    apply(
        &mut session,
        r#"{"@type":"updateChatPosition","chat_id":7,"position":{"@type":"chatPosition","list":{"@type":"chatListFolder","chat_folder_id":1},"order":"50","is_pinned":false}}"#,
    );
    apply(
        &mut session,
        r#"{"@type":"updateChatPosition","chat_id":9,"position":{"@type":"chatPosition","list":{"@type":"chatListFolder","chat_folder_id":1},"order":"60","is_pinned":false}}"#,
    );

    assert_eq!(
        ids(&session.share_destinations_in_folder("", None)),
        [5, 7, 8, 9]
    );
    assert_eq!(
        ids(&session.share_destinations_in_folder("Work", None)),
        [9]
    );
    assert_eq!(
        ids(&session.share_destinations_in_folder("", Some(1))),
        [9, 7]
    );
    assert_eq!(
        ids(&session.share_destinations_in_folder("Alice", Some(1))),
        [7]
    );
    assert!(
        session
            .share_destinations_in_folder("Bob", Some(1))
            .is_empty()
    );
    assert!(
        session
            .share_destinations_in_folder("", Some(99))
            .is_empty()
    );
}
