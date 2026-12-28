//! "Go To Message" in a forum, the way the reporter of issue 1689 does it,
//! through the real window over a live driver whose `tdjson` only records.
//! A small server answers what the app sends. Needs the `demo-capture`
//! feature for gpui-kit's test support.
#![cfg(test)]
#![cfg(feature = "demo-capture")]

use crate::ui::app::QuillApp;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};
use quill::connect::{LiveConnect, prepare_connect};
use quill::credentials::TelegramCredentials;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{AccountKey, ChatId, FileId, MessageId};
use quill::platform::MemorySecretStore;
use quill::state::SharedMediaTab;
use quill::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

pub(crate) const FORUM: ChatId = ChatId(-1_000_016);
/// "Photos": a photo, a GIF, a photo, then 110 texts.
pub(crate) const PHOTOS: i32 = 3;
pub(crate) const TALK: i32 = 7;
pub(crate) const OLD_PHOTO: i64 = 1_001;

fn topic_of(id: i64) -> i32 {
    if id < 2_000 { PHOTOS } else { TALK }
}

fn all_ids() -> Vec<i64> {
    (1_001..1_114).chain(2_000..2_060).collect()
}

fn file(id: i64) -> Value {
    json!({"@type": "file", "id": id, "size": 24, "expected_size": 24,
        "local": {"@type": "localFile", "path": "", "can_be_downloaded": true,
            "is_downloading_active": false, "is_downloading_completed": false},
        "remote": {"@type": "remoteFile", "id": "", "unique_id": format!("u{id}")}})
}

fn content(id: i64) -> Value {
    let caption = json!({"@type": "formattedText", "text": "", "entities": []});
    match id {
        1_001 | 1_003 => json!({"@type": "messagePhoto", "caption": caption,
            "has_spoiler": false, "is_secret": false,
            "photo": {"@type": "photo", "sizes": [{"@type": "photoSize", "type": "x",
                "width": 800, "height": 600, "photo": file(id)}]}}),
        1_002 => json!({"@type": "messageAnimation", "caption": caption,
            "has_spoiler": false, "is_secret": false,
            "animation": {"@type": "animation", "duration": 2, "width": 320, "height": 240,
                "file_name": "g.mp4", "mime_type": "video/mp4", "animation": file(id)}}),
        // "Talk" has one photo of its own.
        2_001 => json!({"@type": "messagePhoto", "caption": caption,
            "has_spoiler": false, "is_secret": false,
            "photo": {"@type": "photo", "sizes": [{"@type": "photoSize", "type": "x",
                "width": 800, "height": 600, "photo": file(id)}]}}),
        _ => json!({"@type": "messageText", "text":
            {"@type": "formattedText", "text": format!("message {id}"), "entities": []}}),
    }
}

pub(crate) fn message(id: i64) -> Value {
    json!({"@type": "message", "id": id, "chat_id": FORUM.0, "is_outgoing": false,
        "date": 1_790_000_000 + id,
        "sender_id": {"@type": "messageSenderUser", "user_id": 81},
        "topic_id": {"@type": "messageTopicForum", "forum_topic_id": topic_of(id)},
        "content": content(id)})
}

/// TDLib's window: newest first, `offset` rows newer than `from`.
fn page(mut ids: Vec<i64>, from: i64, offset: i64, limit: i64) -> Vec<i64> {
    ids.sort_unstable_by(|a, b| b.cmp(a));
    let start = if from == 0 {
        0
    } else {
        let at = ids.iter().position(|id| *id <= from).unwrap_or(ids.len());
        (at as i64 + offset).max(0) as usize
    };
    ids.into_iter().skip(start).take(limit as usize).collect()
}

fn topic(id: i32, name: &str) -> Value {
    json!({"@type": "forumTopic", "info": {"@type": "forumTopicInfo", "chat_id": FORUM.0,
        "forum_topic_id": id, "name": name,
        "icon": {"@type": "forumTopicIcon", "color": 16766590, "custom_emoji_id": "0"},
        "is_general": false, "is_closed": false, "is_hidden": false},
        "order": id.to_string(), "is_pinned": false, "unread_count": 0,
        "unread_mention_count": i32::from(id == PHOTOS),
        "last_read_inbox_message_id": 0,
        "notification_settings": {"@type": "chatNotificationSettings",
            "use_default_mute_for": true, "mute_for": 0}})
}

