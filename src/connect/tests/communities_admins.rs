//! Connect-driver and envelope tests for TDLib 1.8.72 community
//! administrators and banned members (`getCommunityAdministrators`,
//! `setCommunityMemberAdministratorRights`, `getCommunityBannedMembers`).
use super::super::*;
use super::*;
use crate::connect::communities::{COMMUNITY_BANNED_FIRST_PAGE, COMMUNITY_BANNED_PAGE};
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::platform::MemorySecretStore;
use crate::state::{AdminRightsChange, CommunityMember, CommunityOutcome};
use crate::telegram::client::copy_and_parse;
use crate::telegram::envelope::{CommunityAdminRights, MessageSender};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const OWNED: i64 = 42;
const ADMIN_CAN_PROMOTE: i64 = 44;
const MEMBER: i64 = 43;

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    _dir: std::path::PathBuf,
}

impl Rig {
    fn new() -> Self {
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
        rig.ingest(
            r#"{"@type":"updateCommunity","community":{"@type":"community","id":42,"have_access":true,"name":"Rustaceans","date":1,"status":{"@type":"communityMemberStatusCreator"},"permissions":{"@type":"communityPermissions","can_edit_chat_list":false},"are_chats_collapsed":false}}"#,
        );
        rig.ingest(
            r#"{"@type":"updateCommunity","community":{"@type":"community","id":44,"have_access":true,"name":"ModTeam","date":1,"status":{"@type":"communityMemberStatusAdministrator","can_be_edited":false,"rights":{"@type":"communityAdministratorRights","can_manage_community":true,"can_change_info":true,"can_edit_chat_list":false,"can_promote_members":true,"can_ban_members":true}},"permissions":{"@type":"communityPermissions","can_edit_chat_list":false},"are_chats_collapsed":false}}"#,
        );
        rig.ingest(
            r#"{"@type":"updateCommunity","community":{"@type":"community","id":43,"have_access":true,"name":"Theirs","date":1,"status":{"@type":"communityMemberStatusMember"},"permissions":{"@type":"communityPermissions","can_edit_chat_list":false},"are_chats_collapsed":false}}"#,
        );
        rig
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.sink).unwrap())
            .unwrap();
    }

    fn last(&self) -> Value {
        serde_json::from_str(&self.recorder.snapshot().last().cloned().unwrap()).unwrap()
    }

    fn ok(&mut self, extra: crate::ids::RequestId) {
        self.ingest(&format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0));
    }

    fn error(&mut self, extra: crate::ids::RequestId, message: &str) {
        self.ingest(&format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"{message}"}}"#,
            extra.0
        ));
    }

    fn outcome(&mut self) -> Option<CommunityOutcome> {
        self.driver.session.communities.take_outcome()
    }
}

#[test]
fn parsed_community_tracks_is_administrator_and_can_promote_members() {
    let rig = Rig::new();
    let owned = rig.driver.session.groups.communities.get(&OWNED).unwrap();
    assert!(owned.is_owner);
    assert!(owned.is_administrator);
    assert!(owned.can_promote_members);
    assert!(owned.can_ban_members);

    let admin = rig
        .driver
        .session
        .groups
        .communities
        .get(&ADMIN_CAN_PROMOTE)
        .unwrap();
    assert!(!admin.is_owner);
    assert!(admin.is_administrator);
    assert!(admin.can_promote_members);
    assert!(admin.can_change_info);
    assert!(!admin.can_edit_chat_list);
    assert!(admin.can_ban_members);

    let member = rig.driver.session.groups.communities.get(&MEMBER).unwrap();
    assert!(!member.is_owner);
    assert!(!member.is_administrator);
    assert!(!member.can_promote_members);
}

