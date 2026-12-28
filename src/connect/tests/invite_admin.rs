//! Connect-driver tests: B8 join-request search/paging/bulk, invite-link
//! members and counts, revoked-link deletion, subscription links.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, RequestId};
use crate::platform::MemorySecretStore;
use crate::state::{InviteLinkCountsFetch, InviteLinkFetch, InviteLinkList, JoinRequestFetch};
use crate::telegram::client::copy_and_parse;
use crate::telegram::envelope::ChannelMemberStatus;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CREATOR: &str = r#"{"@type":"chatMemberStatusCreator","is_member":true}"#;
const MEMBER: &str = r#"{"@type":"chatMemberStatusMember"}"#;
const ADMIN: &str = r#"{"@type":"chatMemberStatusAdministrator","rights":{"@type":"chatAdministratorRights","can_invite_users":true}}"#;

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    _dir: std::path::PathBuf,
}

impl Rig {
    fn new(is_channel: bool, status: &str) -> Self {
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &sink, &seq);
        let mut rig = Self {
            driver,
            recorder,
            seq,
            sink,
            _dir: dir,
        };
        rig.driver.session.my_user_id = Some(777);
        rig.ingest(&format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":13,"title":"C","type":{{"@type":"chatTypeSupergroup","supergroup_id":113,"is_channel":{is_channel}}},"unread_count":0}}}}"#
        ));
        rig.ingest(&format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":113,"status":{status}}}}}"#
        ));
        // Channel membership is probed through `getChatMember` in the app;
        // record the probe result directly.
        if is_channel && let Some(chat) = rig.driver.session.chats.get_mut(&13) {
            if status == CREATOR {
                chat.assume_member_status(Some(ChannelMemberStatus::Creator));
            } else if status == ADMIN {
                chat.assume_member_status(Some(ChannelMemberStatus::Administrator));
                chat.set_admin_can_invite_users(Some(true));
            } else {
                chat.assume_member_status(Some(ChannelMemberStatus::Member));
            }
        }
        rig
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.sink).unwrap())
            .unwrap();
    }

    fn last_sent(&self, ty: &str) -> Value {
        let json = self
            .recorder
            .snapshot()
            .into_iter()
            .rev()
            .find(|j| j.contains(&format!(r#""@type":"{ty}""#)))
            .unwrap_or_else(|| panic!("{ty} was not sent"));
        serde_json::from_str(&json).unwrap()
    }

    fn sent_count(&self, ty: &str) -> usize {
        self.recorder
            .snapshot()
            .iter()
            .filter(|j| j.contains(&format!(r#""@type":"{ty}""#)))
            .count()
    }
}

fn requests_json(extra: RequestId, total: i32, ids: &[i64]) -> String {
    let rows = ids
        .iter()
        .map(|id| {
            format!(
                r#"{{"@type":"chatJoinRequest","user_id":{id},"date":{},"bio":""}}"#,
                1000 + id
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"@type":"chatJoinRequests","@extra":"{}","total_count":{total},"requests":[{rows}]}}"#,
        extra.0
    )
}

#[test]
fn join_request_search_drops_stale_replies_and_pages_with_offset() {
    let mut rig = Rig::new(false, ADMIN);
    let first = rig
        .driver
        .search_chat_join_requests(ChatId(13), "an")
        .unwrap()
        .unwrap();
    let sent = rig.last_sent("getChatJoinRequests");
    assert_eq!(sent["query"], "an");
    // A newer search supersedes the first.
    let second = rig
        .driver
        .search_chat_join_requests(ChatId(13), "ann")
        .unwrap()
        .unwrap();
    rig.ingest(&requests_json(first, 9, &[1, 2]));
    assert!(matches!(
        rig.driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Loading { .. })
    ));
    rig.ingest(&requests_json(second, 3, &[5, 6]));
    let Some(JoinRequestFetch::Loaded(list)) = rig.driver.session.groups.join_requests.get(&13)
    else {
        panic!("loaded");
    };
    assert_eq!(list.requests.len(), 2);
    assert_eq!(list.total_count, 3);
    // The older search answering after the newer one landed is still
    // stale (05-078).
    rig.ingest(&requests_json(first, 9, &[1, 2, 3, 4]));
    let Some(JoinRequestFetch::Loaded(list)) = rig.driver.session.groups.join_requests.get(&13)
    else {
        panic!("loaded");
    };
    assert_eq!(list.total_count, 3);

    // The next page continues after the last row and appends.
    let more = rig
        .driver
        .load_more_chat_join_requests(ChatId(13))
        .unwrap()
        .unwrap();
    let sent = rig.last_sent("getChatJoinRequests");
    assert_eq!(sent["query"], "ann");
    assert_eq!(sent["offset_request"]["user_id"], 6);
    assert_eq!(sent["offset_request"]["date"], 1006);
    // Not while a page is in flight.
    assert!(
        rig.driver
            .load_more_chat_join_requests(ChatId(13))
            .unwrap()
            .is_none()
    );
    rig.ingest(&requests_json(more, 3, &[7]));
    let Some(JoinRequestFetch::Loaded(list)) = rig.driver.session.groups.join_requests.get(&13)
    else {
        panic!("loaded");
    };
    assert_eq!(
        list.requests.iter().map(|r| r.user_id).collect::<Vec<_>>(),
        vec![5, 6, 7]
    );
    // Everything is loaded: no further page.
    assert!(
        rig.driver
            .load_more_chat_join_requests(ChatId(13))
            .unwrap()
            .is_none()
    );
}

#[test]
fn process_all_join_requests_clears_the_list_on_ok() {
    let mut rig = Rig::new(false, ADMIN);
    let fetch = rig
        .driver
        .fetch_chat_join_requests(ChatId(13))
        .unwrap()
        .unwrap();
    rig.ingest(&requests_json(fetch, 2, &[1, 2]));
    let extra = rig
        .driver
        .process_all_chat_join_requests(ChatId(13), true)
        .unwrap()
        .unwrap();
    let sent = rig.last_sent("processChatJoinRequests");
    assert_eq!(sent["approve"], true);
    assert_eq!(sent["invite_link"], "");
    // A second tap while it is in flight is dropped.
    assert!(
        rig.driver
            .process_all_chat_join_requests(ChatId(13), false)
            .unwrap()
            .is_none()
    );
    rig.ingest(&format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0));
    let Some(JoinRequestFetch::Loaded(list)) = rig.driver.session.groups.join_requests.get(&13)
    else {
        panic!("loaded");
    };
    assert!(list.requests.is_empty());
    assert_eq!(list.total_count, 0);
    assert_eq!(
        rig.driver
            .session
            .groups
            .pending_join_request_counts
            .get(&13),
        Some(&0)
    );
}

#[test]
fn process_all_failure_keeps_the_list_and_reports() {
    let mut rig = Rig::new(false, ADMIN);
    let fetch = rig
        .driver
        .fetch_chat_join_requests(ChatId(13))
        .unwrap()
        .unwrap();
    rig.ingest(&requests_json(fetch, 1, &[1]));
    let extra = rig
        .driver
        .process_all_chat_join_requests(ChatId(13), false)
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"error","@extra":"{}","code":400,"message":"CHAT_ADMIN_REQUIRED"}}"#,
        extra.0
    ));
    assert!(matches!(
        rig.driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Loaded(_))
    ));
    assert!(rig.driver.session.groups.invite_link_error.last().is_some());
}

