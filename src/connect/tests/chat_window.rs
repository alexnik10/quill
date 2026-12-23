//! Connect-driver tests: a chat shown in a window of its own
//! (`parity:platform-new-window`) — it opens and pages beside the main
//! window's chat, stays open in TDLib across the main window's switches,
//! reports its rows as viewed, and closes with its window.
use super::super::*;
use super::*;
use crate::composer::ComposerSnapshot;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{AccountKey, ChatId, MessageId, RequestId};
use crate::platform::MemorySecretStore;
use crate::state::{HistoryOpen, Session};
use crate::telegram::client::copy_and_parse;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

pub(super) struct Harness {
    pub(super) driver: ConnectDriver<Arc<RecordingSender>>,
    pub(super) recorder: Arc<RecordingSender>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    _dir: std::path::PathBuf,
}

pub(super) const ALICE: ChatId = ChatId(7);
pub(super) const BOB: ChatId = ChatId(8);

impl Harness {
    /// Two private chats, nothing unread: Alice (7) and Bob (8).
    pub(super) fn two_chats() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let session = Session::new(AccountKey::primary(), sink.clone());
        let driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
        let mut h = Harness {
            driver,
            recorder,
            seq: AtomicU64::new(0),
            sink,
            _dir: dir,
        };
        h.ingest(r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#);
        for (id, title) in [(ALICE.0, "Alice"), (BOB.0, "Bob")] {
            h.ingest(&format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"{title}","type":{{"@type":"chatTypePrivate","user_id":{id}}},"unread_count":0,"last_message":{}}}}}"#,
                message_json(id, 60, false)
            ));
            h.ingest(&format!(
                r#"{{"@type":"updateChatPosition","chat_id":{id},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"{id}","is_pinned":false}}}}"#
            ));
        }
        h
    }

    pub(super) fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.sink).unwrap())
            .unwrap();
    }

    pub(super) fn answer(&mut self, chat: ChatId, extra: RequestId, ids: &[i64]) {
        let messages: Vec<String> = ids
            .iter()
            .rev()
            .map(|id| message_json(chat.0, *id, false))
            .collect();
        self.ingest(&format!(
            r#"{{"@type":"messages","@extra":"{}","total_count":{},"messages":[{}]}}"#,
            extra.0,
            ids.len(),
            messages.join(",")
        ));
    }

    pub(super) fn sent(&self, kind: &str, chat: ChatId) -> Vec<Value> {
        self.recorder
            .snapshot()
            .iter()
            .filter(|j| j.contains(&format!("\"@type\":\"{kind}\"")))
            .map(|j| serde_json::from_str::<Value>(j).unwrap())
            .filter(|v| v["chat_id"] == chat.0)
            .collect()
    }

    pub(super) fn history(&self, chat: ChatId) -> &crate::state::HistoryState {
        self.driver.session.histories.get(&chat.0).expect("history")
    }
}

pub(super) fn message_json(chat: i64, id: i64, outgoing: bool) -> String {
    format!(
        r#"{{"@type":"message","id":{id},"chat_id":{chat},"is_outgoing":{outgoing},"date":1700000000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"m{id}","entities":[]}}}}}}"#
    )
}

#[test]
fn an_account_going_to_the_background_trims_the_chat_it_showed() {
    let mut h = Harness::two_chats();
    let page = h.driver.select_chat(ALICE).unwrap().unwrap();
    let ids: Vec<i64> = (1..=80).collect();
    h.answer(ALICE, page, &ids);
    assert_eq!(h.history(ALICE).messages.len(), 80);

    h.driver.leave_for_background().unwrap();
    assert_eq!(h.driver.session.open_chat_id(), None);
    assert_eq!(h.sent("closeChat", ALICE).len(), 1);
    assert_eq!(
        h.history(ALICE).messages.len(),
        crate::state::CLOSED_TAIL_KEEP,
        "trimmed without a frame to settle it"
    );
    assert_eq!(h.history(ALICE).newest_id(), Some(MessageId(80)));
}

