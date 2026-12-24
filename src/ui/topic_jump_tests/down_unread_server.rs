//! The TDLib the jump-down button's cases talk to, and the window they
//! drive.
use super::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, ElementId, ScrollDelta, ScrollEvent, point};
use std::sync::Mutex;

pub(super) const CHAT: ChatId = ChatId(-1_000_000_000_021);
pub(super) const PEER: ChatId = ChatId(81);
pub(super) const ME: i64 = 7;
pub(super) const TOPIC: i32 = 9;
pub(super) const ROOT: i64 = 500;
pub(super) const DIRECT_TOPIC: i64 = 81;
/// The oldest message.
pub(super) const FIRST: i64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    Private,
    Group,
    Channel,
    Saved,
    Topic,
    Thread,
    Direct,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Body {
    Short,
    /// Taller than the view.
    Tall,
    /// A photo with a caption, taller than the view.
    Photo,
    Service,
    Album,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Msg {
    pub(super) id: i64,
    pub(super) own: bool,
    pub(super) body: Body,
}

/// TDLib as far as these views ask it: the messages, the read position and
/// the updates a read brings.
pub(super) struct Server {
    pub(super) view: View,
    pub(super) msgs: Vec<Msg>,
    pub(super) read: i64,
    pub(super) updates: Vec<Value>,
    pub(super) hold: Hold,
    pub(super) held: Vec<Value>,
    /// The page asked from message 1 holds only the newest ones: TDLib may
    /// start such a page wherever its memory does.
    pub(super) short_start: bool,
}

/// Which answers are kept back until released (the page still loading).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hold {
    Nothing,
    /// The pages after a loaded one.
    Newer,
    /// Every page of messages.
    Pages,
    /// `getForumTopic`.
    Topic,
    /// The searches and date lookups behind "@" and the calendar.
    Lookup,
}

pub(super) type Shared = Arc<Mutex<Server>>;

impl Server {
    pub(super) fn chat_id(&self) -> ChatId {
        match self.view {
            View::Private => PEER,
            View::Saved => ChatId(ME),
            View::Topic => FORUM,
            _ => CHAT,
        }
    }

    pub(super) fn unread(&self) -> i32 {
        self.msgs
            .iter()
            .filter(|m| !m.own && m.id > self.read)
            .count() as i32
    }

    pub(super) fn newest(&self) -> i64 {
        self.msgs.iter().map(|m| m.id).max().unwrap_or(0)
    }

    pub(super) fn json(&self, msg: Msg) -> Value {
        let text = |lines: usize| {
            let body: Vec<String> = (0..lines)
                .map(|line| format!("message {} line {line}", msg.id))
                .collect();
            json!({"@type": "formattedText", "text": body.join("\n"), "entities": []})
        };
        let photo = |caption: Value| {
            json!({"@type": "messagePhoto", "caption": caption,
                "has_spoiler": false, "is_secret": false,
                "photo": {"@type": "photo", "sizes": [{"@type": "photoSize", "type": "x",
                    "width": 600, "height": 900, "photo": file(msg.id)}]}})
        };
        let content = match msg.body {
            Body::Short => json!({"@type": "messageText", "text": text(1)}),
            Body::Tall => json!({"@type": "messageText", "text": text(60)}),
            Body::Photo => photo(text(40)),
            Body::Service => json!({"@type": "messagePinMessage", "message_id": FIRST}),
            Body::Album => photo(text(0)),
        };
        let mut out = json!({"@type": "message", "id": msg.id, "chat_id": self.chat_id().0,
            "is_outgoing": msg.own, "date": 1_790_000_000 + msg.id,
            "is_channel_post": self.view == View::Channel,
            "sender_id": {"@type": "messageSenderUser", "user_id": if msg.own { ME } else { 81 }},
            "content": content});
        match self.view {
            View::Topic => {
                out["topic_id"] = json!({"@type": "messageTopicForum", "forum_topic_id": TOPIC});
            }
            View::Thread if msg.id != ROOT => {
                out["topic_id"] = json!({"@type": "messageTopicThread", "message_thread_id": ROOT});
            }
            View::Direct => {
                out["topic_id"] = json!({"@type": "messageTopicDirectMessages",
                    "direct_messages_chat_topic_id": DIRECT_TOPIC});
            }
            _ => {}
        }
        if self.view == View::Thread && msg.id == ROOT {
            out["interaction_info"] = json!({"@type": "messageInteractionInfo", "view_count": 0,
                "forward_count": 0, "reply_info": {"@type": "messageReplyInfo",
                    "reply_count": self.msgs.len() - 1, "recent_replier_ids": [],
                    "last_read_inbox_message_id": self.read,
                    "last_read_outbox_message_id": 0,
                    "last_message_id": self.newest()}});
        }
        if msg.body == Body::Album {
            out["media_album_id"] = json!("5");
        }
        out
    }