#[test]
fn plain_members_cannot_use_any_invite_admin_call() {
    let mut rig = Rig::new(true, MEMBER);
    assert!(
        rig.driver
            .search_chat_join_requests(ChatId(13), "x")
            .unwrap()
            .is_none()
    );
    assert!(
        rig.driver
            .process_all_chat_join_requests(ChatId(13), true)
            .unwrap()
            .is_none()
    );
    assert!(
        rig.driver
            .open_chat_invite_link_members(ChatId(13), "https://t.me/+a")
            .unwrap()
            .is_none()
    );
    assert!(
        rig.driver
            .fetch_revoked_chat_invite_links(ChatId(13))
            .unwrap()
            .is_none()
    );
    assert!(
        rig.driver
            .delete_all_revoked_chat_invite_links(ChatId(13))
            .unwrap()
            .is_none()
    );
    assert!(
        rig.driver
            .create_chat_subscription_invite_link(ChatId(13), "VIP", 100)
            .unwrap()
            .is_none()
    );
    assert_eq!(rig.sent_count("getChatJoinRequests"), 0);
    assert_eq!(rig.sent_count("processChatJoinRequests"), 0);
}

#[test]
fn link_counts_are_owner_only() {
    let mut admin = Rig::new(true, ADMIN);
    assert!(
        admin
            .driver
            .fetch_chat_invite_link_counts(ChatId(13))
            .unwrap()
            .is_none()
    );
    let mut owner = Rig::new(true, CREATOR);
    let extra = owner
        .driver
        .fetch_chat_invite_link_counts(ChatId(13))
        .unwrap()
        .unwrap();
    owner.ingest(&format!(
        r#"{{"@type":"chatInviteLinkCounts","@extra":"{}","invite_link_counts":[{{"@type":"chatInviteLinkCount","user_id":5,"invite_link_count":2,"revoked_invite_link_count":1}}]}}"#,
        extra.0
    ));
    let Some(InviteLinkCountsFetch::Loaded(counts)) =
        owner.driver.session.groups.invite_link_counts.get(&13)
    else {
        panic!("loaded");
    };
    assert_eq!(counts[0].user_id, 5);
    assert_eq!(counts[0].invite_link_count, 2);
    assert_eq!(counts[0].revoked_invite_link_count, 1);
}