#[test]
fn a_window_chat_opens_and_pages_beside_the_main_chat() {
    let mut h = Harness::two_chats();
    let main_page = h.driver.select_chat(ALICE).unwrap().unwrap();
    h.answer(ALICE, main_page, &[58, 59, 60]);

    let window_page = h.driver.open_chat_window(BOB).unwrap().expect("first page");
    assert_eq!(
        h.driver.session.open_chat_id(),
        Some(ALICE),
        "the main window keeps its chat"
    );
    assert!(h.driver.session.window_chats.contains(&BOB));
    assert!(h.driver.session.chat_is_shown(BOB));
    assert_eq!(h.sent("openChat", BOB).len(), 1);
    let request = h.sent("getChatHistory", BOB);
    assert_eq!(request.len(), 1);
    assert_eq!(request[0]["from_message_id"], 0);

    // The page lands although the main window shows another chat.
    h.answer(BOB, window_page, &[58, 59, 60]);
    assert!(h.history(BOB).contains(MessageId(60)));
    assert!(h.history(ALICE).contains(MessageId(60)));

    // Paging older goes to the window's chat, not the open one.
    let older = h
        .driver
        .fetch_history_for(BOB)
        .unwrap()
        .expect("older page");
    let request = h.sent("getChatHistory", BOB);
    assert_eq!(request.last().unwrap()["from_message_id"], 58);
    h.answer(BOB, older, &[50, 51, 58]);
    assert!(h.history(BOB).contains(MessageId(50)));
    // In-flight dedupe is per chat.
    assert_eq!(h.sent("getChatHistory", ALICE).len(), 1);
}

#[test]
fn window_chat_pages_survive_the_main_window_switching_chats() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    let window_page = h.driver.open_chat_window(BOB).unwrap().unwrap();
    // The main window switches away and back: its view generation moves on.
    h.driver.select_chat(ALICE).unwrap();
    let _ = h.driver.deselect_chat();
    h.driver.select_chat(ALICE).unwrap();
    h.answer(BOB, window_page, &[58, 59, 60]);
    assert!(
        h.history(BOB).contains(MessageId(60)),
        "a window chat's page is not stale after the main window moved on"
    );
}

#[test]
fn the_main_window_switching_away_keeps_a_window_chat_open() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(BOB).unwrap();
    // Bob is in the main window and gets a window: no second openChat.
    h.driver.open_chat_window(BOB).unwrap();
    assert_eq!(h.sent("openChat", BOB).len(), 1);

    // The main window moves to Alice: Bob stays open for its window.
    h.driver.select_chat(ALICE).unwrap();
    assert!(h.sent("closeChat", BOB).is_empty());
    assert_eq!(h.sent("openChat", ALICE).len(), 1);

    // Closing the window closes the chat; the main window is elsewhere.
    h.driver.close_chat_window(BOB).unwrap();
    assert_eq!(h.sent("closeChat", BOB).len(), 1);
    assert!(!h.driver.session.window_chats.contains(&BOB));
    // A second close is a no-op.
    h.driver.close_chat_window(BOB).unwrap();
    assert_eq!(h.sent("closeChat", BOB).len(), 1);
}

#[test]
fn closing_the_window_while_the_main_window_shows_the_chat_keeps_it_open() {
    let mut h = Harness::two_chats();
    h.driver.open_chat_window(BOB).unwrap();
    h.driver.select_chat(BOB).unwrap();
    assert_eq!(
        h.sent("openChat", BOB).len(),
        1,
        "already open for the window"
    );
    h.driver.close_chat_window(BOB).unwrap();
    assert!(h.sent("closeChat", BOB).is_empty());
    // The main window's own switch pairs the close now.
    h.driver.select_chat(ALICE).unwrap();
    assert_eq!(h.sent("closeChat", BOB).len(), 1);
}

#[test]
fn moving_the_active_chat_to_a_window_leaves_the_main_window_empty() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(BOB).unwrap();
    h.driver.open_chat_window(BOB).unwrap();
    h.driver.deselect_chat().unwrap();
    assert_eq!(h.driver.session.open_chat_id(), None);
    assert!(
        h.sent("closeChat", BOB).is_empty(),
        "the window still shows it"
    );
    assert!(h.driver.session.chat_is_shown(BOB));
    // Nothing to deselect twice.
    h.driver.deselect_chat().unwrap();
    assert_eq!(h.driver.session.open_chat_id(), None);
}