    pub(super) fn forum_topic(&self) -> Value {
        let mut t = topic(TOPIC, "Topic");
        t["unread_count"] = json!(self.unread());
        t["last_read_inbox_message_id"] = json!(self.read);
        t["unread_mention_count"] = json!(0);
        if let Some(last) = self.msgs.iter().max_by_key(|m| m.id) {
            t["last_message"] = self.json(*last);
        }
        t
    }

    pub(super) fn direct_topic(&self) -> Value {
        let last = self.msgs.iter().max_by_key(|m| m.id).map(|m| self.json(*m));
        json!({"@type": "updateDirectMessagesChatTopic", "topic": {
            "@type": "directMessagesChatTopic", "chat_id": CHAT.0,
            "id": DIRECT_TOPIC.to_string(),
            "sender_id": {"@type": "messageSenderUser", "user_id": 81},
            "order": "1", "can_send_unpaid_messages": false, "is_marked_as_unread": false,
            "unread_count": self.unread(), "last_read_inbox_message_id": self.read,
            "last_read_outbox_message_id": 0, "unread_reaction_count": 0,
            "last_message": last, "draft_message": null}})
    }

    /// What TDLib says once the read position or the newest message moved.
    pub(super) fn read_update(&self) -> Option<Value> {
        Some(match self.view {
            View::Topic => json!({"@type": "updateForumTopic", "chat_id": FORUM.0,
                "forum_topic_id": TOPIC, "is_pinned": false,
                "last_read_inbox_message_id": self.read, "last_read_outbox_message_id": 0,
                "unread_mention_count": 0, "unread_reaction_count": 0,
                "unread_poll_vote_count": 0,
                "notification_settings": {"@type": "chatNotificationSettings",
                    "use_default_mute_for": true, "mute_for": 0},
                "draft_message": null}),
            View::Direct => self.direct_topic(),
            View::Thread => return None,
            _ => json!({"@type": "updateChatReadInbox", "chat_id": self.chat_id().0,
                "last_read_inbox_message_id": self.read, "unread_count": self.unread()}),
        })
    }

    pub(super) fn page_of(&self, ask: &Value) -> Vec<Value> {
        let number = |key: &str| ask[key].as_i64().unwrap_or(0);
        let ids = self.msgs.iter().map(|m| m.id).collect();
        page(
            ids,
            number("from_message_id"),
            number("offset"),
            number("limit"),
        )
        .into_iter()
        .filter_map(|id| self.msgs.iter().find(|m| m.id == id))
        .map(|m| self.json(*m))
        .collect()
    }