#[test]
fn fetch_community_administrators_lifecycle_and_stale_drop() {
    let mut rig = Rig::new();
    let req1 = rig
        .driver
        .fetch_community_administrators(OWNED)
        .unwrap()
        .expect("sent");
    let v = rig.last();
    assert_eq!(v["@type"], "getCommunityAdministrators");
    assert_eq!(v["community_id"], OWNED);

    // Dedup while loading.
    assert!(
        rig.driver
            .fetch_community_administrators(OWNED)
            .unwrap()
            .is_none()
    );

    // Wrong request id is dropped.
    rig.ingest(
        r#"{"@type":"communityAdministrators","@extra":"999999","administrators":[{"@type":"communityAdministrator","user_id":1,"status":{"@type":"communityMemberStatusCreator"}}]}"#,
    );
    assert!(
        rig.driver
            .session
            .communities
            .administrators(OWNED)
            .is_loading()
    );

    // Matching request id populates creator + admin.
    rig.ingest(&format!(
        r#"{{"@type":"communityAdministrators","@extra":"{}","administrators":[
            {{"@type":"communityAdministrator","user_id":10,"status":{{"@type":"communityMemberStatusCreator"}}}},
            {{"@type":"communityAdministrator","user_id":20,"status":{{"@type":"communityMemberStatusAdministrator","can_be_edited":true,"rights":{{"@type":"communityAdministratorRights","can_manage_community":true,"can_change_info":true,"can_edit_chat_list":true,"can_promote_members":false,"can_ban_members":true}}}}}}
        ]}}"#,
        req1.0
    ));
    let admins = rig
        .driver
        .session
        .communities
        .administrators(OWNED)
        .data()
        .expect("ready");
    assert_eq!(admins.len(), 2);
    assert!(admins[0].is_creator);
    assert_eq!(admins[0].user_id, 10);
    assert_eq!(admins[0].rights, CommunityAdminRights::ALL);
    assert!(!admins[1].is_creator);
    assert!(admins[1].can_be_edited);
    assert!(admins[1].rights.can_change_info);
    assert!(admins[1].rights.can_edit_chat_list);
    assert!(!admins[1].rights.can_promote_members);
    assert!(admins[1].rights.can_ban_members);

    // Refetch failure preserves stale data.
    let req2 = rig
        .driver
        .fetch_community_administrators(OWNED)
        .unwrap()
        .expect("refetch");
    rig.error(req2, "RIGHTS_REQUIRED");
    let fetch = rig.driver.session.communities.administrators(OWNED);
    assert!(fetch.error().is_some());
    assert_eq!(fetch.data().map(Vec::len), Some(2));
}

#[test]
fn set_community_admin_rights_promote_edit_dismiss_and_errors() {
    let mut rig = Rig::new();
    let rights = CommunityAdminRights {
        can_change_info: true,
        can_edit_chat_list: true,
        can_promote_members: false,
        can_ban_members: true,
    };
    let req = rig
        .driver
        .set_community_admin_rights(OWNED, 20, rights, AdminRightsChange::Promote)
        .unwrap()
        .expect("sent");
    let v = rig.last();
    assert_eq!(v["@type"], "setCommunityMemberAdministratorRights");
    assert_eq!(v["community_id"], OWNED);
    assert_eq!(v["user_id"], 20);
    assert_eq!(v["rights"]["can_manage_community"], true);
    assert_eq!(v["rights"]["can_change_info"], true);
    assert_eq!(v["rights"]["can_edit_chat_list"], true);
    assert_eq!(v["rights"]["can_promote_members"], false);
    assert_eq!(v["rights"]["can_ban_members"], true);

    // Duplicate in-flight for the same user is rejected.
    assert!(
        rig.driver
            .set_community_admin_rights(OWNED, 20, rights, AdminRightsChange::Edit)
            .unwrap()
            .is_none()
    );

    rig.ok(req);
    assert_eq!(
        rig.outcome(),
        Some(CommunityOutcome::AdminRightsSaved {
            community_id: OWNED,
            user_id: 20,
            change: AdminRightsChange::Promote,
        })
    );

    // Dismiss sends null rights.
    let req_dismiss = rig
        .driver
        .set_community_admin_rights(
            OWNED,
            20,
            CommunityAdminRights::default(),
            AdminRightsChange::Dismiss,
        )
        .unwrap()
        .expect("dismiss sent");
    let v = rig.last();
    assert_eq!(v["rights"], Value::Null);
    rig.error(req_dismiss, "USER_NOT_MUTUAL_CONTACT");
    assert!(matches!(
        rig.outcome(),
        Some(CommunityOutcome::AdminRightsFailed {
            community_id: OWNED,
            user_id: 20,
            ref reason,
        }) if !reason.is_empty()
    ));
}

