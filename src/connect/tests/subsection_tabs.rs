//! Connect-driver tests: subsection tabs (bots with topics).
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::settings::load_media_prefs;
use crate::subsection_tabs::SubsectionTabsMode;
use crate::telegram::client::copy_and_parse;
use crate::telegram::envelope::AuthorizationState;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn bot_user_json(id: i64, has_topics: bool, allows: bool) -> String {
    format!(
        r#"{{"@type":"updateUser","user":{{"id":{id},"first_name":"Bot","type":{{"@type":"userTypeBot","can_be_edited":false,"can_join_groups":false,"can_read_all_group_messages":false,"has_main_web_app":false,"has_topics":{has_topics},"allows_users_to_create_topics":{allows},"can_manage_bots":false,"is_inline":false,"inline_query_placeholder":"","supports_guest_queries":false,"is_guard":false,"need_location":false,"can_connect_to_business":false,"can_be_added_to_attachment_menu":false,"active_user_count":0}}}}}}"#
    )
}

fn bot_chat_json(id: i64) -> String {
    format!(
        r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"Bot","type":{{"@type":"chatTypePrivate","user_id":{id}}},"unread_count":0,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"1","is_pinned":false}}]}}}}"#
    )
}

fn sent(recorder: &RecordingSender, ty: &str) -> Vec<Value> {
    recorder
        .snapshot()
        .into_iter()
        .map(|j| serde_json::from_str::<Value>(&j).unwrap())
        .filter(|v| v["@type"] == ty)
        .collect()
}