pub(crate) struct Forum {
    pub(crate) app: Entity<QuillApp>,
    pub(crate) vcx: VisualTestContext,
    answers: std::sync::mpsc::Sender<quill::telegram::client::OwnedEnvelope>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    served: usize,
    /// A request type the server does not answer.
    silent: Option<&'static str>,
    dir: std::path::PathBuf,
    /// Answers a test gives itself, ahead of the server's.
    custom: Option<Box<dyn Fn(&Value) -> Option<Value>>>,
}

impl Drop for Forum {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Forum {
    /// The app signed in with the forum in its chat list, on no chat.
    pub(crate) fn new(cx: &mut TestAppContext) -> Self {
        Self::viewed(cx, true)
    }

    /// `as_topics` false: the forum is read as one list ("View as
    /// Messages").
    pub(crate) fn viewed(cx: &mut TestAppContext, as_topics: bool) -> Self {
        Self::served_by(cx, as_topics, None)
    }

    /// Answer `custom` asks a test's own way from here on.
    pub(crate) fn answer_with(&mut self, custom: impl Fn(&Value) -> Option<Value> + 'static) {
        self.custom = Some(Box::new(custom));
    }

    pub(crate) fn served_by(
        cx: &mut TestAppContext,
        as_topics: bool,
        silent: Option<&'static str>,
    ) -> Self {
        cx.update(gpui_kit::init);
        cx.update(crate::ui::keybindings::bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let demo = crate::ui::screenshot_demo::ScreenshotDemo::named("ready-chats");
        let handle = cx.open_window(size(px(1500.), px(800.)), move |window, cx| {
            let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
            *slot_in.borrow_mut() = Some(view.clone());
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        });
        let app: Entity<QuillApp> = slot.borrow().clone().expect("app");
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        // The reporter looks at the window: an inactive one redraws late.
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let dir = quill::scratch::unique_dir("quill-topic-jump");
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
        let mut forum = Self {
            app,
            vcx,
            answers,
            seq: AtomicU64::new(0),
            sink,
            served: 0,
            silent,
            dir,
            custom: None,
        };
        forum.app.update(&mut forum.vcx, |app, cx| {
            app.demo_session = None;
            app.live = Some(live);
            cx.notify();
        });
        forum.take(json!({"@type": "updateAuthorizationState",
            "authorization_state": {"@type": "authorizationStateReady"}}));
        forum.take(
            json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
            "id": 16, "is_forum": true,
            "status": {"@type": "chatMemberStatusMember"}}}),
        );
        forum.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": FORUM.0,
            "title": "Forum", "view_as_topics": as_topics, "unread_count": 0,
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 16, "is_channel": false},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "9", "is_pinned": false}]}}),
        );
        forum.serve();
        forum
    }

    /// `value` arrives from TDLib and the app's own pump takes it in. What
    /// it draws again afterwards is the app's decision: nothing here
    /// notifies or renders, so a missing redraw fails the test.
    pub(crate) fn take(&mut self, value: Value) {
        let parsed =
            copy_and_parse(&value.to_string(), &self.seq, &self.sink).expect("a parsed answer");
        self.answers.send(parsed).expect("the app holds the bridge");
        self.app.update(&mut self.vcx, |app, cx| {
            app.poll_pass(cx);
        });
    }

    pub(crate) fn sent(&mut self) -> Vec<Value> {
        self.app.read_with(&self.vcx, |app, _| {
            app.live
                .as_ref()
                .map(|live| live.stub_sent())
                .unwrap_or_default()
                .iter()
                .filter_map(|raw| serde_json::from_str(raw).ok())
                .collect()
        })
    }

    /// Let the app's own invalidations draw (GPUI's test platform draws a
    /// window that was notified, and no other).
    fn frames(&mut self) {
        for _ in 0..4 {
            self.vcx.run_until_parked();
        }
    }

    /// Draw, answer what the app asked, and again until it asks nothing.
    pub(crate) fn serve(&mut self) {
        for _ in 0..40 {
            self.frames();
            let sent = self.sent();
            if sent.len() == self.served {
                return;
            }
            for ask in sent.iter().skip(self.served) {
                if self.silent != ask["@type"].as_str()
                    && let Some(mut answer) = self
                        .custom
                        .as_ref()
                        .and_then(|custom| custom(ask))
                        .or_else(|| answer(ask))
                {
                    // A server that keeps its answer back.
                    if answer["@type"] == "held" {
                        continue;
                    }
                    answer["@extra"] = ask["@extra"].clone();
                    self.take(answer);
                }
            }
            self.served = sent.len();
        }
        let last: Vec<String> = self
            .sent()
            .iter()
            .rev()
            .take(8)
            .map(|ask| ask.to_string().chars().take(170).collect())
            .collect();
        panic!("the app never stopped asking: {last:#?}");
    }

    pub(crate) fn update<R>(
        &mut self,
        f: impl FnOnce(&mut QuillApp, &mut gpui_kit::Window, &mut gpui_kit::Context<QuillApp>) -> R,
    ) -> R {
        let out = self.app.update_in(&mut self.vcx, f);
        self.serve();
        out
    }

    pub(crate) fn open_forum(&mut self) {
        self.update(|app, window, cx| app.select_listed_chat(FORUM, window, cx));
    }

    pub(crate) fn open_topic(&mut self, topic: i32) {
        self.update(|app, _, cx| app.select_topic_ui(topic, cx));
    }

    /// Group info, then its shared media on `tab`.
    pub(crate) fn open_group_media(&mut self, tab: SharedMediaTab) {
        self.update(|app, window, cx| {
            let target = app
                .session()
                .and_then(|s| s.chat_info_target(FORUM))
                .expect("group info");
            app.open_info_panel_target(target, window, cx);
            app.open_shared_media_tab(tab, cx);
        });
    }

    /// The open view shows message `id` of `topic`, on screen and
    /// highlighted.
    pub(crate) fn assert_shows(&mut self, topic: i32, id: i64) {
        self.serve();
        let (chat, shown, rows, row, top, highlighted) =
            self.app.read_with(&self.vcx, |app, cx| {
                let session = app.session().expect("session");
                (
                    session.open_chat_id(),
                    session.open_forum_topic(),
                    app.history.rows.len(),
                    app.history
                        .rows
                        .iter()
                        .position(|row| row.contains(MessageId(id))),
                    app.history
                        .scroller
                        .read(cx)
                        .visible_scroll_top()
                        .map(|top| top.item_ix),
                    app.history.highlight_fade.get().is_some(),
                )
            });
        let jump = self.app.read_with(&self.vcx, |app, _| {
            format!("{:?}", app.session().map(|s| s.search.chat_search.jump))
        });
        eprintln!("JUMP {jump}");
        assert_eq!(chat, Some(FORUM), "the chat");
        assert_eq!(shown, Some(topic), "the topic");
        let row = row.unwrap_or_else(|| panic!("message {id} is not in the {rows} rows"));
        let top = top.expect("a scroll position");
        assert!(
            (top..top + 12).contains(&row),
            "message {id} is row {row} of {rows}, the view starts at row {top}"
        );
        assert!(highlighted, "highlighted");
    }
}