fn members_json(extra: RequestId, total: i32, ids: &[i64]) -> String {
    let rows = ids
        .iter()
        .map(|id| {
            format!(r#"{{"@type":"chatInviteLinkMember","user_id":{id},"joined_chat_date":{},"via_chat_folder_invite_link":false,"approver_user_id":0}}"#, 2000 + id)
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"@type":"chatInviteLinkMembers","@extra":"{}","total_count":{total},"members":[{rows}]}}"#,
        extra.0
    )
}

#[test]
fn link_members_page_and_ignore_replies_for_a_previous_link() {
    let mut rig = Rig::new(true, ADMIN);
    let first = rig
        .driver
        .open_chat_invite_link_members(ChatId(13), "https://t.me/+a")
        .unwrap()
        .unwrap();
    assert!(rig.last_sent("getChatInviteLinkMembers")["offset_member"].is_null());
    // Details switch to another link before the first answers.
    let second = rig
        .driver
        .open_chat_invite_link_members(ChatId(13), "https://t.me/+b")
        .unwrap()
        .unwrap();
    rig.ingest(&members_json(first, 5, &[1, 2]));
    let state = &rig.driver.session.groups.invite_pages.members(13).unwrap();
    assert!(state.members.is_empty());
    assert!(state.loading());
    rig.ingest(&members_json(second, 3, &[7, 8]));
    let state = &rig.driver.session.groups.invite_pages.members(13).unwrap();
    assert_eq!(state.invite_link, "https://t.me/+b");
    assert_eq!(state.members.len(), 2);
    assert_eq!(state.total_count, 3);

    let more = rig
        .driver
        .load_more_chat_invite_link_members(ChatId(13))
        .unwrap()
        .unwrap();
    let sent = rig.last_sent("getChatInviteLinkMembers");
    assert_eq!(sent["offset_member"]["user_id"], 8);
    assert_eq!(sent["offset_member"]["joined_chat_date"], 2008);
    assert_eq!(sent["invite_link"], "https://t.me/+b");
    rig.ingest(&members_json(more, 3, &[9]));
    let state = &rig.driver.session.groups.invite_pages.members(13).unwrap();
    assert_eq!(
        state.members.iter().map(|m| m.user_id).collect::<Vec<_>>(),
        vec![7, 8, 9]
    );
    assert!(
        rig.driver
            .load_more_chat_invite_link_members(ChatId(13))
            .unwrap()
            .is_none()
    );
    rig.driver.close_chat_invite_link_members(ChatId(13));
    assert!(!rig.driver.session.groups.invite_pages.members(13).is_some());
}

fn link_json(link: &str, revoked: bool, primary: bool) -> String {
    format!(
        r#"{{"@type":"chatInviteLink","invite_link":"{link}","name":"","creator_user_id":777,"date":1,"edit_date":0,"expiration_date":0,"member_limit":0,"member_count":0,"expired_member_count":0,"pending_join_request_count":0,"creates_join_request":false,"is_primary":{primary},"is_revoked":{revoked}}}"#
    )
}