/// A bot chat with `has_topics` loads its topics as soon as it is known
/// (for the chat-row topic line) and again is deduped on open; topic
/// selection is allowed and pages the topic's history.
#[test]
fn bot_with_topics_fetches_topics_and_selects_topic() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    // A plain bot: no topic fetch.
    ingest(&mut driver, &bot_user_json(51, false, false));
    ingest(&mut driver, &bot_chat_json(51));
    assert!(sent(&recorder, "getForumTopics").is_empty());
    assert!(!driver.session.chat_has_topics(ChatId(51)));

    ingest(&mut driver, &bot_user_json(41, true, true));
    ingest(&mut driver, &bot_chat_json(41));
    let fetches = sent(&recorder, "getForumTopics");
    assert_eq!(fetches.len(), 1, "one getForumTopics for the bot chat");
    assert_eq!(fetches[0]["chat_id"], 41);
    assert!(driver.session.chat_has_topics(ChatId(41)));
    // Opening the chat while the fetch is in flight doesn't double it.
    driver.select_chat(ChatId(41)).unwrap();
    assert_eq!(sent(&recorder, "getForumTopics").len(), 1);

    let extra = fetches[0]["@extra"].as_str().unwrap().to_string();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"forumTopics","@extra":"{extra}","total_count":1,"topics":[{{"info":{{"@type":"forumTopicInfo","chat_id":41,"forum_topic_id":7,"name":"Trips","icon":{{"@type":"forumTopicIcon","color":7322096,"custom_emoji_id":"0"}},"is_general":false,"is_closed":false,"is_hidden":false}},"last_message":{{"id":90,"chat_id":41,"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"hi","entities":[]}}}}}},"order":"5","is_pinned":false,"unread_count":2,"last_read_inbox_message_id":80}}],"next_offset_date":0,"next_offset_message_id":0,"next_offset_forum_topic_id":0}}"#
        ),
    );
    let topics = driver.session.ordered_forum_topics(ChatId(41));
    assert_eq!(topics[0].icon_color, 7322096);
    assert_eq!(topics[0].last_message_id, 90);
    assert!(driver.session.subsection_tabs_used_for(ChatId(41)));

    driver.select_topic(7).unwrap();
    let search = sent(&recorder, "searchChatMessages");
    assert_eq!(search.last().unwrap()["topic_id"]["forum_topic_id"], 7);

    // Mark as read: `viewMessages` on the topic's last message.
    driver.mark_forum_topic_read(ChatId(41), 7).unwrap();
    let view = sent(&recorder, "viewMessages");
    let view = view.last().unwrap();
    assert_eq!(view["message_ids"][0], 90);
    assert_eq!(view["source"]["@type"], "messageSourceForumTopicHistory");
    assert_eq!(
        driver.session.ordered_forum_topics(ChatId(41))[0].unread_count,
        0
    );

    // Mute: `setForumTopicNotificationSettings` with only `mute_for` set.
    driver.set_forum_topic_muted(ChatId(41), 7, true).unwrap();
    let mute = sent(&recorder, "setForumTopicNotificationSettings");
    assert_eq!(mute[0]["forum_topic_id"], 7);
    assert_eq!(
        mute[0]["notification_settings"]["use_default_mute_for"],
        false
    );
    assert!(
        driver.session.ordered_forum_topics(ChatId(41))[0]
            .notification_settings
            .is_muted()
    );

    // Pin works in a bot chat (no supergroup admin rights involved).
    assert!(
        driver
            .toggle_forum_topic_pinned(ChatId(41), 7, true)
            .unwrap()
            .is_some()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The layout toggle cycles Top → Bottom → Left → Top and persists per
/// chat in `media_prefs.json`.
#[test]
fn tabs_mode_cycles_and_persists() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let paths = prepared.paths.clone();
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let chat = ChatId(41);
    assert_eq!(
        driver.session.subsection_tabs_mode(chat),
        SubsectionTabsMode::Top
    );
    assert_eq!(
        driver.cycle_subsection_tabs_mode(chat),
        SubsectionTabsMode::Bottom
    );
    assert_eq!(
        load_media_prefs(&paths).subsection_tabs_modes.get(&41),
        Some(&SubsectionTabsMode::Bottom)
    );
    assert_eq!(
        driver.cycle_subsection_tabs_mode(chat),
        SubsectionTabsMode::Left
    );
    assert_eq!(
        load_media_prefs(&paths).subsection_tabs_modes.get(&41),
        Some(&SubsectionTabsMode::Left)
    );
    // Other chats keep the default.
    assert_eq!(
        driver.session.subsection_tabs_mode(ChatId(42)),
        SubsectionTabsMode::Top
    );
    assert_eq!(
        driver.cycle_subsection_tabs_mode(chat),
        SubsectionTabsMode::Top
    );
    assert!(load_media_prefs(&paths).subsection_tabs_modes.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Selecting a topic in a bot's private chat opens it and pages its history
/// with `searchChatMessages` + `messageTopicForum` (schema 1.8.67 line 3003:
/// "A topic in a forum supergroup chat or a chat with a bot"); TDLib's
/// `updateForumTopic` triggers a `getForumTopic` refetch for the count.
#[test]
fn bot_private_chat_topic_select_sends_exact_request() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    ingest(&mut driver, &bot_user_json(41, true, true));
    ingest(&mut driver, &bot_chat_json(41));
    driver.select_chat(ChatId(41)).unwrap();
    let extra = sent(&recorder, "getForumTopics")[0]["@extra"]
        .as_str()
        .unwrap()
        .to_string();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"forumTopics","@extra":"{extra}","total_count":1,"topics":[{{"info":{{"@type":"forumTopicInfo","chat_id":41,"forum_topic_id":12,"name":"Make it default","icon":{{"@type":"forumTopicIcon","color":0,"custom_emoji_id":"0"}},"is_general":false,"is_closed":false,"is_hidden":false}},"last_message":null,"order":"5","is_pinned":false,"unread_count":16,"last_read_inbox_message_id":0}}],"next_offset_date":0,"next_offset_message_id":0,"next_offset_forum_topic_id":0}}"#
        ),
    );

    driver.select_topic(12).unwrap();
    assert_eq!(driver.session.open_forum_topic(), Some(12));
    let search = sent(&recorder, "searchChatMessages");
    let search = search.last().unwrap();
    assert_eq!(search["chat_id"], 41);
    assert_eq!(search["query"], "");
    assert_eq!(search["from_message_id"], 0);
    assert_eq!(
        search["topic_id"],
        serde_json::json!({"@type": "messageTopicForum", "forum_topic_id": 12})
    );
    // The answer lands in the topic's history.
    let extra = search["@extra"].as_str().unwrap().to_string();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"foundChatMessages","@extra":"{extra}","total_count":1,"next_from_message_id":0,"messages":[{{"id":700,"chat_id":41,"is_outgoing":false,"topic_id":{{"@type":"messageTopicForum","forum_topic_id":12}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"hi","entities":[]}}}}}}]}}"#
        ),
    );
    assert_eq!(driver.session.open_forum_topic(), Some(12));
    assert!(
        driver.session.threads.topic_histories[&(41, 12)]
            .messages
            .contains_key(&700)
    );

    // Read elsewhere: `updateForumTopic` -> `getForumTopic` -> TDLib's count.
    ingest(
        &mut driver,
        r#"{"@type":"updateForumTopic","chat_id":41,"forum_topic_id":12,"is_pinned":false,"last_read_inbox_message_id":700,"last_read_outbox_message_id":0,"unread_mention_count":0,"unread_reaction_count":0,"unread_poll_vote_count":0,"notification_settings":{"@type":"chatNotificationSettings"},"draft_message":null}"#,
    );
    let refetch = sent(&recorder, "getForumTopic");
    assert_eq!(refetch.len(), 1);
    assert_eq!(refetch[0]["forum_topic_id"], 12);
    let extra = refetch[0]["@extra"].as_str().unwrap().to_string();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"forumTopic","@extra":"{extra}","info":{{"@type":"forumTopicInfo","chat_id":41,"forum_topic_id":12,"name":"Make it default","icon":{{"@type":"forumTopicIcon","color":0,"custom_emoji_id":"0"}},"is_general":false,"is_closed":false,"is_hidden":false}},"last_message":null,"order":"5","is_pinned":false,"unread_count":0,"last_read_inbox_message_id":700}}"#
        ),
    );
    assert_eq!(
        driver.session.ordered_forum_topics(ChatId(41))[0].unread_count,
        0
    );
    // An own message in the topic doesn't bump the count locally.
    ingest(
        &mut driver,
        r#"{"@type":"updateNewMessage","message":{"id":701,"chat_id":41,"is_outgoing":true,"topic_id":{"@type":"messageTopicForum","forum_topic_id":12},"content":{"@type":"messageText","text":{"@type":"formattedText","text":"thanks","entities":[]}}}}"#,
    );
    assert_eq!(
        driver.session.ordered_forum_topics(ChatId(41))[0].unread_count,
        0
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Live regression (Hermesio, "make this into a"): the list said 0 unread,
/// opening the topic loaded its messages and the badge came back as 16.
/// Opening a topic must read what is on screen *as topic history*
/// (`messageSourceForumTopicHistory`, also for rows already seen in "All"),
/// and a `forumTopic` answer whose read position covers the last message
/// shows no badge whatever count it carries.
#[test]
fn opening_topic_reads_it_and_never_resurrects_a_stale_count() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    ingest(&mut driver, &bot_user_json(41, true, true));
    ingest(&mut driver, &bot_chat_json(41));
    driver.select_chat(ChatId(41)).unwrap();
    let extra = sent(&recorder, "getForumTopics")[0]["@extra"]
        .as_str()
        .unwrap()
        .to_string();
    let topic = |unread: i32, read: i64| {
        format!(
            r#""info":{{"@type":"forumTopicInfo","chat_id":41,"forum_topic_id":5,"name":"make this into a","icon":{{"@type":"forumTopicIcon","color":0,"custom_emoji_id":"0"}},"is_general":false,"is_closed":false,"is_hidden":false}},"last_message":{{"id":800,"chat_id":41,"is_outgoing":false,"topic_id":{{"@type":"messageTopicForum","forum_topic_id":5}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"done","entities":[]}}}}}},"order":"5","is_pinned":false,"unread_count":{unread},"last_read_inbox_message_id":{read}"#
        )
    };
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"forumTopics","@extra":"{extra}","total_count":1,"topics":[{{{}}}],"next_offset_date":0,"next_offset_message_id":0,"next_offset_forum_topic_id":0}}"#,
            topic(0, 800)
        ),
    );
    assert_eq!(
        driver.session.ordered_forum_topics(ChatId(41))[0].unread_count,
        0
    );

    // Row 800 was already seen (and read) in "All".
    driver
        .session
        .histories
        .entry(41)
        .or_default()
        .views
        .mark_done([800]);

    driver.select_topic(5).unwrap();
    driver.view_messages(ChatId(41), &[MessageId(800)]).unwrap();
    let views = sent(&recorder, "viewMessages");
    let view = views.last().expect("topic rows are read again");
    assert_eq!(view["message_ids"][0], 800);
    assert_eq!(view["source"]["@type"], "messageSourceForumTopicHistory");

    // TDLib's per-topic answer may carry a count computed from the loaded
    // messages; the read position covers the last message, so no badge.
    ingest(
        &mut driver,
        r#"{"@type":"updateForumTopic","chat_id":41,"forum_topic_id":5,"is_pinned":false,"last_read_inbox_message_id":800,"last_read_outbox_message_id":0,"unread_mention_count":0,"unread_reaction_count":0,"unread_poll_vote_count":0,"notification_settings":{"@type":"chatNotificationSettings"},"draft_message":null}"#,
    );
    let refetch = sent(&recorder, "getForumTopic");
    let extra = refetch.last().unwrap()["@extra"]
        .as_str()
        .unwrap()
        .to_string();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"forumTopic","@extra":"{extra}",{}}}"#,
            topic(16, 800)
        ),
    );
    assert_eq!(
        driver.session.ordered_forum_topics(ChatId(41))[0].unread_count,
        0
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A forum in a chat list loads its topics when it appears, once, and only
/// after a request really went out; an error is final.
#[test]
fn forums_in_a_list_load_their_topics_when_they_appear() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    // The chat id of supergroup `n`.
    let id = |n: i64| -1_000_000_000_000 - n;
    let chat = |n: i64, listed: bool| {
        let positions = if listed {
            r#","positions":[{"@type":"chatPosition","list":{"@type":"chatListMain"},"order":"5","is_pinned":false}]"#
        } else {
            ""
        };
        format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{},"title":"Forum","type":{{"@type":"chatTypeSupergroup","supergroup_id":{n},"is_channel":false}},"unread_count":0{positions}}}}}"#,
            id(n)
        )
    };
    let forum = |n: i64| {
        format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{n},"is_forum":true}}}}"#
        )
    };
    // A plain supergroup asks for nothing; turning into a forum does.
    ingest(&mut driver, &chat(61, true));
    assert!(sent(&recorder, "getForumTopics").is_empty());
    ingest(&mut driver, &forum(61));
    let fetches = sent(&recorder, "getForumTopics");
    assert_eq!(fetches.len(), 1);
    assert_eq!(fetches[0]["chat_id"], id(61));
    assert!(driver.session.threads.forum_row_asked(id(61)));
    // A repeated update does not ask again.
    ingest(&mut driver, &forum(61));
    assert_eq!(sent(&recorder, "getForumTopics").len(), 1);
    // A TDLib error is final: the row reads "No chats" and nothing is resent.
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"CHANNEL_INVALID"}}"#,
            fetches[0]["@extra"].as_str().unwrap()
        ),
    );
    assert!(driver.session.threads.forum_topics_failed(id(61)));
    ingest(&mut driver, &forum(61));
    assert_eq!(sent(&recorder, "getForumTopics").len(), 1);
    // A forum that is in no chat list is not preloaded; once it enters one it is.
    ingest(&mut driver, &chat(63, false));
    ingest(&mut driver, &forum(63));
    assert_eq!(sent(&recorder, "getForumTopics").len(), 1);
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateChatPosition","chat_id":{},"position":{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"7","is_pinned":false}}}}"#,
            id(63)
        ),
    );
    assert_eq!(sent(&recorder, "getForumTopics").len(), 2);
    // A forum seen while the account is not ready is asked later.
    driver.session.auth = AuthorizationState::WaitPhoneNumber;
    ingest(&mut driver, &chat(62, true));
    ingest(&mut driver, &forum(62));
    assert_eq!(sent(&recorder, "getForumTopics").len(), 2);
    assert!(!driver.session.threads.forum_row_asked(id(62)));
    driver.session.auth = AuthorizationState::Ready;
    driver.preload_known_forums();
    assert_eq!(sent(&recorder, "getForumTopics").len(), 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn forum_topic_notification_settings_updates_resets_and_rolls_back_on_error() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
    let ingest = |driver: &mut ConnectDriver<Arc<RecordingSender>>, json: &str| {
        driver
            .ingest(copy_and_parse(json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };
    let chat_id = -1_000_000_000_077_i64;
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{chat_id},"title":"Forum","type":{{"@type":"chatTypeSupergroup","supergroup_id":77,"is_channel":false}},"unread_count":0,"positions":[{{"@type":"chatPosition","list":{{"@type":"chatListMain"}},"order":"5","is_pinned":false}}]}}}}"#
        ),
    );
    ingest(
        &mut driver,
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":77,"is_forum":true}}"#,
    );
    let fetch_extra = sent(&recorder, "getForumTopics")[0]["@extra"]
        .as_str()
        .unwrap()
        .to_string();
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"forumTopics","@extra":"{fetch_extra}","total_count":1,"topics":[{{"info":{{"@type":"forumTopicInfo","chat_id":{chat_id},"forum_topic_id":9,"name":"Releases","icon":{{"@type":"forumTopicIcon","color":0,"custom_emoji_id":"0"}},"is_general":false,"is_closed":false,"is_hidden":false}},"last_message":null,"order":"5","is_pinned":false,"unread_count":0,"last_read_inbox_message_id":0,"notification_settings":{{"@type":"chatNotificationSettings","use_default_mute_for":true,"mute_for":0,"use_default_sound":true,"sound_id":"0","use_default_show_preview":true,"show_preview":true,"use_default_mute_stories":true,"mute_stories":false,"use_default_story_sound":true,"story_sound_id":"0","use_default_show_story_poster":true,"show_story_poster":true,"use_default_disable_pinned_message_notifications":true,"disable_pinned_message_notifications":false,"use_default_disable_mention_notifications":true,"disable_mention_notifications":false}}}}],"next_offset_date":0,"next_offset_message_id":0,"next_offset_forum_topic_id":0}}"#
        ),
    );

    driver
        .set_forum_topic_mute_for(ChatId(chat_id), 9, 3600)
        .unwrap()
        .unwrap();
    driver
        .set_forum_topic_sound(ChatId(chat_id), 9, false, 901)
        .unwrap()
        .unwrap();
    let preview_req = driver
        .set_forum_topic_show_preview(ChatId(chat_id), 9, false)
        .unwrap()
        .unwrap();

    let sent_notifs = sent(&recorder, "setForumTopicNotificationSettings");
    assert_eq!(sent_notifs.len(), 3);
    let last = &sent_notifs[2];
    assert_eq!(last["chat_id"], chat_id);
    assert_eq!(last["forum_topic_id"], 9);
    assert_eq!(last["notification_settings"]["use_default_mute_for"], false);
    assert_eq!(last["notification_settings"]["mute_for"], 3600);
    assert_eq!(last["notification_settings"]["use_default_sound"], false);
    assert_eq!(last["notification_settings"]["sound_id"], 901);
    assert_eq!(
        last["notification_settings"]["use_default_show_preview"],
        false
    );
    assert_eq!(last["notification_settings"]["show_preview"], false);

    // An error on the preview request rolls back only preview (since shown matches).
    ingest(
        &mut driver,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"TOPIC_NOT_MODIFIED"}}"#,
            preview_req.as_extra()
        ),
    );
    let topic = &driver.session.threads.forum_topics.get(&chat_id).unwrap()[0];
    assert!(topic.notification_settings.use_default_show_preview);
    assert_eq!(topic.notification_settings.mute_for, 3600);
    assert!(!driver.session.chats_state.chat_action_error.is_empty());

    // Resetting restores every `use_default_*` flag to true.
    driver
        .reset_forum_topic_notification_settings(ChatId(chat_id), 9)
        .unwrap()
        .unwrap();
    let reset_req = sent(&recorder, "setForumTopicNotificationSettings")
        .pop()
        .unwrap();
    assert_eq!(
        reset_req["notification_settings"]["use_default_mute_for"],
        true
    );
    assert_eq!(
        reset_req["notification_settings"]["use_default_sound"],
        true
    );
    assert_eq!(
        reset_req["notification_settings"]["use_default_show_preview"],
        true
    );
    let topic = &driver.session.threads.forum_topics.get(&chat_id).unwrap()[0];
    assert_eq!(
        topic.notification_settings,
        crate::telegram::envelope::ChatNotificationSettings::default()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
