//! A post's comments opened from the channel by its "comments" button, over
//! a live driver whose `tdjson` only records, answered as TDLib answers
//! (issue #1743).

use crate::ui::app::QuillApp;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use quill::connect::{LiveConnect, prepare_connect};
use quill::credentials::TelegramCredentials;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{AccountKey, ChatId, MessageId};
use quill::platform::MemorySecretStore;
use quill::state::{DeepLinkAction, OlderEnd};
use quill::telegram::client::{OwnedEnvelope, copy_and_parse};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHANNEL: i64 = 13;
const GROUP: i64 = 14;
const POST: i64 = 101;
const ROOT: i64 = 501;

fn photo(id: i64, chat: i64, album: i64) -> Value {
    json!({"@type": "message", "id": id, "chat_id": chat, "is_outgoing": false,
        "date": 1_790_000_000 + id, "media_album_id": album.to_string(),
        "content": {"@type": "messagePhoto", "photo": {"@type": "photo", "sizes": [
            {"@type": "photoSize", "type": "m", "width": 240, "height": 160,
             "photo": {"@type": "file", "id": id, "size": 10, "expected_size": 10,
                "local": {"@type": "localFile", "path": "", "is_downloading_completed": false},
                "remote": {"@type": "remoteFile", "id": "r", "unique_id": format!("u{id}")}}}]},
            "caption": {"@type": "formattedText", "text": "Five titles", "entities": []}}})
}

fn comment(id: i64) -> Value {
    json!({"@type": "message", "id": id, "chat_id": GROUP, "is_outgoing": false,
        "date": 1_790_000_000 + id,
        "topic_id": {"@type": "messageTopicThread", "message_thread_id": ROOT},
        "content": {"@type": "messageText", "text": {"@type": "formattedText",
            "text": "A comment with enough words to take a line of its own here",
            "entities": []}}})
}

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
    /// The channel open, showing its post with a "comments" button.
    fn new(cx: &mut TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        cx.update(crate::ui::keybindings::bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let demo = crate::ui::screenshot_demo::ScreenshotDemo::named("ready-chats");
        let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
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
        let dir = quill::scratch::unique_dir("quill-thread-open");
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
        for (id, title, is_channel) in [(CHANNEL, "News", true), (GROUP, "News chat", false)] {
            rig.take(
                json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
                "id": id, "is_channel": is_channel,
                "status": {"@type": "chatMemberStatusMember"}}}),
            );
            rig.take(
                json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": id,
                "title": title, "unread_count": 0,
                "type": {"@type": "chatTypeSupergroup", "supergroup_id": id,
                    "is_channel": is_channel},
                "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                    "order": id.to_string(), "is_pinned": false}]}}),
            );
        }
        rig.app.update_in(&mut rig.vcx, |app, window, cx| {
            app.select_listed_chat(ChatId(CHANNEL), window, cx);
        });
        rig.frame();
        let mut post = photo(POST, CHANNEL, 0);
        post["interaction_info"] = json!({"@type": "messageInteractionInfo", "view_count": 3,
            "reply_info": {"@type": "messageReplyInfo", "reply_count": 2,
                "recent_replier_ids": [], "last_read_inbox_message_id": 0,
                "last_read_outbox_message_id": 0, "last_message_id": 0}});
        rig.answer(
            "getChatHistory",
            json!({"@type": "messages", "total_count": 1, "messages": [post]}),
        );
        rig
    }

    fn take(&mut self, value: Value) {
        let parsed =
            copy_and_parse(&value.to_string(), &self.seq, &self.sink).expect("a parsed answer");
        self.answers.send(parsed).expect("the app holds the bridge");
        self.app.update(&mut self.vcx, |app, cx| {
            app.poll_pass(cx);
        });
        self.frame();
    }

    fn frame(&mut self) {
        for _ in 0..4 {
            self.vcx.run_until_parked();
            self.vcx.update(|window, cx| window.render_frame(cx));
        }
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

    fn answer(&mut self, kind: &str, mut answer: Value) {
        let ask = self.sent(kind).pop().unwrap_or_else(|| panic!("no {kind}"));
        answer["@extra"] = ask["@extra"].clone();
        self.take(answer);
    }

    /// Answer `getMessageThread` with the post as the discussion group
    /// holds it.
    fn thread_info(&mut self, root: Vec<Value>) {
        self.answer(
            "getMessageThread",
            json!({"@type": "messageThreadInfo", "chat_id": GROUP, "message_thread_id": ROOT,
                "reply_info": {"@type": "messageReplyInfo", "reply_count": 2,
                    "recent_replier_ids": [], "last_read_inbox_message_id": 0,
                    "last_read_outbox_message_id": 0, "last_message_id": 0},
                "unread_message_count": 0, "messages": root}),
        );
    }

    /// Answer every `getMessageThreadHistory` as TDLib does over `replies`
    /// (ascending ids): an empty page asked for with the channel is an error.
    fn serve_history(&mut self, replies: &[i64]) {
        let mut served = 0;
        while let Some(ask) = self.sent("getMessageThreadHistory").get(served).cloned() {
            served += 1;
            assert!(served < 10, "paging does not end");
            let from = ask["from_message_id"].as_i64().unwrap_or(0);
            let page: Vec<Value> = replies
                .iter()
                .rev()
                .filter(|id| from == 0 || **id < from)
                .take(30)
                .map(|id| comment(*id))
                .collect();
            let answer = if page.is_empty() && ask["chat_id"] == CHANNEL {
                json!({"@type": "error", "@extra": ask["@extra"], "code": 500,
                    "message": "Receive messages in an unexpected chat"})
            } else {
                json!({"@type": "messages", "@extra": ask["@extra"], "total_count": -1,
                    "messages": page})
            };
            self.take(answer);
        }
    }

    fn open_comments(&mut self) {
        let bar = self
            .vcx
            .debug_bounds("reply-bar-101")
            .expect("the comments button");
        self.vcx.simulate_click(bar.center(), Modifiers::default());
        self.frame();
    }

    /// The first row of the list and whether an older page failed.
    fn state(&mut self) -> (Option<i64>, bool) {
        self.app.read_with(&self.vcx, |app, _| {
            let first = app.history.rows.first().and_then(|row| row.first_id());
            let failed = app
                .session()
                .and_then(|s| s.threads.thread.as_ref())
                .is_some_and(|t| t.history.older == OlderEnd::Failed);
            (first.map(|id| id.0), failed)
        })
    }
}