/// What TDLib would answer `ask`, or nothing.
fn answer(ask: &Value) -> Option<Value> {
    let number = |key: &str| ask[key].as_i64().unwrap_or(0);
    let (from, offset, limit) = (number("from_message_id"), number("offset"), number("limit"));
    let topic_asked = ask["topic_id"]["forum_topic_id"]
        .as_i64()
        .or_else(|| ask["forum_topic_id"].as_i64());
    let of_topic = || -> Vec<i64> {
        all_ids()
            .into_iter()
            .filter(|id| topic_asked.is_none_or(|t| i64::from(topic_of(*id)) == t))
            .collect()
    };
    let rows = |ids: Vec<i64>| -> Vec<Value> { ids.into_iter().map(message).collect() };
    let in_topic = |ids: Vec<i64>| -> Vec<i64> {
        ids.into_iter()
            .filter(|id| topic_asked.is_none_or(|t| i64::from(topic_of(*id)) == t))
            .collect()
    };
    // `next_from_message_id` 0 once nothing older is left, as TDLib says
    // the end.
    let found = |ids: Vec<i64>, oldest: i64| {
        let next = ids.last().copied().filter(|id| *id > oldest).unwrap_or(0);
        json!({"@type": "foundChatMessages", "total_count": ids.len(),
            "messages": rows(ids), "next_from_message_id": next})
    };
    let history = |ids: Vec<i64>| json!({"@type": "messages", "total_count": ids.len(), "messages": rows(ids)});
    Some(match ask["@type"].as_str()? {
        "getForumTopics" => json!({"@type": "forumTopics", "total_count": 2,
            "topics": [topic(PHOTOS, "Photos"), topic(TALK, "Talk")],
            "next_offset_date": 0, "next_offset_message_id": 0, "next_offset_forum_topic_id": 0}),
        "getMessage" => message(number("message_id")),
        "getChatMessageCounts" => {
            let count = |filter: &str| {
                // "Photos" also holds files, polls and voice messages, as
                // far as counting goes.
                let extra = match filter {
                    "searchMessagesFilterDocument" => Some(20),
                    "searchMessagesFilterPoll" => Some(3),
                    "searchMessagesFilterVoiceNote" | "searchMessagesFilterVoiceAndVideoNote" => {
                        Some(4)
                    }
                    _ => None,
                };
                if let Some(extra) = extra {
                    let talk = topic_asked == Some(i64::from(TALK));
                    return if talk { 0 } else { extra };
                }
                let kind = match filter {
                    "searchMessagesFilterPhoto" => "messagePhoto",
                    "searchMessagesFilterAnimation" => "messageAnimation",
                    _ => return 0,
                };
                of_topic()
                    .into_iter()
                    .filter(|id| content(*id)["@type"] == kind)
                    .count()
            };
            let counts: Vec<usize> = ask["filters"]
                .as_array()?
                .iter()
                .map(|filter| count(filter["@type"].as_str().unwrap_or_default()))
                .collect();
            json!({"@type": "chatMessageCounts", "counts": counts})
        }
        "getChatHistory" => history(page(all_ids(), from, offset, limit)),
        "getForumTopicHistory" => history(page(of_topic(), from, offset, limit)),
        "searchChatMessages" => {
            let filter = ask["filter"]["@type"].as_str().unwrap_or_default();
            let ids = match filter {
                "searchMessagesFilterUnreadMention" => vec![OLD_PHOTO + 3],
                // Each topic has its own pin.
                "searchMessagesFilterPinned" => in_topic(vec![OLD_PHOTO, 2_001]),
                "searchMessagesFilterPhotoAndVideo" | "searchMessagesFilterPhoto" => {
                    in_topic(vec![1_001, 1_003, 2_001])
                }
                "searchMessagesFilterAnimation" => in_topic(vec![1_002]),
                "" => of_topic(),
                _ => Vec::new(),
            };
            if offset < 0 {
                // A newer page: `-offset` messages above `from`.
                return Some(found(page(ids, from, offset, limit), i64::MAX));
            }
            let oldest = ids.iter().copied().min().unwrap_or(0);
            // A search page continues below `from_message_id`.
            let older = ids
                .into_iter()
                .filter(|id| from == 0 || *id < from)
                .collect();
            found(page(older, 0, 0, limit.max(1)), oldest)
        }
        _ => return None,
    })
}