/// Sweep 05-197: a created link does not turn a list that was never
/// fetched (or failed) into a loaded one holding just that link.
#[test]
fn a_created_link_does_not_fake_an_unfetched_or_failed_list() {
    let mut rig = Rig::new(false, ADMIN);
    let create = rig
        .driver
        .create_chat_invite_link(ChatId(13), "", 0, 0, false)
        .unwrap()
        .unwrap();
    rig.ingest(&link_answer(create, "https://t.me/+new"));
    assert!(
        !rig.driver.session.groups.invite_links.contains_key(&13),
        "never fetched stays unfetched"
    );
    let list = rig
        .driver
        .fetch_chat_invite_links(ChatId(13))
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"error","@extra":"{}","code":500,"message":"Timeout"}}"#,
        list.0
    ));
    let create = rig
        .driver
        .create_chat_invite_link(ChatId(13), "", 0, 0, false)
        .unwrap()
        .unwrap();
    rig.ingest(&link_answer(create, "https://t.me/+newer"));
    assert!(
        !matches!(
            rig.driver.session.groups.invite_links.get(&13),
            Some(InviteLinkFetch::Loaded(_))
        ),
        "a failed list is not loaded by one link"
    );
    assert!(
        rig.driver
            .fetch_chat_invite_links(ChatId(13))
            .unwrap()
            .is_some(),
        "the list is fetched again"
    );
}

