//! "Edit group" > Topics on a group with one member, through the real
//! window over a live driver whose `tdjson` only records: the switch
//! follows the server's `forum_upgrade_participants_min`.

#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::connect::{LiveConnect, prepare_connect};
use quill::credentials::TelegramCredentials;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{AccountKey, ChatId};
use quill::platform::MemorySecretStore;
use quill::telegram::client::{OwnedEnvelope, copy_and_parse};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const GROUP: ChatId = ChatId(-1_000_016);

struct Rig {
    app: Entity<QuillApp>,
    vcx: VisualTestContext,
    answers: std::sync::mpsc::Sender<OwnedEnvelope>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new(cx: &mut TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        cx.update(crate::ui::keybindings::bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let demo = crate::ui::screenshot_demo::ScreenshotDemo::named("ready-chats");
        let handle = cx.open_window(size(px(1500.), px(1600.)), move |window, cx| {
            let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
            *slot_in.borrow_mut() = Some(view.clone());
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        });
        let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let dir = quill::scratch::unique_dir("quill-topics-limit");
        let credentials = TelegramCredentials {
            api_id: 99,
            api_hash: "unit-test-hash-not-for-network".into(),
        };
        let prepared = prepare_connect(
            &dir,
            AccountKey::primary(),
            &MemorySecretStore::new(),
            &credentials,
        )
        .expect("prepare");
        let (live, answers) = LiveConnect::stub(credentials, prepared, sink.clone()).expect("stub");
        let mut rig = Self {
            app,
            vcx,
            answers,
            seq: AtomicU64::new(0),
            sink,
            dir,
        };
        rig.app.update(&mut rig.vcx, |app, cx| {
            app.demo_session = None;
            app.live = Some(live);
            cx.notify();
        });
        rig.take(json!({"@type": "updateAuthorizationState",
            "authorization_state": {"@type": "authorizationStateReady"}}));
        rig.take(
            json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
            "id": 16, "member_count": 1,
            "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
        );
        rig.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": GROUP.0,
            "title": "Just me", "unread_count": 0,
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 16, "is_channel": false},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "9", "is_pinned": false}]}}),
        );
        rig
    }

    /// `value` arrives from TDLib and the app's own pump takes it in;
    /// nothing here notifies or renders.
    fn take(&mut self, value: Value) {
        let parsed =
            copy_and_parse(&value.to_string(), &self.seq, &self.sink).expect("a parsed answer");
        self.answers.send(parsed).expect("the app holds the bridge");
        self.app.update(&mut self.vcx, |app, cx| {
            app.poll_pass(cx);
        });
        self.vcx.run_until_parked();
    }

    fn sent(&mut self, kind: &str) -> Vec<Value> {
        self.app.read_with(&self.vcx, |app, _| {
            app.live
                .as_ref()
                .map(|live| live.stub_sent())
                .unwrap_or_default()
                .iter()
                .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
                .filter(|ask| ask["@type"] == kind)
                .collect()
        })
    }

    fn click(&mut self, id: impl Into<gpui_kit::ElementId>) {
        let id = id.into();
        let at = self
            .vcx
            .update(|window, _| window.find(id).bounds().center());
        self.vcx.simulate_click(at, Modifiers::default());
        self.vcx.run_until_parked();
    }

    /// The group's info panel, then its "Manage" button.
    fn edit_group(&mut self) {
        self.app.update_in(&mut self.vcx, |app, window, cx| {
            app.select_listed_chat(GROUP, window, cx);
            let target = app
                .session()
                .and_then(|s| s.chat_info_target(GROUP))
                .expect("group info");
            app.open_info_panel_target(target, window, cx);
        });
        self.vcx.run_until_parked();
        self.click("info-panel-manage");
    }
}

#[gpui_kit::test]
fn a_one_member_group_can_turn_topics_on_when_the_server_says_so(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.edit_group();
    rig.click(("b7-topics", 1u64));
    assert!(
        rig.sent("toggleSupergroupIsForum").is_empty(),
        "locked while the limit is unknown"
    );
    let ask = rig.sent("getApplicationConfig");
    let ask = ask.last().expect("the box asks for the limit");
    rig.take(
        json!({"@type": "jsonValueObject", "@extra": ask["@extra"], "members": [
        {"@type": "jsonObjectMember", "key": "forum_upgrade_participants_min",
         "value": {"@type": "jsonValueNumber", "value": 1}}]}),
    );
    rig.click(("b7-topics", 1u64));
    let toggles = rig.sent("toggleSupergroupIsForum");
    assert_eq!(toggles.len(), 1, "the switch is on offer");
    assert_eq!(toggles[0]["is_forum"], true);
}