fn go_to_from_gallery(forum: &mut Forum, tab: SharedMediaTab, id: i64) {
    forum.open_group_media(tab);
    forum.update(|app, window, cx| {
        app.shared_media_menu_action(
            quill::state::MediaMenuItem::GoToMessage,
            MessageId(id),
            FileId(id as i32),
            window,
            cx,
        )
    });
}

#[gpui_kit::test]
fn gallery_go_to_message_scrolls_the_open_topic_to_an_old_photo(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    go_to_from_gallery(&mut forum, SharedMediaTab::Media, OLD_PHOTO);
    forum.assert_shows(PHOTOS, OLD_PHOTO);
}

#[gpui_kit::test]
fn gallery_go_to_message_opens_the_topic_from_the_topic_list(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    go_to_from_gallery(&mut forum, SharedMediaTab::Media, OLD_PHOTO);
    forum.assert_shows(PHOTOS, OLD_PHOTO);
    // Issue 1689's first report holds here too: the old photo's file is
    // asked for.
    assert!(
        forum
            .sent()
            .iter()
            .any(|ask| ask["@type"] == "downloadFile" && ask["file_id"] == OLD_PHOTO)
    );
}

#[gpui_kit::test]
fn gallery_go_to_message_opens_another_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(TALK);
    // Another topic's media is in the whole group's gallery.
    forum.update(|app, _, cx| {
        app.live
            .as_mut()
            .expect("live")
            .driver
            .set_panel_scope(quill::state::PanelScope::WholeChat);
        cx.notify();
    });
    go_to_from_gallery(&mut forum, SharedMediaTab::Gifs, 1_002);
    forum.assert_shows(PHOTOS, 1_002);
}