fn link_answer(extra: RequestId, link: &str) -> String {
    link_json(link, false, false).replacen(
        r#"{"@type":"chatInviteLink""#,
        &format!(r#"{{"@type":"chatInviteLink","@extra":"{}""#, extra.0),
        1,
    )
}

#[test]
fn revoke_moves_the_link_and_deletes_remove_it_from_the_revoked_list() {
    let mut rig = Rig::new(false, ADMIN);
    let list = rig
        .driver
        .fetch_chat_invite_links(ChatId(13))
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"chatInviteLinks","@extra":"{}","total_count":2,"invite_links":[{},{}]}}"#,
        list.0,
        link_json("https://t.me/+one", false, false),
        link_json("https://t.me/+two", false, false)
    ));
    let revoked = rig
        .driver
        .fetch_revoked_chat_invite_links(ChatId(13))
        .unwrap()
        .unwrap();
    assert_eq!(rig.last_sent("getChatInviteLinks")["is_revoked"], true);
    rig.ingest(&format!(
        r#"{{"@type":"chatInviteLinks","@extra":"{}","total_count":0,"invite_links":[]}}"#,
        revoked.0
    ));
    // Revoking answers with only the revoked link, not the whole list.
    let revoke = rig
        .driver
        .revoke_chat_invite_link(ChatId(13), "https://t.me/+one")
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"chatInviteLinks","@extra":"{}","total_count":1,"invite_links":[{}]}}"#,
        revoke.0,
        link_json("https://t.me/+one", true, false)
    ));
    let Some(InviteLinkFetch::Loaded(active)) = rig.driver.session.groups.invite_links.get(&13)
    else {
        panic!("active loaded");
    };
    assert_eq!(active.links.len(), 1);
    assert_eq!(active.links[0].invite_link, "https://t.me/+two");
    assert_eq!(active.total_count, 1);
    let Some(InviteLinkFetch::Loaded(gone)) =
        rig.driver.session.groups.revoked_invite_links.get(&13)
    else {
        panic!("revoked loaded");
    };
    assert_eq!(gone.links.len(), 1);

    let delete = rig
        .driver
        .delete_revoked_chat_invite_link(ChatId(13), "https://t.me/+one")
        .unwrap()
        .unwrap();
    assert_eq!(
        rig.last_sent("deleteRevokedChatInviteLink")["invite_link"],
        "https://t.me/+one"
    );
    rig.ingest(&format!(r#"{{"@type":"ok","@extra":"{}"}}"#, delete.0));
    let Some(InviteLinkFetch::Loaded(gone)) =
        rig.driver.session.groups.revoked_invite_links.get(&13)
    else {
        panic!("revoked loaded");
    };
    assert!(gone.links.is_empty());
    assert!(rig.driver.session.groups.revoked_link_deletions.is_empty());

    // Delete-all empties a populated list on ok.
    rig.driver.session.groups.revoked_invite_links.insert(
        13,
        InviteLinkFetch::Loaded(InviteLinkList {
            total_count: 1,
            links: vec![
                crate::telegram::envelope::parse_chat_invite_link(Some(
                    &serde_json::from_str(&link_json("https://t.me/+x", true, false)).unwrap(),
                ))
                .unwrap(),
            ],
        }),
    );
    let all = rig
        .driver
        .delete_all_revoked_chat_invite_links(ChatId(13))
        .unwrap()
        .unwrap();
    let sent = rig.last_sent("deleteAllRevokedChatInviteLinks");
    assert_eq!(
        sent["creator_user_id"],
        rig.driver.session.my_user_id.unwrap_or(0)
    );
    rig.ingest(&format!(r#"{{"@type":"ok","@extra":"{}"}}"#, all.0));
    let Some(InviteLinkFetch::Loaded(gone)) =
        rig.driver.session.groups.revoked_invite_links.get(&13)
    else {
        panic!("revoked loaded");
    };
    assert!(gone.links.is_empty());
}

#[test]
fn subscription_links_are_for_channel_admins_and_use_the_monthly_period() {
    let mut group = Rig::new(false, ADMIN);
    assert!(
        group
            .driver
            .create_chat_subscription_invite_link(ChatId(13), "VIP", 100)
            .unwrap()
            .is_none()
    );
    let mut channel = Rig::new(true, ADMIN);
    assert!(
        channel
            .driver
            .create_chat_subscription_invite_link(ChatId(13), "VIP", 0)
            .unwrap()
            .is_none()
    );
    // The list is fetched first: a created link is only merged into one
    // that is loaded.
    let list = channel
        .driver
        .fetch_chat_invite_links(ChatId(13))
        .unwrap()
        .unwrap();
    channel.ingest(&format!(
        r#"{{"@type":"chatInviteLinks","@extra":"{}","total_count":0,"invite_links":[]}}"#,
        list.0
    ));
    let extra = channel
        .driver
        .create_chat_subscription_invite_link(ChatId(13), "VIP", 250)
        .unwrap()
        .unwrap();
    let sent = channel.last_sent("createChatSubscriptionInviteLink");
    assert_eq!(sent["subscription_pricing"]["star_count"], 250);
    assert_eq!(sent["subscription_pricing"]["period"], 2_592_000);
    channel.ingest(&format!(
        r#"{{"@type":"chatInviteLink","@extra":"{}","invite_link":"https://t.me/+vip","name":"VIP","creator_user_id":777,"date":1,"edit_date":0,"expiration_date":0,"subscription_pricing":{{"@type":"starSubscriptionPricing","period":2592000,"star_count":250}},"member_limit":0,"member_count":0,"expired_member_count":0,"pending_join_request_count":0,"creates_join_request":false,"is_primary":false,"is_revoked":false}}"#,
        extra.0
    ));
    let Some(InviteLinkFetch::Loaded(list)) = channel.driver.session.groups.invite_links.get(&13)
    else {
        panic!("loaded");
    };
    assert_eq!(
        list.links[0]
            .subscription_pricing
            .as_ref()
            .map(|p| p.star_count),
        Some(250)
    );
    channel
        .driver
        .edit_chat_subscription_invite_link(ChatId(13), "https://t.me/+vip", "Gold")
        .unwrap()
        .unwrap();
    assert_eq!(
        channel.last_sent("editChatSubscriptionInviteLink")["name"],
        "Gold"
    );
}

#[test]
fn reopening_after_a_failed_search_loads_the_list() {
    let mut rig = Rig::new(false, ADMIN);
    let search = rig
        .driver
        .search_chat_join_requests(ChatId(13), "an")
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"error","@extra":"{}","code":500,"message":"Request aborted"}}"#,
        search.0
    ));
    assert!(matches!(
        rig.driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Failed(_))
    ));
    // The box closes and opens again.
    let fresh = rig
        .driver
        .refresh_chat_join_requests(ChatId(13))
        .unwrap()
        .unwrap();
    rig.ingest(&requests_json(fresh, 1, &[5]));
    let Some(JoinRequestFetch::Loaded(list)) = rig.driver.session.groups.join_requests.get(&13)
    else {
        panic!("the list loads instead of spinning");
    };
    assert_eq!(list.requests.len(), 1);
}

