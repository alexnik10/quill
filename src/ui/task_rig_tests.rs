//! Two rigs for tests of a whole task: the `ready-chats` demo window, and
//! the same window over a live driver whose `tdjson` only records.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::recording_state::{CaptureFor, CaptureMedia};
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use quill::connect::{LiveConnect, prepare_connect};
use quill::credentials::TelegramCredentials;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{AccountKey, ChatId, FileId};
use quill::platform::MemorySecretStore;
use quill::telegram::client::{OwnedEnvelope, copy_and_parse};
use quill::telegram::envelope::{MessageContent, StickerFormat, StickerItem};
use quill::voice::VoiceCapture;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

// ------------------------------------------------------------ the demo rig

pub(super) const CHAT: ChatId = ChatId(11);

pub(super) const OTHER: ChatId = ChatId(12);

pub(super) const EMOJI: &str = "\u{1fae0}";

pub(super) fn window_with(
    cx: &mut TestAppContext,
    demo: &'static str,
) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1200.), px(800.)), move |window, cx| {
        let view = cx
            .new(|cx| QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named(demo))));
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        *slot_in.borrow_mut() = Some(view.clone());
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.update(|window, _| window.activate_window());
    frames(&mut vcx);
    (app, vcx)
}

pub(super) fn demo_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    let (app, mut vcx) = window_with(cx, "ready-chats");
    app.update_in(&mut vcx, |app, window, cx| {
        app.select_listed_chat(CHAT, window, cx)
    });
    frames(&mut vcx);
    (app, vcx)
}

pub(super) fn frames(vcx: &mut VisualTestContext) {
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
        vcx.run_until_parked();
    }
}

pub(super) fn focus_field(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        app.composer.update(cx, |input, cx| input.focus(window, cx));
    });
}

pub(super) fn typed(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, text: &str) {
    focus_field(app, vcx);
    vcx.simulate_input(text);
    frames(vcx);
}

pub(super) fn field(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> String {
    app.read_with(vcx, |app, cx| app.composer.read(cx).value().to_string())
}

/// A voice message being recorded in the open chat (no microphone).
pub(super) fn record(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update(vcx, |app, cx| {
        let path = std::env::temp_dir().join("quill-pickers-audit.ogg");
        app.hold_capture(
            CaptureMedia::Voice(VoiceCapture::preview(path, 42, vec![4, 8, 12])),
            CaptureFor::Message,
        );
        cx.notify();
    });
    frames(vcx);
}

/// The captions of the voice messages in the open demo chat.
pub(super) fn voice_captions(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> Vec<String> {
    app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|session| session.histories.get(&CHAT.0))
            .map(|history| {
                history
                    .ordered()
                    .into_iter()
                    .filter_map(|message| match &message.content {
                        MessageContent::VoiceNote(voice) => Some(voice.caption.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

pub(super) fn edit_last(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) {
    app.update_in(vcx, |app, window, cx| {
        let edit = app
            .session()
            .and_then(|session| session.last_editable_message(CHAT))
            .expect("the chat has an own message");
        app.begin_edit(edit, window, cx);
    });
    frames(vcx);
}

pub(super) fn sticker(id: i64) -> StickerItem {
    StickerItem {
        custom_emoji_id: None,
        id,
        set_id: 1,
        emoji: EMOJI.into(),
        width: 512,
        height: 512,
        format: StickerFormat::Webp,
        file_id: FileId(0),
        thumb_file_id: None,
        thumb_width: 0,
        thumb_height: 0,
        premium: None,
    }
}

// ------------------------------------------------------------ the live rig

pub(super) const FORUM: ChatId = ChatId(-1_000_016);

pub(super) const GROUP: ChatId = ChatId(-1_000_017);

pub(super) const CHANNEL: ChatId = ChatId(-1_000_018);

pub(super) const BOT_CHAT: ChatId = ChatId(71);

pub(super) struct Live {
    pub(super) app: Entity<QuillApp>,
    pub(super) vcx: VisualTestContext,
    answers: std::sync::mpsc::Sender<OwnedEnvelope>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    dir: std::path::PathBuf,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Live {
    /// Signed in with a forum, a group, a channel of ours and a bot.
    pub(super) fn new(cx: &mut TestAppContext) -> Self {
        let (app, mut vcx) = window_with(cx, "ready-chats");
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let dir = quill::scratch::unique_dir("quill-pickers-audit");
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
        app.update(&mut vcx, |app, cx| {
            app.demo_session = None;
            app.live = Some(live);
            cx.notify();
        });
        let mut rig = Self {
            app,
            vcx,
            answers,
            seq: AtomicU64::new(0),
            sink,
            dir,
        };
        rig.take(json!({"@type": "updateAuthorizationState",
            "authorization_state": {"@type": "authorizationStateReady"}}));
        for (id, first, username) in [(81, "Alice", "alice_a"), (82, "Bob", "bob_b")] {
            rig.take(
                json!({"@type": "updateUser", "user": {"@type": "user", "id": id,
                "first_name": first, "last_name": "", "type": {"@type": "userTypeRegular"},
                "usernames": {"@type": "usernames", "active_usernames": [username],
                    "disabled_usernames": [], "editable_username": username}}}),
            );
        }
        rig.take(
            json!({"@type": "updateUser", "user": {"@type": "user", "id": 71,
            "first_name": "Orders", "last_name": "", "type": {"@type": "userTypeBot"}}}),
        );
        for (id, forum, channel, status) in [
            (16, true, false, json!({"@type": "chatMemberStatusMember"})),
            (17, false, false, json!({"@type": "chatMemberStatusMember"})),
            (
                18,
                false,
                true,
                json!({"@type": "chatMemberStatusCreator", "is_member": true}),
            ),
        ] {
            rig.take(
                json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
                "id": id, "is_forum": forum, "is_channel": channel, "status": status}}),
            );
            rig.take(json!({"@type": "updateNewChat", "chat": {"@type": "chat",
                "id": -1_000_000 - id, "title": format!("Chat {id}"), "unread_count": 0,
                "view_as_topics": forum,
                "default_disable_notification": channel,
                "permissions": {"@type": "chatPermissions", "can_send_basic_messages": true,
                    "can_send_other_messages": true},
                "type": {"@type": "chatTypeSupergroup", "supergroup_id": id,
                    "is_channel": channel},
                "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                    "order": id.to_string(), "is_pinned": false}]}}));
        }
        rig.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": 71,
            "title": "Orders", "unread_count": 0,
            "type": {"@type": "chatTypePrivate", "user_id": 71},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "9", "is_pinned": false}]}}),
        );
        rig
    }

    pub(super) fn take(&mut self, value: Value) {
        let parsed =
            copy_and_parse(&value.to_string(), &self.seq, &self.sink).expect("a parsed update");
        self.answers.send(parsed).expect("the app holds the bridge");
        self.app.update(&mut self.vcx, |app, cx| {
            app.poll_pass(cx);
        });
        frames(&mut self.vcx);
    }

    pub(super) fn open(&mut self, chat: ChatId) {
        self.app.update_in(&mut self.vcx, |app, window, cx| {
            app.select_listed_chat(chat, window, cx)
        });
        frames(&mut self.vcx);
    }

    /// Every request of `kind` sent so far, oldest first.
    pub(super) fn sent(&mut self, kind: &str) -> Vec<Value> {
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

    /// TDLib answers the newest request of `kind`.
    pub(super) fn answer(&mut self, kind: &str, mut value: Value) {
        let ask = self.sent(kind).pop().unwrap_or_else(|| panic!("no {kind}"));
        value["@extra"] = ask["@extra"].clone();
        self.take(value);
    }
}