/// Open the old photo, then "Show in chat" in the viewer.
#[gpui_kit::test]
fn viewer_show_in_chat_scrolls_the_open_topic_to_the_photo(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.open_group_media(SharedMediaTab::Media);
    forum.update(|app, _, cx| assert!(app.open_shared_media_viewer(MessageId(OLD_PHOTO), cx)));
    forum.update(|app, window, cx| app.show_viewer_in_chat(window, cx));
    forum.assert_shows(PHOTOS, OLD_PHOTO);
}

/// The target's topic is loaded already, so nothing is asked and no answer
/// comes: the switch itself has to draw the view.
#[gpui_kit::test]
fn go_to_a_loaded_message_of_another_topic_draws_it_with_no_answer(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.open_topic(TALK);
    let asked = forum.sent().len();
    forum.update(|app, window, cx| app.go_to_message_in(FORUM, MessageId(1_100), window, cx));
    let new: Vec<String> = forum
        .sent()
        .iter()
        .skip(asked)
        .filter_map(|ask| ask["@type"].as_str().map(str::to_string))
        .filter(|kind| kind.starts_with("get") && kind != "getMessageLink")
        .collect();
    forum.assert_shows(PHOTOS, 1_100);
    assert!(new.is_empty(), "nothing had to be asked: {new:?}");
}

/// The pinned bar worked before (on a row spliced across a gap): it still
/// does, on a loaded window around the message.
#[gpui_kit::test]
fn the_pinned_bar_still_jumps_to_an_old_photo(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.update(|app, _, cx| app.jump_to_pinned_message(MessageId(OLD_PHOTO), cx));
    forum.assert_shows(PHOTOS, OLD_PHOTO);
    let gap = forum.app.read_with(&forum.vcx, |app, _| {
        let session = app.session().expect("session");
        let history = session
            .threads
            .topic_histories
            .get(&(FORUM.0, PHOTOS))
            .expect("topic rows");
        let ids: Vec<i64> = history.messages.keys().copied().collect();
        ids.windows(2)
            .any(|pair| matches!(pair, [a, b] if b - a > 1))
    });
    assert!(!gap, "the window is one run of the topic");
}

fn corner_counts(forum: &mut Forum) -> (i32, i32, i32) {
    forum.app.read_with(&forum.vcx, |app, _| {
        app.session().expect("session").corner_counts(FORUM)
    })
}

/// The reporter's mention button: it shows in the topic with the mention
/// and takes the view to it.
#[gpui_kit::test]
fn the_mention_button_of_a_topic_scrolls_to_its_mention(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(TALK);
    assert_eq!(corner_counts(&mut forum), (0, 0, 0), "no button in Talk");
    forum.open_topic(PHOTOS);
    assert_eq!(corner_counts(&mut forum), (1, 0, 0));
    forum.update(|app, _, cx| app.jump_to_unread_marker(quill::state::UnreadJumpKind::Mention, cx));
    forum.assert_shows(PHOTOS, OLD_PHOTO + 3);
}