    pub(super) fn answer(&mut self, ask: &Value) -> Option<Value> {
        let kind = ask["@type"].as_str()?;
        if kind == "viewMessages" && ask["chat_id"] == self.chat_id().0 {
            let seen = ask["message_ids"]
                .as_array()?
                .iter()
                .filter_map(Value::as_i64)
                .filter(|id| self.msgs.iter().any(|m| m.id == *id && !m.own))
                .max()
                .unwrap_or(0);
            if seen > self.read {
                self.read = seen;
                self.updates.extend(self.read_update());
            }
            return Some(json!({"@type": "ok"}));
        }
        if ask["chat_id"] != self.chat_id().0 {
            return None;
        }
        let messages = |rows: Vec<Value>| json!({"@type": "messages", "total_count": self.msgs.len(), "messages": rows});
        let lookup = (kind == "searchChatMessages" && !ask["filter"].is_null())
            || kind == "getChatMessageByDate";
        let out = match (kind, self.view) {
            // "@" and a picked date both point at an old message.
            _ if lookup => {
                let hit = self.json(*self.msgs.iter().find(|m| m.id == FIRST + 5)?);
                if kind == "getChatMessageByDate" {
                    hit
                } else {
                    json!({"@type": "foundChatMessages", "total_count": 1,
                        "next_from_message_id": 0, "messages": [hit]})
                }
            }
            ("getChatHistory", View::Private | View::Group | View::Channel | View::Saved) => {
                let mut asked = ask.clone();
                if self.short_start && ask["from_message_id"] == 1 {
                    asked["from_message_id"] = json!(0);
                    asked["offset"] = json!(0);
                    asked["limit"] = json!(10);
                }
                messages(self.page_of(&asked))
            }
            ("getForumTopicHistory", View::Topic)
            | ("getMessageThreadHistory", View::Thread)
            | ("getDirectMessagesChatTopicHistory", View::Direct) => messages(self.page_of(ask)),
            ("searchChatMessages", View::Topic) if ask["filter"].is_null() => {
                let number = |key: &str| ask[key].as_i64().unwrap_or(0);
                let (from, offset) = (number("from_message_id"), number("offset"));
                let mut asked = ask.clone();
                if offset >= 0 && from != 0 {
                    // A search page continues below `from_message_id`.
                    asked["from_message_id"] = json!(from - 1);
                    asked["offset"] = json!(0);
                }
                let rows = self.page_of(&asked);
                let oldest = rows.last().and_then(|row| row["id"].as_i64()).unwrap_or(0);
                let first = self.msgs.iter().map(|m| m.id).min().unwrap_or(0);
                json!({"@type": "foundChatMessages", "total_count": self.msgs.len(),
                    "next_from_message_id": if oldest > first { oldest } else { 0 },
                    "messages": rows})
            }
            ("getForumTopics", View::Topic) => {
                json!({"@type": "forumTopics", "total_count": 1, "topics": [self.forum_topic()],
                    "next_offset_date": 0, "next_offset_message_id": 0,
                    "next_offset_forum_topic_id": 0})
            }
            ("getForumTopic", View::Topic) => self.forum_topic(),
            ("getMessageThread", View::Thread) => {
                let root = self.json(*self.msgs.iter().find(|m| m.id == ROOT)?);
                json!({"@type": "messageThreadInfo", "chat_id": CHAT.0,
                    "message_thread_id": ROOT, "unread_message_count": self.unread(),
                    "reply_info": root["interaction_info"]["reply_info"],
                    "messages": [root]})
            }
            _ => return None,
        };
        let page = matches!(
            out["@type"].as_str(),
            Some("messages" | "foundChatMessages")
        );
        let keep = match self.hold {
            Hold::Nothing => false,
            Hold::Newer => page && ask["offset"].as_i64().is_some_and(|offset| offset < -30),
            Hold::Pages => page,
            Hold::Topic => kind == "getForumTopic",
            Hold::Lookup => lookup,
        };
        if keep {
            let mut kept = out;
            kept["@extra"] = ask["@extra"].clone();
            self.held.push(kept);
            return Some(json!({"@type": "held"}));
        }
        Some(out)
    }
}

/// The history as it is before anything is unread.
pub(super) struct Case {
    pub(super) view: View,
    /// The read messages: `FIRST..FIRST + read`.
    pub(super) read: i64,
    /// The reader's own messages after the read position.
    pub(super) own: Vec<Body>,
    /// The unread messages.
    pub(super) unread: Vec<Body>,
    /// The chat's own window, else the main one.
    pub(super) own_window: bool,
    /// The unread messages came before the reader's own ones.
    pub(super) unread_first: bool,
}

impl Case {
    pub(super) fn new(view: View) -> Self {
        Self {
            view,
            read: 60,
            own: Vec::new(),
            unread: vec![Body::Short; 3],
            own_window: false,
            unread_first: false,
        }
    }

    pub(super) fn own(mut self, own: &[Body]) -> Self {
        self.own = own.to_vec();
        self
    }

    pub(super) fn unread(mut self, unread: &[Body]) -> Self {
        self.unread = unread.to_vec();
        self
    }