#[gpui_kit::test]
fn the_comments_of_a_photo_post_open_under_the_post(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.open_comments();
    rig.thread_info(vec![photo(ROOT, GROUP, 0)]);
    rig.serve_history(&[502, 503]);
    assert_eq!(rig.state(), (Some(ROOT), false));
}

#[gpui_kit::test]
fn a_post_without_comments_opens_on_the_post(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.open_comments();
    rig.thread_info(vec![photo(ROOT, GROUP, 0)]);
    rig.serve_history(&[]);
    assert_eq!(rig.state(), (Some(ROOT), false));
    let failed = rig.app.read_with(&rig.vcx, |app, _| {
        app.session().is_some_and(|s| s.thread_unavailable())
    });
    assert!(!failed, "no error pane");
}

/// A second visit loads the thread afresh, the post first again.
#[gpui_kit::test]
fn the_thread_opens_the_same_way_a_second_time(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.open_comments();
    rig.thread_info(vec![photo(ROOT, GROUP, 0)]);
    rig.serve_history(&[502]);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.leave_thread_view(window, cx);
    });
    rig.frame();
    let asked = rig.sent("getMessageThread").len();
    rig.open_comments();
    assert_eq!(rig.sent("getMessageThread").len(), asked + 1);
    rig.thread_info(vec![photo(ROOT, GROUP, 0)]);
    let ask = rig.sent("getMessageThreadHistory").pop().expect("history");
    rig.take(
        json!({"@type": "messages", "@extra": ask["@extra"], "total_count": -1,
        "messages": [comment(502)]}),
    );
    let ask = rig.sent("getMessageThreadHistory").pop().expect("older");
    rig.take(
        json!({"@type": "messages", "@extra": ask["@extra"], "total_count": -1,
        "messages": []}),
    );
    assert_eq!(rig.state(), (Some(ROOT), false));
}

/// A link to a comment (`?comment=`) lands on that comment, not on the
/// newest one (tdesktop `showRepliesForMessage`).
#[gpui_kit::test]
fn a_link_to_a_comment_lands_on_it(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let link = DeepLinkAction::OpenChatById {
        chat_id: GROUP,
        message_id: 540,
        media_timestamp: None,
        thread_id: Some(ROOT),
    };
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.select_listed_chat(ChatId(GROUP), window, cx);
        app.finish_typed_link(ChatId(GROUP), &link, window, cx);
    });
    rig.frame();
    rig.thread_info(vec![photo(ROOT, GROUP, 0)]);
    let ask = rig.sent("getMessageThreadHistory").pop().expect("history");
    let newest: Vec<Value> = (531..=560).rev().map(comment).collect();
    rig.take(
        json!({"@type": "messages", "@extra": ask["@extra"], "total_count": -1,
        "messages": newest}),
    );
    let in_view = rig.app.read_with(&rig.vcx, |app, _| {
        let row = app
            .history
            .rows
            .iter()
            .position(|row| row.first_id() == Some(MessageId(540)));
        row.zip(app.history.scroll_view_probe.get())
            .is_some_and(|(row, (first, last))| first <= row && row <= last)
    });
    assert!(in_view, "the linked comment is on screen");
}