#[gpui_kit::test]
fn a_reply_header_scrolls_the_topic_to_the_old_message(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.update(|app, _, cx| app.jump_to_replied_message(MessageId(OLD_PHOTO), cx));
    forum.assert_shows(PHOTOS, OLD_PHOTO);
}

/// A search result or a forward header, from another chat.
#[gpui_kit::test]
fn a_search_result_from_another_chat_opens_the_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.update(|app, window, cx| {
        app.select_search_message(FORUM, MessageId(OLD_PHOTO), window, cx)
    });
    forum.assert_shows(PHOTOS, OLD_PHOTO);
}

/// What a notification click and a message link do: open the chat at the
/// message, from nowhere and again with the forum already open.
#[gpui_kit::test]
fn opening_the_chat_at_a_message_opens_its_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    let open = |forum: &mut Forum, id: i64| {
        forum.update(|app, window, cx| {
            let open = crate::ui::chat_window::ChatOpen::new(FORUM).at(MessageId(id));
            app.select_chat_request(open, window, cx);
        });
    };
    open(&mut forum, OLD_PHOTO);
    forum.assert_shows(PHOTOS, OLD_PHOTO);
    open(&mut forum, 2_001);
    forum.assert_shows(TALK, 2_001);
}

/// The composer's text stays with the topic it was typed in.
#[gpui_kit::test]
fn a_jump_to_another_topic_saves_the_draft_of_the_one_left(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(TALK);
    forum.update(|app, window, cx| app.set_composer_markup("typed in Talk", window, cx));
    go_to_from_gallery(&mut forum, SharedMediaTab::Media, OLD_PHOTO);
    forum.assert_shows(PHOTOS, OLD_PHOTO);
    let field = forum
        .app
        .read_with(&forum.vcx, |app, cx| app.composer_markup(cx));
    assert_eq!(field, "", "Photos has its own draft");
    forum.open_topic(TALK);
    let field = forum
        .app
        .read_with(&forum.vcx, |app, cx| app.composer_markup(cx));
    assert_eq!(field, "typed in Talk");
}

/// The open view is the forum's one list and shows `id` there.
fn assert_in_the_list(forum: &mut Forum, id: i64) {
    forum.serve();
    let (topic, row, top) = forum.app.read_with(&forum.vcx, |app, cx| {
        (
            app.session().and_then(|s| s.open_forum_topic()),
            app.history
                .rows
                .iter()
                .position(|row| row.contains(MessageId(id))),
            app.history
                .scroller
                .read(cx)
                .visible_scroll_top()
                .map(|top| top.item_ix),
        )
    });
    assert_eq!(topic, None, "still one list");
    let row = row.expect("the message is in the list");
    let top = top.expect("a scroll position");
    assert!((top..top + 12).contains(&row), "row {row}, top {top}");
}

/// Telegram Desktop's gallery "Go To Message" stays in "View as Messages";
/// the viewer's "Show in chat" opens the topic.
#[gpui_kit::test]
fn view_as_messages_gallery_stays_and_the_viewer_opens_the_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::viewed(cx, false);
    forum.open_forum();
    go_to_from_gallery(&mut forum, SharedMediaTab::Media, OLD_PHOTO);
    assert_in_the_list(&mut forum, OLD_PHOTO);
    forum.open_group_media(SharedMediaTab::Media);
    forum.update(|app, _, cx| assert!(app.open_shared_media_viewer(MessageId(1_003), cx)));
    forum.update(|app, window, cx| app.show_viewer_in_chat(window, cx));
    forum.assert_shows(PHOTOS, 1_003);
}

#[gpui_kit::test]
fn the_mention_button_scrolls_the_one_list_to_the_mention(cx: &mut TestAppContext) {
    let mut forum = Forum::viewed(cx, false);
    forum.take(
        json!({"@type": "updateChatUnreadMentionCount", "chat_id": FORUM.0,
        "unread_mention_count": 1}),
    );
    forum.open_forum();
    assert_eq!(corner_counts(&mut forum), (1, 0, 0));
    forum.update(|app, _, cx| app.jump_to_unread_marker(quill::state::UnreadJumpKind::Mention, cx));
    assert_in_the_list(&mut forum, OLD_PHOTO + 3);
}