#[test]
fn window_rows_are_viewed_and_sends_go_to_the_window_chat() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    let page = h.driver.open_chat_window(BOB).unwrap().unwrap();
    h.answer(BOB, page, &[58, 59, 60]);
    // Opening views the newest message once the page is there.
    h.driver
        .view_messages(BOB, &[MessageId(59), MessageId(60)])
        .unwrap();
    let viewed = h.sent("viewMessages", BOB);
    assert!(!viewed.is_empty(), "rows of a window chat are reported");
    assert_eq!(
        viewed.last().unwrap()["source"]["@type"],
        "messageSourceChatHistory"
    );

    let generation = h.driver.session.view_generation;
    h.driver
        .send_snapshot(&ComposerSnapshot::capture(
            BOB,
            generation,
            "from the window",
        ))
        .unwrap();
    let sent = h.sent("sendMessage", BOB);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["input_message_content"]["text"]["text"],
        "from the window"
    );
    assert!(h.sent("sendMessage", ALICE).is_empty());
}

#[test]
fn a_chat_that_is_not_shown_cannot_page() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    assert!(h.driver.fetch_history_for(BOB).is_err());
    assert!(h.driver.fetch_history_newer_for(BOB).is_err());
    assert!(h.sent("getChatHistory", BOB).is_empty());
}

#[test]
fn a_window_chat_runs_the_open_chat_follow_ups_without_moving_the_main_view() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    h.driver.session.open = h.driver.session.open.with_topic(5);
    h.driver.open_chat_window(BOB).unwrap();
    // The follow-ups ran for Bob (its pinned message was asked for) with
    // the main window's view untouched.
    assert_eq!(
        h.sent("searchChatMessages", BOB).len(),
        1,
        "pinned messages asked for"
    );
    assert_eq!(h.driver.session.open_chat_id(), Some(ALICE));
    assert_eq!(h.driver.session.open_forum_topic(), Some(5));
    // Inside `with_window_chat` the window's chat is the open one, with a
    // plain view (no topic); outside, the main window's view is back.
    let seen = h.driver.with_window_chat(BOB, |driver| {
        (
            driver.session.open_chat_id(),
            driver.session.open_forum_topic(),
        )
    });
    assert_eq!(seen, (Some(BOB), None));
    assert_eq!(h.driver.session.open_chat_id(), Some(ALICE));
    assert_eq!(h.driver.session.open_forum_topic(), Some(5));
}

/// A channel in a chat window waits for `getMe` to learn its own
/// membership; the answer continues the probe for that window's chat, not
/// only the main window's.
#[test]
fn a_chat_windows_membership_probe_continues_when_getme_answers() {
    let mut h = Harness::two_chats();
    h.ingest(
        r#"{"@type":"updateNewChat","chat":{"id":-1001,"title":"News","type":{"@type":"chatTypeSupergroup","supergroup_id":1,"is_channel":true},"unread_count":0}}"#,
    );
    h.driver.select_chat(ALICE).unwrap();
    h.driver.open_chat_window(ChatId(-1001)).unwrap();
    assert!(h.sent("getChatMember", ChatId(-1001)).is_empty());
    let extra = h
        .recorder
        .snapshot()
        .iter()
        .filter_map(|j| serde_json::from_str::<Value>(j).ok())
        .find(|v| v["@type"] == "getMe")
        .and_then(|v| v["@extra"].as_str().map(str::to_string))
        .expect("getMe asked");
    h.ingest(&format!(
        r#"{{"@type":"user","@extra":"{extra}","id":99,"first_name":"Me","type":{{"@type":"userTypeRegular"}}}}"#
    ));
    assert_eq!(h.sent("getChatMember", ChatId(-1001)).len(), 1);
}

/// The shared-media gallery is part of a window's view: one opened in a
/// chat window is that chat's, and the main window's stays closed.
#[test]
fn a_gallery_opened_in_a_chat_window_belongs_to_that_window() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    h.driver.open_chat_window(BOB).unwrap();
    let opened = h
        .driver
        .with_window_chat(BOB, |driver| driver.open_shared_media());
    assert!(matches!(opened, Ok(true)));
    let seen = h.driver.with_window_chat(BOB, |driver| {
        let gallery = &driver.session.media.shared_media;
        (gallery.open(), gallery.chat_id())
    });
    assert_eq!(seen, (true, Some(BOB)));
    let main = &h.driver.session.media.shared_media;
    assert!(!main.open() && main.chat_id().is_none());
}