#[test]
fn reopening_during_a_search_shows_the_full_list_not_the_search() {
    let mut rig = Rig::new(false, ADMIN);
    let search = rig
        .driver
        .search_chat_join_requests(ChatId(13), "an")
        .unwrap()
        .unwrap();
    let fresh = rig
        .driver
        .refresh_chat_join_requests(ChatId(13))
        .unwrap()
        .expect("the full list is asked for at once");
    rig.ingest(&requests_json(search, 1, &[1]));
    assert!(matches!(
        rig.driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Loading { .. })
    ));
    rig.ingest(&requests_json(fresh, 2, &[5, 6]));
    let Some(JoinRequestFetch::Loaded(list)) = rig.driver.session.groups.join_requests.get(&13)
    else {
        panic!("loaded");
    };
    assert_eq!(list.total_count, 2);
}

/// Round 10, 042: a fetch that cannot be sent leaves a failed entry (drawn
/// with its Retry), not nothing, which a page draws as a spinner.
#[test]
fn a_fetch_that_cannot_be_sent_is_a_failed_page_with_a_retry() {
    use crate::state::{AdminListFetch, JoinRequestFetch};
    let mut rig = Rig::new(false, ADMIN);
    rig.recorder.refuse(Some("getChatInviteLinks"));
    assert!(rig.driver.fetch_chat_invite_links(ChatId(13)).is_err());
    assert!(matches!(
        rig.driver.session.groups.invite_links.get(&13),
        Some(InviteLinkFetch::Failed(_))
    ));
    rig.recorder.refuse(Some("getChatJoinRequests"));
    assert!(rig.driver.fetch_chat_join_requests(ChatId(13)).is_err());
    assert!(matches!(
        rig.driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Failed(_))
    ));
    let mut rig = Rig::new(false, CREATOR);
    rig.recorder.refuse(Some("getSupergroupMembers"));
    assert!(rig.driver.fetch_chat_administrators(ChatId(13)).is_err());
    assert!(matches!(
        rig.driver.session.groups.admin_lists.get(&13),
        Some(AdminListFetch::Failed(_))
    ));
    // Retry (refresh) sends again once the client is back.
    rig.recorder.refuse(None);
    assert!(
        rig.driver
            .refresh_chat_administrators(ChatId(13))
            .unwrap()
            .is_some()
    );
}

/// Round 2, 10-037: a refresh while an older ask is out replaces it under
/// a new request id, so the list is never left unasked, and the older
/// answer finds the list waiting for another request and is dropped.
#[test]
fn a_refresh_replaces_the_ask_in_flight_and_the_older_answer_is_dropped() {
    let mut rig = Rig::new(false, ADMIN);
    let older = rig
        .driver
        .fetch_chat_invite_links(ChatId(13))
        .unwrap()
        .expect("the first ask goes out");
    let newer = rig
        .driver
        .refresh_chat_invite_links(ChatId(13))
        .unwrap()
        .expect("a refresh asks even while the first is out");
    assert_ne!(older, newer);
    assert_eq!(
        rig.driver.session.groups.invite_links.get(&13),
        Some(&InviteLinkFetch::Loading(newer))
    );
    rig.ingest(&format!(
        r#"{{"@type":"chatInviteLinks","@extra":"{}","total_count":0,"invite_links":[]}}"#,
        older.0
    ));
    assert_eq!(
        rig.driver.session.groups.invite_links.get(&13),
        Some(&InviteLinkFetch::Loading(newer)),
        "the older answer is not the list's"
    );
    rig.ingest(&format!(
        r#"{{"@type":"error","@extra":"{}","code":400,"message":"CHAT_ADMIN_REQUIRED"}}"#,
        older.0
    ));
    assert_eq!(
        rig.driver.session.groups.invite_links.get(&13),
        Some(&InviteLinkFetch::Loading(newer)),
        "nor is its error"
    );
    rig.ingest(&format!(
        r#"{{"@type":"chatInviteLinks","@extra":"{}","total_count":0,"invite_links":[]}}"#,
        newer.0
    ));
    assert!(matches!(
        rig.driver.session.groups.invite_links.get(&13),
        Some(InviteLinkFetch::Loaded(_))
    ));
    // The administrators list asks again too.
    let mut owner = Rig::new(false, CREATOR);
    assert!(
        owner
            .driver
            .fetch_chat_administrators(ChatId(13))
            .unwrap()
            .is_some()
    );
    assert!(
        owner
            .driver
            .refresh_chat_administrators(ChatId(13))
            .unwrap()
            .is_some(),
        "the refresh is sent, not skipped for the ask in flight"
    );
}