    pub(super) fn msgs(&self) -> (Vec<Msg>, Vec<Msg>) {
        let mut id = FIRST;
        let mut next = |own: bool, body: Body| {
            id += 1;
            Msg { id, own, body }
        };
        let mut had: Vec<Msg> = (0..self.read).map(|_| next(false, Body::Short)).collect();
        had.extend(self.own.iter().map(|body| next(true, *body)));
        if self.view == View::Thread {
            had.insert(
                0,
                Msg {
                    id: ROOT,
                    own: false,
                    body: Body::Short,
                },
            );
        }
        let new: Vec<Msg> = self.unread.iter().map(|body| next(false, *body)).collect();
        if self.unread_first {
            // Renumber: the unread ones right after the read ones.
            let at = self.read + i64::from(self.view == View::Thread);
            for (ix, msg) in (at..).zip(new) {
                had.insert(ix as usize, msg);
            }
            let mut id = FIRST;
            for msg in had.iter_mut().filter(|msg| msg.id != ROOT) {
                id += 1;
                msg.id = id;
            }
            return (had, Vec::new());
        }
        (had, new)
    }
}

/// Where the view is.
#[derive(Debug)]
pub(super) struct Shown {
    /// The top row's first message and how far it is scrolled past.
    pub(super) top: (i64, f32),
    /// The messages of the rows on screen.
    pub(super) on_screen: Vec<i64>,
    /// The message the "Unread messages" bar sits above, on screen.
    pub(super) bar: Option<i64>,
}

pub(super) struct Run {
    pub(super) forum: Forum,
    pub(super) server: Shared,
    pub(super) handle: AnyWindowHandle,
    pub(super) vcx: VisualTestContext,
    pub(super) scope: Option<ChatId>,
    pub(super) list: &'static str,
    /// The messages that arrive unread.
    pub(super) new: Vec<Msg>,
}

impl Run {
    /// The view open at its end, with everything so far read.
    pub(super) fn open(cx: &mut TestAppContext, case: Case) -> Self {
        let (had, new) = case.msgs();
        // Everything before the first unread message is read.
        let read = had
            .iter()
            .filter(|m| !m.own && (m.id != ROOT || case.view != View::Thread))
            .map(|m| m.id)
            .filter(|id| !case.unread_first || *id <= FIRST + case.read)
            .max()
            .unwrap_or(0);
        Self::serve_chat(cx, &case, had, new, read, Hold::Nothing)
    }

    /// The view opened with the unread messages already there.
    pub(super) fn open_unread(cx: &mut TestAppContext, case: Case, hold: Hold) -> Self {
        let (mut had, new) = case.msgs();
        let read = had
            .iter()
            .filter(|m| !m.own && m.id != ROOT)
            .map(|m| m.id)
            .max()
            .unwrap_or(0);
        had.extend(new);
        Self::serve_chat(cx, &case, had, Vec::new(), read, hold)
    }

    pub(super) fn serve_chat(
        cx: &mut TestAppContext,
        case: &Case,
        had: Vec<Msg>,
        new: Vec<Msg>,
        read: i64,
        hold: Hold,
    ) -> Self {
        let server: Shared = Arc::new(Mutex::new(Server {
            view: case.view,
            msgs: had,
            read,
            updates: Vec::new(),
            hold,
            held: Vec::new(),
            short_start: false,
        }));
        let mut forum = Forum::new(cx);
        let answering = server.clone();
        forum.custom = Some(Box::new(move |ask| answering.lock().ok()?.answer(ask)));
        let handle = forum.vcx.update(|window, _| window.window_handle());
        let vcx = VisualTestContext::from_window(handle, &forum.vcx.cx);
        let mut run = Self {
            forum,
            server,
            handle,
            vcx,
            scope: None,
            list: match case.view {
                View::Topic => "topic-history",
                View::Thread => "thread-history",
                _ => "session-history",
            },
            new,
        };
        run.add_chat(case.view);
        run.show(case);
        run.pump();
        run
    }