#[test]
fn a_search_typed_in_a_chat_window_searches_its_chat_and_answers_there() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    h.driver.open_chat_window(BOB).unwrap();
    // Typed in Bob's window; the debounce ends later, as the window's work
    // (the UI runs it with the window's state in place).
    let typed = h
        .driver
        .with_window_chat(BOB, |driver| driver.set_chat_search_query("m6"))
        .unwrap();
    let ChatSearchQueryOutcome::Debounced { token } = typed else {
        panic!("a typed query waits for the debounce: {typed:?}");
    };
    h.driver
        .with_window_chat(BOB, |driver| driver.commit_debounced_chat_search(token))
        .unwrap();
    let search = h.sent("searchChatMessages", BOB);
    let search = search.last().expect("Bob's chat was searched");
    assert_eq!(search["query"], "m6");
    let extra = search["@extra"].as_str().unwrap().to_string();

    // The answer arrives with the main window's view in place.
    h.ingest(&format!(
        r#"{{"@type":"foundChatMessages","@extra":"{extra}","total_count":1,"next_from_message_id":0,"messages":[{}]}}"#,
        message_json(BOB.0, 60, false)
    ));
    assert!(!h.driver.session.search.chat_search.is_open());
    let hits = h.driver.with_window_chat(BOB, |driver| {
        let state = &driver.session.search.chat_search;
        (state.chat_id(), state.hits().len())
    });
    assert_eq!(hits, (Some(BOB), 1), "the hits landed in Bob's window");
}

/// Text typed within the save's quiet second, then the account goes to
/// the background (a switch): the draft goes out through this client and
/// the slot is clean, so drafts from other devices land again.
#[test]
fn going_to_the_background_saves_the_draft_waiting_to_be_saved() {
    use crate::composer::DraftTopic;
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    let outcome = h
        .driver
        .note_composer_draft(ALICE, "half a thought", None, 1_000, true)
        .unwrap();
    assert!(matches!(outcome, DraftSaveOutcome::Debounced { .. }));
    assert!(h.driver.session.draft_is_dirty(ALICE, DraftTopic::Chat));

    h.driver.leave_for_background().unwrap();
    let drafts = h.sent("setChatDraftMessage", ALICE);
    assert_eq!(drafts.len(), 1);
    assert_eq!(
        drafts[0]["draft_message"]["content"]["text"]["text"],
        "half a thought"
    );
    assert!(!h.driver.session.draft_is_dirty(ALICE, DraftTopic::Chat));
}

/// The Instant View reader opens in the window that asked for it: the
/// answer lands in that window's view, not the main window's, and a
/// window closed meanwhile gets nothing.
#[test]
fn an_instant_view_opens_in_the_window_that_asked() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    h.driver.open_chat_window(BOB).unwrap();
    let ask = |h: &mut Harness, url: &str| {
        h.driver.session.enter_view(Some(BOB));
        let outcome = h.driver.open_instant_view(url);
        h.driver.session.enter_view(None);
        assert!(matches!(outcome, InstantViewOutcome::Requested));
        let sent = h.recorder.snapshot();
        let last: Value = serde_json::from_str(sent.last().expect("sent")).unwrap();
        last["@extra"].as_str().expect("extra").to_string()
    };
    let answer = |h: &mut Harness, extra: &str| {
        h.ingest(&format!(
            r#"{{"@type":"webPageInstantView","page_blocks":[],"@extra":"{extra}"}}"#
        ));
    };
    let extra = ask(&mut h, "https://example.com/a");
    answer(&mut h, &extra);
    assert!(
        h.driver.session.messages.instant_view.is_none(),
        "the main window shows no reader"
    );
    h.driver.session.enter_view(Some(BOB));
    let page = h.driver.session.messages.instant_view.take();
    h.driver.session.enter_view(None);
    assert_eq!(
        page.map(|page| page.url).as_deref(),
        Some("https://example.com/a")
    );

    let extra = ask(&mut h, "https://example.com/b");
    h.driver.close_chat_window(BOB).unwrap();
    answer(&mut h, &extra);
    assert!(h.driver.session.messages.instant_view.is_none());
}