fn delete(ids: &[i64]) -> Value {
    json!({"@type": "updateDeleteMessages", "chat_id": GROUP, "message_ids": ids,
        "is_permanent": true, "from_cache": false})
}

impl Rig {
    /// Comments open with older ones still to load, the root `root`.
    fn open_partly_loaded(&mut self, root: Vec<Value>) {
        self.open_comments();
        self.thread_info(root);
        let ask = self.sent("getMessageThreadHistory").pop().expect("history");
        let page: Vec<Value> = (531..=560).rev().map(comment).collect();
        self.take(
            json!({"@type": "messages", "@extra": ask["@extra"], "total_count": -1,
            "messages": page}),
        );
    }

    fn view(&mut self) -> (bool, Option<i64>, String) {
        self.app.read_with(&self.vcx, |app, _| {
            (
                app.session().is_some_and(|s| s.threads.thread.is_some()),
                app.session().and_then(|s| s.open_chat_id()).map(|c| c.0),
                app.connection.status_note().to_string(),
            )
        })
    }
}

/// tdesktop leaves the comments when their post is deleted
/// (`showBackFromStack` on the root's destruction).
#[gpui_kit::test]
fn deleting_the_post_leaves_its_comments(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.open_partly_loaded(vec![photo(ROOT, GROUP, 0)]);
    rig.take(delete(&[ROOT]));
    let (open, chat, note) = rig.view();
    assert!(!open, "the thread view is left");
    assert_eq!(chat, Some(CHANNEL));
    assert!(note.contains("deleted"), "{note}");
}

/// An album root stays while any part of it is left.
#[gpui_kit::test]
fn an_album_post_stays_until_every_part_is_deleted(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.open_partly_loaded(vec![photo(ROOT, GROUP, 7), photo(ROOT - 1, GROUP, 7)]);
    rig.take(delete(&[ROOT - 1]));
    assert!(rig.view().0, "one picture is left");
    rig.take(delete(&[ROOT]));
    assert!(!rig.view().0);
}

/// What was typed under the deleted post is not dropped without a word.
#[gpui_kit::test]
fn a_comment_typed_under_a_deleted_post_is_kept(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.open_partly_loaded(vec![photo(ROOT, GROUP, 0)]);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.composer
            .update(cx, |input, cx| input.set_value("My two cents", window, cx));
    });
    rig.frame();
    rig.take(delete(&[ROOT]));
    let (open, _, note) = rig.view();
    assert!(!open);
    assert!(note.contains("copied"), "{note}");
    let copied = rig
        .vcx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("My two cents"));
}

/// Comments opened from a post inside the discussion group itself: leaving
/// them for the deleted post must not jump to it, which ends as "This
/// message is unavailable" over the note that the comment was copied.
#[gpui_kit::test]
fn a_thread_of_the_same_group_leaves_without_jumping_to_the_deleted_post(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.select_listed_chat(ChatId(GROUP), window, cx);
    });
    rig.frame();
    rig.answer(
        "getChatHistory",
        json!({"@type": "messages", "total_count": 1, "messages": [photo(ROOT, GROUP, 0)]}),
    );
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.open_thread_view(ChatId(GROUP), MessageId(ROOT), window, cx);
    });
    rig.frame();
    rig.thread_info(vec![photo(ROOT, GROUP, 0)]);
    rig.serve_history(&[502]);
    rig.app.update_in(&mut rig.vcx, |app, window, cx| {
        app.composer
            .update(cx, |input, cx| input.set_value("My two cents", window, cx));
    });
    rig.frame();
    let asks = |rig: &mut Rig| rig.sent("getMessage").len() + rig.sent("getChatHistory").len();
    let before = asks(&mut rig);
    rig.take(delete(&[ROOT]));
    let (open, chat, note) = rig.view();
    assert!(!open, "the thread view is left");
    assert_eq!(chat, Some(GROUP));
    assert!(note.contains("copied"), "{note}");
    assert_eq!(asks(&mut rig), before, "nothing asks for the deleted post");
}