    /// TDLib tells the app about the chat.
    pub(super) fn add_chat(&mut self, view: View) {
        let (chat, newest, unread, read) = self.with(|server| {
            let newest = server
                .msgs
                .iter()
                .max_by_key(|m| m.id)
                .map(|m| server.json(*m));
            (server.chat_id(), newest, server.unread(), server.read)
        });
        if view == View::Topic {
            self.forum.update(|app, _, _| {
                if let Some(live) = app.live.as_mut() {
                    let _ = live.driver.refresh_forum_topics(FORUM);
                }
            });
            self.forum
                .take(json!({"@type": "updateChatReadInbox", "chat_id": FORUM.0,
                "last_read_inbox_message_id": read, "unread_count": unread}));
            return;
        }
        if view == View::Saved {
            self.forum
                .take(json!({"@type": "updateOption", "name": "my_id",
                "value": {"@type": "optionValueInteger", "value": ME.to_string()}}));
        }
        let kind = match view {
            View::Private => json!({"@type": "chatTypePrivate", "user_id": PEER.0}),
            View::Saved => json!({"@type": "chatTypePrivate", "user_id": ME}),
            _ => json!({"@type": "chatTypeSupergroup", "supergroup_id": 21,
                "is_channel": view == View::Channel}),
        };
        if matches!(
            view,
            View::Group | View::Channel | View::Thread | View::Direct
        ) {
            let direct = view == View::Direct;
            self.forum.take(
                json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
                "id": 21, "is_channel": view == View::Channel,
                "is_direct_messages_group": direct,
                "is_administered_direct_messages_group": direct,
                "status": {"@type": "chatMemberStatusCreator", "is_member": true}}}),
            );
        }
        let (unread, read) = match view {
            // The thread and the conversation keep their own.
            View::Thread | View::Direct => (0, self.with(|s| s.newest())),
            _ => (unread, read),
        };
        self.forum.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": chat.0,
            "title": "Chat", "unread_count": unread, "last_read_inbox_message_id": read,
            "type": kind, "last_message": newest,
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "8", "is_pinned": false}]}}),
        );
        if view == View::Direct {
            let update = self.with(|server| server.direct_topic());
            self.forum.take(update);
        }
    }

    pub(super) fn show(&mut self, case: &Case) {
        let chat = self.with(|server| server.chat_id());
        self.forum.serve();
        if case.own_window {
            let main = self.handle;
            self.forum
                .update(|app, window, cx| app.open_chat_in_new_window(chat, window, cx));
            let other = self
                .forum
                .vcx
                .windows()
                .into_iter()
                .find(|window| *window != main)
                .expect("the chat window");
            self.handle = other;
            self.scope = Some(chat);
            self.vcx = VisualTestContext::from_window(other, &self.forum.vcx.cx);
            self.vcx.update(|window, _| window.activate_window());
        } else {
            self.forum
                .update(|app, window, cx| app.select_listed_chat(chat, window, cx));
        }
        match case.view {
            View::Topic => self.in_view(|app, _, cx| app.select_topic_ui(TOPIC, cx)),
            View::Thread => self
                .in_view(|app, window, cx| app.open_thread_view(CHAT, MessageId(ROOT), window, cx)),
            View::Direct => {
                self.in_view(|app, _, cx| app.select_direct_topic_ui(CHAT, Some(DIRECT_TOPIC), cx))
            }
            _ => {}
        }
    }

    pub(super) fn with<R>(&mut self, f: impl FnOnce(&mut Server) -> R) -> R {
        let mut server = self.server.lock().expect("server");
        f(&mut server)
    }

    pub(super) fn in_view<R>(
        &mut self,
        f: impl FnOnce(&mut QuillApp, &mut gpui_kit::Window, &mut gpui_kit::Context<QuillApp>) -> R,
    ) -> R {
        let app = self.forum.app.clone();
        let scope = self.scope;
        self.forum
            .vcx
            .cx
            .update_window(self.handle, |_, window, cx| {
                app.update(cx, |app, cx| {
                    app.in_window_scope(scope, cx, |app, cx| f(app, window, cx))
                        .expect("the window's state")
                })
            })
            .expect("the window")
    }

    /// Answer what the app asked and hand it what that brought, until
    /// nothing is left.
    pub(super) fn pump(&mut self) {
        for _ in 0..40 {
            self.forum.serve();
            self.vcx
                .executor()
                .advance_clock(std::time::Duration::from_millis(500));
            self.vcx.update(|window, cx| window.render_frame(cx));
            self.vcx.run_until_parked();
            let updates = self.with(|server| std::mem::take(&mut server.updates));
            if updates.is_empty() {
                self.forum.serve();
                return;
            }
            for update in updates {
                self.forum.take(update);
            }
        }
        panic!("the updates never stopped");
    }

    pub(super) fn release(&mut self) {
        let held = self.with(|server| {
            server.hold = Hold::Nothing;
            std::mem::take(&mut server.held)
        });
        for answer in held {
            self.forum.take(answer);
        }
        self.pump();
    }

    /// The pages kept back fail instead.
    pub(super) fn refuse(&mut self) {
        let held = self.with(|server| {
            server.hold = Hold::Nothing;
            std::mem::take(&mut server.held)
        });
        for answer in held {
            self.forum
                .take(json!({"@type": "error", "code": 500, "message": "no",
                "@extra": answer["@extra"]}));
        }
        self.pump();
    }

    pub(super) fn delete(&mut self, id: i64) {
        let chat = self.with(|server| {
            server.msgs.retain(|m| m.id != id);
            server.chat_id()
        });
        self.forum.take(
            json!({"@type": "updateDeleteMessages", "chat_id": chat.0, "message_ids": [id],
            "is_permanent": true, "from_cache": false}),
        );
        if let Some(update) = self.with(|server| server.read_update()) {
            self.forum.take(update);
        }
        self.pump();
    }

    pub(super) fn page_requests(&mut self) -> usize {
        self.forum
            .sent()
            .iter()
            .filter(|ask| {
                ask["@type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("History") || kind == "searchChatMessages")
            })
            .count()
    }

    /// The unread messages arrive.
    pub(super) fn receive(&mut self) {
        let new = std::mem::take(&mut self.new);
        for msg in new {
            let (message, chat) = self.with(|server| {
                server.msgs.push(msg);
                (server.json(msg), server.chat_id())
            });
            self.forum
                .take(json!({"@type": "updateNewMessage", "message": message}));
            self.forum
                .take(json!({"@type": "updateChatLastMessage", "chat_id": chat.0,
                "last_message": message, "positions": []}));
        }
        if let Some(update) = self.with(|server| server.read_update()) {
            self.forum.take(update);
        }
        self.pump();
    }

    pub(super) fn shown(&mut self) -> Shown {
        self.pump();
        self.in_view(|app, _, cx| {
            let (first, last) = app.history.scroll_view_probe.get().expect("painted");
            let rows = &app.history.rows;
            let top = app
                .history
                .scroller
                .read(cx)
                .visible_scroll_top()
                .expect("a scroll position");
            let visible = || {
                rows.iter()
                    .enumerate()
                    .filter(|(ix, _)| (first..=last).contains(ix))
                    .map(|(_, row)| row)
            };
            Shown {
                top: (
                    rows.get(top.item_ix)
                        .and_then(|row| row.first_id())
                        .map_or(0, |id| id.0),
                    f32::from(top.offset_in_item),
                ),
                on_screen: visible()
                    .flat_map(|row| row.messages().iter().map(|m| m.id.0).collect::<Vec<_>>())
                    .collect(),
                bar: visible()
                    .find(|row| row.unread_divider())
                    .and_then(|row| row.first_id())
                    .map(|id| id.0),
            }
        })
    }

    pub(super) fn wheel(&mut self, up: f32) {
        let size = self.vcx.update(|window, _| window.viewport_size());
        self.vcx.simulate_event(ScrollEvent {
            position: point(size.width / 2., size.height / 2.),
            delta: ScrollDelta::Pixels(point(px(0.), px(up))),
            ..Default::default()
        });
        self.pump();
    }

    /// The button's name, then a click on it.
    pub(super) fn press(&mut self) -> String {
        let label = self.click();
        self.pump();
        self.pump();
        label
    }

    pub(super) fn click(&mut self) -> String {
        let button = || (ElementId::from(self.list), "jump-to-latest");
        self.vcx.update(|window, cx| window.render_frame(cx));
        let (centre, label) = self.vcx.update(|window, _| {
            let found = window.find(button());
            (
                found.bounds().center(),
                found.label().unwrap_or_default().to_string(),
            )
        });
        self.vcx
            .simulate_click(centre, gpui_kit::Modifiers::default());
        label
    }
}