#[test]
fn a_join_request_ask_that_cannot_go_out_fails_instead_of_loading() {
    // Not connected: the send is refused.
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let session = crate::state::Session::new(crate::ids::AccountKey::primary(), sink.clone());
    let mut driver = ConnectDriver::new(session, recorder, test_credentials(), prepared);
    driver.ask_join_requests(ChatId(13), "", true);
    assert!(matches!(
        driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Failed(_))
    ));
    driver.ask_join_requests(ChatId(13), "an", false);
    assert!(matches!(
        driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Failed(_))
    ));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_join_request_ask_without_the_right_to_invite_fails_and_a_sent_one_loads() {
    // A plain member cannot see the requests: nothing is sent, the box says so.
    let mut member = Rig::new(false, MEMBER);
    member.driver.ask_join_requests(ChatId(13), "", true);
    assert!(matches!(
        member.driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Failed(_))
    ));
    assert!(
        member
            .recorder
            .snapshot()
            .iter()
            .all(|r| !r.contains("getChatJoinRequests"))
    );
    // An administrator's ask is sent and loads.
    let mut admin = Rig::new(false, ADMIN);
    admin.driver.ask_join_requests(ChatId(13), "", true);
    assert!(matches!(
        admin.driver.session.groups.join_requests.get(&13),
        Some(JoinRequestFetch::Loading { .. })
    ));
}

/// The revoked-links list is asked for the viewer's own links, so it waits
/// until the viewer's id is known (02-151).
#[test]
fn revoked_links_wait_for_the_viewers_id() {
    let mut rig = Rig::new(false, ADMIN);
    rig.driver.session.my_user_id = None;
    assert!(
        rig.driver
            .fetch_revoked_chat_invite_links(ChatId(13))
            .unwrap()
            .is_none()
    );
    assert!(
        rig.driver
            .delete_all_revoked_chat_invite_links(ChatId(13))
            .unwrap()
            .is_none()
    );
    assert_eq!(rig.sent_count("getChatInviteLinks"), 0);
    assert_eq!(
        rig.driver.session.groups.revoked_invite_links.get(&13),
        Some(&InviteLinkFetch::NeedsOwnId),
        "the list waits, and says loading"
    );
    rig.driver.session.my_user_id = Some(777);
    rig.driver
        .fetch_revoked_chat_invite_links(ChatId(13))
        .unwrap()
        .expect("sent once the id is known");
    assert_eq!(rig.last_sent("getChatInviteLinks")["creator_user_id"], 777);
}

/// Before the viewer's own id is known nothing is asked (TDLib refuses
/// creator 0): the lists wait, and are asked when the id arrives.
#[test]
fn invite_links_wait_for_the_own_user_id() {
    let mut rig = Rig::new(false, CREATOR);
    rig.driver.session.my_user_id = None;
    let chat = ChatId(13);
    rig.driver.fetch_chat_invite_links(chat).unwrap();
    rig.driver.fetch_revoked_chat_invite_links(chat).unwrap();
    let asks = |rig: &Rig| {
        rig.recorder
            .snapshot()
            .iter()
            .filter(|raw| raw.contains("\"getChatInviteLinks\""))
            .count()
    };
    assert_eq!(asks(&rig), 0, "never creator 0");
    assert!(rig.driver.session.groups.invite_links.contains_key(&13));
    rig.ingest(
        r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"777"}}"#,
    );
    assert_eq!(asks(&rig), 2);
    for raw in rig.recorder.snapshot() {
        if raw.contains("\"getChatInviteLinks\"") {
            assert!(raw.contains("\"creator_user_id\":777"), "{raw}");
        }
    }
}
