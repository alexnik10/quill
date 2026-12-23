//! The member limit for turning topics on comes from the app config
//! (`forum_upgrade_participants_min`), with tdesktop's 200 until it does.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{AccountKey, ChatId};
use crate::platform::MemorySecretStore;
use crate::state::{Session, TopicsLock};
use crate::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHAT: ChatId = ChatId(13);

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    _dir: std::path::PathBuf,
}

impl Rig {
    /// A supergroup the account owns, with one member and topics off.
    fn new() -> Self {
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let recorder = Arc::new(RecordingSender::new());
        let session = Session::new(AccountKey::primary(), sink.clone());
        let driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
        let mut rig = Self {
            driver,
            recorder,
            seq: AtomicU64::new(0),
            sink,
            _dir: dir,
        };
        rig.ingest(
            r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        );
        rig.ingest(
            r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":113,"member_count":1,"status":{"@type":"chatMemberStatusCreator","is_member":true}}}"#,
        );
        rig.ingest(
            r#"{"@type":"updateNewChat","chat":{"id":13,"title":"G","type":{"@type":"chatTypeSupergroup","supergroup_id":113,"is_channel":false},"unread_count":0}}"#,
        );
        rig
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.sink).unwrap())
            .unwrap();
    }

    fn asks(&self) -> Vec<serde_json::Value> {
        self.recorder
            .snapshot()
            .iter()
            .filter(|json| json.contains("\"@type\":\"getApplicationConfig\""))
            .map(|json| serde_json::from_str(json).unwrap())
            .collect()
    }

    fn ask(&mut self) {
        self.driver.fetch_forum_min_members(CHAT).unwrap();
    }

    fn answer(&mut self, members: &str) {
        let extra = self.asks().last().unwrap()["@extra"].clone();
        self.ingest(&format!(
            r#"{{"@type":"jsonValueObject","@extra":{extra},"members":[{members}]}}"#
        ));
    }

    fn refuse(&mut self) {
        let extra = self.asks().last().unwrap()["@extra"].clone();
        self.ingest(&format!(
            r#"{{"@type":"error","@extra":{extra},"code":500,"message":"no"}}"#
        ));
    }

    fn lock(&self) -> Option<TopicsLock> {
        self.driver
            .session
            .group_admin_controls(CHAT)
            .topics
            .expect("the owner's switch")
            .locked
    }
}

fn limit(count: i32) -> String {
    format!(
        r#"{{"@type":"jsonObjectMember","key":"forum_upgrade_participants_min","value":{{"@type":"jsonValueNumber","value":{count}}}}}"#
    )
}

#[test]
fn the_server_limit_opens_topics_to_a_small_group() {
    let mut rig = Rig::new();
    assert_eq!(rig.lock(), Some(TopicsLock::TooFewMembers), "unknown: 200");
    rig.ask();
    rig.ask();
    assert_eq!(rig.asks().len(), 1, "one ask out at a time");
    rig.answer(&limit(1));
    assert_eq!(rig.lock(), None);
    rig.driver.set_group_topics(CHAT, true, false).unwrap();
    assert!(
        rig.recorder
            .snapshot()
            .iter()
            .any(|json| json.contains("toggleSupergroupIsForum"))
    );
}

#[test]
fn a_config_without_the_limit_means_200_and_a_refusal_keeps_the_last() {
    let mut rig = Rig::new();
    rig.ask();
    rig.refuse();
    assert_eq!(rig.driver.session.forum_min_members(), 200);
    rig.ask();
    rig.answer("");
    assert_eq!(rig.driver.session.forum_min_members(), 200);
    rig.ask();
    rig.answer(&limit(1));
    rig.ask();
    assert_eq!(rig.driver.session.forum_min_members(), 1, "kept meanwhile");
    rig.refuse();
    assert_eq!(rig.driver.session.forum_min_members(), 1);
    assert_eq!(rig.asks().len(), 4);
}