#[test]
fn fetch_community_banned_members_pagination_query_reset_and_unban() {
    let mut rig = Rig::new();
    let req1 = rig
        .driver
        .fetch_community_banned_members(OWNED, "", false)
        .unwrap()
        .expect("page 1");
    let v = rig.last();
    assert_eq!(v["@type"], "getCommunityBannedMembers");
    assert_eq!(v["query"], "");
    assert_eq!(v["offset"], 0);
    assert_eq!(v["limit"], COMMUNITY_BANNED_FIRST_PAGE);

    rig.ingest(&format!(
        r#"{{"@type":"communityBannedMembers","@extra":"{}","total_count":3,"members":[
            {{"@type":"communityBannedMember","member_id":{{"@type":"messageSenderUser","user_id":101}},"banned_by_user_id":10,"ban_date":1700000000}},
            {{"@type":"communityBannedMember","member_id":{{"@type":"messageSenderChat","chat_id":202}},"banned_by_user_id":10,"ban_date":1700000100}}
        ]}}"#,
        req1.0
    ));
    let state = rig
        .driver
        .session
        .communities
        .banned_members(OWNED)
        .expect("state");
    let list = state.list.data().expect("page 1 ready");
    assert_eq!(list.members.len(), 2);
    assert_eq!(list.members[0].member, MessageSender::User { user_id: 101 });
    assert_eq!(list.members[1].member, MessageSender::Chat { chat_id: 202 });
    assert!(list.has_more());
    assert_eq!(list.next_offset(), 2);

    // Fetch next page, and unban user 101 while page 2 is in flight.
    let req2 = rig
        .driver
        .fetch_community_banned_members(OWNED, "", true)
        .unwrap()
        .expect("page 2");
    let v = rig.last();
    assert_eq!(v["offset"], 2);
    assert_eq!(v["limit"], COMMUNITY_BANNED_PAGE);

    let unban_req = rig
        .driver
        .unban_community_member(OWNED, CommunityMember::User(101))
        .unwrap()
        .expect("unban sent");
    let v = rig.last();
    assert_eq!(v["@type"], "toggleCommunityMemberIsBanned");
    assert_eq!(v["is_banned"], false);
    rig.ok(unban_req);

    // Page 2 arrives (even if it echoed 101, 101 must not come back).
    rig.ingest(&format!(
        r#"{{"@type":"communityBannedMembers","@extra":"{}","total_count":3,"members":[
            {{"@type":"communityBannedMember","member_id":{{"@type":"messageSenderUser","user_id":101}},"banned_by_user_id":10,"ban_date":1700000000}},
            {{"@type":"communityBannedMember","member_id":{{"@type":"messageSenderUser","user_id":103}},"banned_by_user_id":10,"ban_date":1700000200}}
        ]}}"#,
        req2.0
    ));
    let members = &rig
        .driver
        .session
        .communities
        .banned_members(OWNED)
        .unwrap()
        .list
        .data()
        .unwrap()
        .members;
    assert_eq!(
        members.iter().map(|m| m.member).collect::<Vec<_>>(),
        vec![
            MessageSender::Chat { chat_id: 202 },
            MessageSender::User { user_id: 103 },
        ]
    );

    // Starting a new query drops any late answer for the previous query.
    let req_old = rig
        .driver
        .fetch_community_banned_members(OWNED, "alice", false)
        .unwrap()
        .expect("alice");
    let req_new = rig
        .driver
        .fetch_community_banned_members(OWNED, "bob", false)
        .unwrap()
        .expect("bob");
    rig.ingest(&format!(
        r#"{{"@type":"communityBannedMembers","@extra":"{}","total_count":1,"members":[{{"@type":"communityBannedMember","member_id":{{"@type":"messageSenderUser","user_id":999}},"banned_by_user_id":10,"ban_date":1}}]}}"#,
        req_old.0
    ));
    assert!(
        rig.driver
            .session
            .communities
            .banned_members(OWNED)
            .unwrap()
            .list
            .is_loading()
    );
    rig.ingest(&format!(
        r#"{{"@type":"communityBannedMembers","@extra":"{}","total_count":0,"members":[]}}"#,
        req_new.0
    ));
    let state = rig
        .driver
        .session
        .communities
        .banned_members(OWNED)
        .unwrap();
    assert_eq!(state.query, "bob");
    assert_eq!(state.list.data().unwrap().members.len(), 0);
    assert!(!state.list.data().unwrap().has_more());
}