#[gpui_kit::test]
fn the_down_button_after_a_jump_reaches_the_newest(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    go_to_from_gallery(&mut forum, SharedMediaTab::Media, OLD_PHOTO);
    forum.assert_shows(PHOTOS, OLD_PHOTO);
    forum.update(|app, _, cx| app.jump_to_latest_messages(cx));
    let (newest, row, top, rows) = forum.app.read_with(&forum.vcx, |app, cx| {
        (
            app.history.rows.last().and_then(|row| row.last_id()),
            app.history.rows.len(),
            app.history
                .scroller
                .read(cx)
                .visible_scroll_top()
                .map(|top| top.item_ix),
            app.history.rows.len(),
        )
    });
    assert_eq!(newest, Some(MessageId(1_113)), "the newest of the topic");
    assert!(
        top.expect("top") + 30 > row,
        "at the bottom of {rows} rows: {top:?}"
    );
}

/// A chat window runs the jump's step in its own frame, and draws it.
#[gpui_kit::test]
fn a_chat_window_scrolls_to_the_message_in_its_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
    forum.update(|app, _, cx| {
        app.in_window_scope(Some(FORUM), cx, |app, cx| {
            app.jump_to_message_from_outside(MessageId(OLD_PHOTO), cx)
        })
        .expect("the forum has a window");
    });
    forum.serve();
    let (topic, row, top) = forum.app.update(&mut forum.vcx, |app, cx| {
        app.in_window_scope(Some(FORUM), cx, |app, cx| {
            (
                app.session().and_then(|s| s.open_forum_topic()),
                app.history
                    .rows
                    .iter()
                    .position(|row| row.contains(MessageId(OLD_PHOTO))),
                app.history
                    .scroller
                    .read(cx)
                    .visible_scroll_top()
                    .map(|top| top.item_ix),
            )
        })
        .expect("the forum has a window")
    });
    assert_eq!(topic, Some(PHOTOS));
    let row = row.expect("the window's rows hold the photo");
    let top = top.expect("the window drew its list");
    assert!((top..top + 12).contains(&row), "row {row}, top {top}");
}

/// Until TDLib answers, the pane says it is loading; a refusal offers Retry.
#[gpui_kit::test]
fn an_unanswered_topic_list_says_loading_not_no_topics(cx: &mut TestAppContext) {
    let mut forum = Forum::served_by(cx, true, Some("getForumTopics"));
    forum.open_forum();
    assert!(forum.vcx.debug_bounds("forum-topics-loading").is_some());
    assert!(forum.vcx.debug_bounds("forum-topics-empty").is_none());
    let ask = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "getForumTopics")
        .expect("the list was asked");
    forum.take(
        json!({"@type": "error", "@extra": ask["@extra"], "code": 400,
        "message": "CHANNEL_PRIVATE"}),
    );
    forum.serve();
    assert!(forum.vcx.debug_bounds("forum-topics-failed").is_some());
}

/// A refused page leaves the view its messages, and the window says so.
#[gpui_kit::test]
fn a_refused_jump_keeps_the_messages_and_says_so(cx: &mut TestAppContext) {
    let mut forum = Forum::served_by(cx, true, Some("getForumTopicHistory"));
    forum.open_forum();
    forum.open_topic(PHOTOS);
    let before = forum
        .app
        .read_with(&forum.vcx, |app, _| app.history.rows.len());
    assert!(before > 0);
    go_to_from_gallery(&mut forum, SharedMediaTab::Media, OLD_PHOTO);
    let ask = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "getForumTopicHistory")
        .expect("the page was asked");
    forum.take(
        json!({"@type": "error", "@extra": ask["@extra"], "code": 500,
        "message": "no"}),
    );
    forum.serve();
    let (rows, note) = forum.app.read_with(&forum.vcx, |app, _| {
        (
            app.history.rows.len(),
            app.connection.status_note().to_string(),
        )
    });
    assert_eq!(rows, before);
    assert_eq!(
        note,
        quill::lang::tr(quill::lang::keys::Q_CHAT_THIS_MESSAGE_IS_UNAVAILABLE)
    );
}