/// A pin in a chat shown only in its own window refetches that chat's
/// pinned list: `updateMessageIsPinned` edits loaded rows only, and the
/// window's pinned bar reads the fetched list.
#[test]
fn a_new_pin_in_a_window_chat_refetches_its_pinned_list() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    h.driver.open_chat_window(BOB).unwrap();
    let pinned_fetches = |h: &Harness| {
        h.sent("searchChatMessages", BOB)
            .into_iter()
            .filter(|v| v["filter"]["@type"] == "searchMessagesFilterPinned")
            .collect::<Vec<_>>()
    };
    let first = pinned_fetches(&h);
    assert_eq!(first.len(), 1, "the window fetched its pins on open");
    let extra = first[0]["@extra"]
        .as_str()
        .expect("the request id")
        .to_string();
    h.ingest(&format!(
        r#"{{"@type":"foundChatMessages","@extra":"{extra}","total_count":0,"messages":[],"next_from_message_id":0}}"#
    ));

    h.ingest(r#"{"@type":"updateMessageIsPinned","chat_id":8,"message_id":60,"is_pinned":true}"#);
    assert_eq!(
        pinned_fetches(&h).len(),
        2,
        "the pin refetches the window chat's list"
    );
}

/// An unpin that lands while the pinned list is still being fetched takes
/// the message out of what is held, outdates the request in flight and
/// asks again; the old answer is dropped and the new one shows no
/// unpinned message.
#[test]
fn an_unpin_during_the_pinned_fetch_asks_again_and_the_message_stays_gone() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    h.driver.open_chat_window(BOB).unwrap();
    let pinned_fetches = |h: &Harness| {
        h.sent("searchChatMessages", BOB)
            .into_iter()
            .filter(|v| v["filter"]["@type"] == "searchMessagesFilterPinned")
            .collect::<Vec<_>>()
    };
    let first = pinned_fetches(&h);
    assert_eq!(first.len(), 1, "the window fetched its pins on open");
    let old = first[0]["@extra"].as_str().expect("id").to_string();

    h.ingest(r#"{"@type":"updateMessageIsPinned","chat_id":8,"message_id":60,"is_pinned":false}"#);
    let asked = pinned_fetches(&h);
    assert_eq!(asked.len(), 2, "the unpin asks the list again");
    let new = asked[1]["@extra"].as_str().expect("id").to_string();

    let answer = |extra: &str, ids: &[i64]| {
        let messages: Vec<String> = ids
            .iter()
            .map(|id| {
                format!(
                    r#"{{"@type":"message","id":{id},"chat_id":8,"is_pinned":true,"date":1,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"m","entities":[]}}}}}}"#
                )
            })
            .collect();
        format!(
            r#"{{"@type":"foundChatMessages","@extra":"{extra}","total_count":{},"messages":[{}],"next_from_message_id":0}}"#,
            ids.len(),
            messages.join(",")
        )
    };
    h.ingest(&answer(&old, &[60, 61]));
    let held = |h: &Harness| {
        h.driver
            .session
            .messages
            .pinned_messages
            .get(&(8, crate::ids::TopicId::None))
            .and_then(|fetch| fetch.data())
            .map(|page| page.messages.iter().map(|row| row.id.0).collect::<Vec<_>>())
    };
    assert_eq!(held(&h), None, "the old answer is dropped");
    h.ingest(&answer(&new, &[61]));
    assert_eq!(held(&h), Some(vec![61]), "the unpinned message is gone");
}

#[test]
fn pinned_messages_paginate_older_pages_and_preserve_total_count() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    let pinned_fetches = |h: &Harness| {
        h.sent("searchChatMessages", ALICE)
            .into_iter()
            .filter(|v| v["filter"]["@type"] == "searchMessagesFilterPinned")
            .collect::<Vec<_>>()
    };
    let first = pinned_fetches(&h);
    assert_eq!(first.len(), 1);
    let extra1 = first[0]["@extra"].as_str().expect("id").to_string();
    h.ingest(&format!(
        r#"{{"@type":"foundChatMessages","@extra":"{extra1}","total_count":145,"next_from_message_id":200,"messages":[
            {{"@type":"message","id":300,"chat_id":7,"is_pinned":true,"date":3,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"newest","entities":[]}}}}}},
            {{"@type":"message","id":200,"chat_id":7,"is_pinned":true,"date":2,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"middle","entities":[]}}}}}}
        ]}}"#
    ));
    assert_eq!(h.driver.session.pinned_total_count(ALICE), 145);
    assert_eq!(h.driver.session.pinned_list(ALICE).len(), 2);

    // Fetch next older page.
    assert!(h.driver.fetch_more_pinned_messages(ALICE).unwrap());
    // Duplicate call while loading is a no-op.
    assert!(!h.driver.fetch_more_pinned_messages(ALICE).unwrap());

    let asked = pinned_fetches(&h);
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1]["from_message_id"], 200);
    let extra2 = asked[1]["@extra"].as_str().expect("id").to_string();
    h.ingest(&format!(
        r#"{{"@type":"foundChatMessages","@extra":"{extra2}","total_count":145,"next_from_message_id":0,"messages":[
            {{"@type":"message","id":100,"chat_id":7,"is_pinned":true,"date":1,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"oldest","entities":[]}}}}}}
        ]}}"#
    ));
    assert_eq!(h.driver.session.pinned_total_count(ALICE), 145);
    assert_eq!(
        h.driver
            .session
            .pinned_list(ALICE)
            .iter()
            .map(|m| m.id.0)
            .collect::<Vec<_>>(),
        vec![300, 200, 100]
    );
    // Complete: no more pages requested.
    assert!(!h.driver.fetch_more_pinned_messages(ALICE).unwrap());
}

#[test]
fn failed_pinned_older_page_does_not_auto_retry_until_explicit_retry() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    let pinned_fetches = |h: &Harness| {
        h.sent("searchChatMessages", ALICE)
            .into_iter()
            .filter(|v| v["filter"]["@type"] == "searchMessagesFilterPinned")
            .collect::<Vec<_>>()
    };
    let first = pinned_fetches(&h);
    let extra1 = first[0]["@extra"].as_str().expect("id").to_string();
    h.ingest(&format!(
        r#"{{"@type":"foundChatMessages","@extra":"{extra1}","total_count":145,"next_from_message_id":200,"messages":[
            {{"@type":"message","id":300,"chat_id":7,"is_pinned":true,"date":3,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"newest","entities":[]}}}}}},
            {{"@type":"message","id":200,"chat_id":7,"is_pinned":true,"date":2,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"middle","entities":[]}}}}}}
        ]}}"#
    ));

    // Auto-load older page succeeds in sending the request.
    assert!(h.driver.fetch_more_pinned_messages(ALICE).unwrap());
    let asked = pinned_fetches(&h);
    assert_eq!(asked.len(), 2);
    let extra2 = asked[1]["@extra"].as_str().expect("id").to_string();

    // TDLib rejects the older page.
    h.ingest(&format!(
        r#"{{"@type":"error","@extra":"{extra2}","code":500,"message":"temporary failure"}}"#
    ));
    let older = h
        .driver
        .session
        .messages
        .pinned_page(ALICE.0, crate::ids::TopicId::None)
        .expect("page")
        .older;
    assert_eq!(
        older,
        crate::state::PinnedOlder::Failed {
            next_from_message_id: MessageId(200)
        }
    );

    // Scrolling/re-rendering row 0 calls `fetch_more_pinned_messages`:
    // MUST NOT resend on Failed (prevents infinite retry loop).
    assert!(!h.driver.fetch_more_pinned_messages(ALICE).unwrap());
    assert_eq!(pinned_fetches(&h).len(), 2);

    // Explicit Retry button click DOES resend the older page request.
    assert!(h.driver.retry_more_pinned_messages(ALICE).unwrap());
    assert_eq!(pinned_fetches(&h).len(), 3);
}