/// The pane's Retry, clicked twice, and the row's (the same handler): one
/// request.
#[gpui_kit::test]
fn retry_on_a_refused_topic_list_sends_one_request(cx: &mut TestAppContext) {
    let mut forum = Forum::served_by(cx, true, Some("getForumTopics"));
    forum.open_forum();
    let lists = |forum: &mut Forum| {
        let sent = forum.sent();
        sent.into_iter()
            .filter(|ask| ask["@type"] == "getForumTopics")
            .collect::<Vec<_>>()
    };
    let ask = lists(&mut forum).pop().expect("the list was asked");
    forum.take(
        json!({"@type": "error", "@extra": ask["@extra"], "code": 500,
        "message": "no"}),
    );
    forum.serve();
    let before = lists(&mut forum).len();
    let retry = forum
        .vcx
        .debug_bounds("forum-topics-retry")
        .expect("a Retry button");
    forum
        .vcx
        .simulate_click(retry.center(), gpui_kit::Modifiers::none());
    forum.serve();
    forum.update(|app, _, cx| app.retry_forum_topics(FORUM, cx));
    assert_eq!(lists(&mut forum).len(), before + 1);
}

/// TDLib's unread count and read position for one topic of the list.
fn set_unread(forum: &mut Forum, topic: i32, read: i64, unread: i32) {
    forum.update(|app, _, cx| {
        let live = app.live.as_mut().expect("live");
        let session = &mut live.driver.session;
        session.threads.forum_topics.update(FORUM.0, |topics| {
            for held in topics.iter_mut().filter(|t| t.forum_topic_id == topic) {
                held.unread_count = unread;
                held.last_read_inbox_message_id = read;
                held.last_message_id = 1_113;
            }
        });
        cx.notify();
    });
}

/// The button's own handler in the window in place: where it took the view.
fn press_down(forum: &mut Forum, window: Option<ChatId>) -> Vec<i64> {
    forum.update(|app, _, cx| {
        app.in_window_scope(window, cx, |app, cx| app.jump_down_messages(cx))
            .expect("the window");
    });
    forum.app.read_with(&forum.vcx, |app, _| {
        let histories = &app.session().expect("session").threads.topic_histories;
        histories
            .get(&(FORUM.0, PHOTOS))
            .map(|h| h.messages.keys().copied().collect())
            .unwrap_or_default()
    })
}

/// Down in a topic goes by the topic's own unread messages: to the first of
/// them, else to the latest, whatever the chat or another topic holds.
#[gpui_kit::test]
fn the_down_button_of_a_topic_goes_by_its_own_unread(cx: &mut TestAppContext) {
    for (window, case) in [
        (false, "this topic"),
        (false, "another topic"),
        (false, "nowhere"),
        (true, "this topic"),
        (true, "nowhere"),
    ] {
        let mut forum = Forum::new(cx);
        forum.open_forum();
        let scope = window.then_some(FORUM);
        if window {
            forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
        }
        forum.update(|app, _, cx| {
            app.in_window_scope(scope, cx, |app, cx| {
                app.select_topic_ui(PHOTOS, cx);
                app.jump_to_message_from_outside(MessageId(OLD_PHOTO), cx);
            })
            .expect("the window");
        });
        match case {
            "this topic" => set_unread(&mut forum, PHOTOS, 1_060, 53),
            "another topic" => set_unread(&mut forum, TALK, 2_010, 49),
            _ => {}
        }
        if case != "nowhere" {
            forum.take(json!({"@type": "updateChatReadInbox", "chat_id": FORUM.0,
                "last_read_inbox_message_id": 1_010, "unread_count": 53}));
        }
        let ids = press_down(&mut forum, scope);
        if case == "this topic" {
            assert!(ids.contains(&1_061), "{case}, window {window}: {ids:?}");
        } else {
            assert_eq!(ids.last(), Some(&1_113), "{case}, window {window}");
        }
        if window {
            forum.update(|app, window, cx| app.open_chat_in_new_window(FORUM, window, cx));
        }
    }
}

mod down_button;
mod down_unread;
mod down_unread_ends;
mod down_unread_server;
mod fixes;
mod media;
mod media_list;
mod media_profile;
mod notified;
mod seen;
mod selection;
mod topic_pages;