/// One debounced draft save waits at a time. Text typed in Bob's window
/// and then in the main window's Alice within the quiet second both
/// reach TDLib, and a send in Alice keeps Bob's waiting save.
#[test]
fn a_chat_windows_waiting_draft_survives_typing_and_sends_elsewhere() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(ALICE).unwrap();
    h.driver.open_chat_window(BOB).unwrap();
    let bob = h.driver.with_window_chat(BOB, |driver| {
        driver.note_composer_draft(BOB, "for bob", None, 1_000, true)
    });
    assert!(matches!(bob, Ok(DraftSaveOutcome::Debounced { .. })));
    let alice = h
        .driver
        .note_composer_draft(ALICE, "for alice", None, 1_100, true)
        .unwrap();
    let DraftSaveOutcome::Debounced { token, .. } = alice else {
        panic!("Alice's save waits its quiet second");
    };
    let bobs = h.sent("setChatDraftMessage", BOB);
    assert_eq!(
        bobs.len(),
        1,
        "Bob's draft went out when Alice was typed in"
    );
    assert_eq!(
        bobs[0]["draft_message"]["content"]["text"]["text"],
        "for bob"
    );

    let bob = h.driver.with_window_chat(BOB, |driver| {
        driver.note_composer_draft(BOB, "for bob, again", None, 1_200, true)
    });
    assert!(matches!(bob, Ok(DraftSaveOutcome::Debounced { .. })));
    // Bob's keystroke sent Alice's waiting save; its timer finds nothing.
    assert_eq!(h.sent("setChatDraftMessage", ALICE).len(), 1);
    assert!(h.driver.commit_debounced_draft(token).unwrap().is_none());
    // A send in Alice drops only Alice's waiting save.
    h.driver.cancel_pending_draft_of(ALICE);
    assert!(h.driver.flush_pending_draft().unwrap().is_some());
    assert_eq!(h.sent("setChatDraftMessage", BOB).len(), 2);
}

#[test]
fn a_failed_close_still_leaves_the_chat_the_main_window_cleared() {
    let mut h = Harness::two_chats();
    h.driver.select_chat(BOB).unwrap();
    // The close cannot be sent, but the main window has cleared its chat:
    // the session must not keep treating it as shown.
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let session = std::mem::replace(
        &mut h.driver.session,
        Session::new(AccountKey::primary(), sink),
    );
    let (_dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let mut broken = ConnectDriver::new(
        session,
        Arc::new(RefusesClose),
        test_credentials(),
        prepared,
    );
    let closed = broken.deselect_chat();
    assert!(closed.is_err(), "the failure is still reported");
    assert_eq!(broken.session.open_chat_id(), None);
    assert!(!broken.session.chat_is_shown(BOB));
}

/// Refuses `closeChat`, as a client closing mid-switch does.
struct RefusesClose;

impl JsonSender for Arc<RefusesClose> {
    fn send_json(&self, request: &str) -> Result<(), ConnectSendError> {
        if request.contains("\"closeChat\"") {
            Err(ConnectSendError::Native)
        } else {
            Ok(())
        }
    }
}

/// Refuses `getChatHistory`, as a client closing mid-open does.
struct RefusesHistory;

impl JsonSender for Arc<RefusesHistory> {
    fn send_json(&self, request: &str) -> Result<(), ConnectSendError> {
        if request.contains("\"getChatHistory\"") {
            Err(ConnectSendError::Native)
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_first_page_that_cannot_be_sent_ends_in_the_failed_row_and_is_not_asked_again() {
    let mut h = Harness::two_chats();
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let session = std::mem::replace(
        &mut h.driver.session,
        Session::new(AccountKey::primary(), sink),
    );
    let (_dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let mut broken = ConnectDriver::new(
        session,
        Arc::new(RefusesHistory),
        test_credentials(),
        prepared,
    );
    let opened = broken.select_chat_open(BOB, HistoryOpen::Default);
    assert!(matches!(opened, Err(ConnectSendError::Native)));
    assert!(
        broken.session.history_load_failed(BOB),
        "the Retry row shows"
    );
    // Rendering again asks nothing: a failed page waits for its Retry.
    assert!(matches!(broken.fetch_history(), Ok(None)));
}
