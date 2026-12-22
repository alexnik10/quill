//! Connect-driver tests: actions on a message loaded only in a forum topic,
//! reply thread or Saved Messages topic work as on one in the chat's main
//! history, and a topic downloads nothing its rules forbid.
use super::topic_media::{Fixture, messages};
use crate::composer::{DeleteConfirm, ForwardDraft};
use crate::ids::{ChatId, MessageId, TopicId};

const CHAT: i64 = 16;

/// Forum 16, topic 3 open: messages 101..=108, even ids our own.
fn topic() -> Fixture {
    let mut f = Fixture::forum_topic_open();
    f.supergroup(20, false);
    f
}

#[test]
fn a_topic_message_is_deleted() {
    let mut f = topic();
    let confirm =
        DeleteConfirm::for_message(ChatId(CHAT), MessageId(102), true, false).expect("deletable");
    f.driver.delete_confirmed(&confirm).unwrap();
    assert_eq!(f.sent("deleteMessages")[0]["message_ids"][0], 102);
}

#[test]
fn selected_topic_messages_are_deleted() {
    let mut f = topic();
    f.driver
        .delete_selected(ChatId(CHAT), &[MessageId(102), MessageId(104)], true)
        .unwrap();
    assert_eq!(
        f.sent("deleteMessages")[0]["message_ids"],
        serde_json::json!([102, 104])
    );
}

#[test]
fn topic_messages_are_forwarded() {
    let mut f = topic();
    let draft = ForwardDraft::from_message(ChatId(CHAT), TopicId::forum(3), MessageId(103), false)
        .expect("forwardable");
    f.driver.forward_messages(ChatId(20), &draft).unwrap();
    assert_eq!(f.sent("forwardMessages")[0]["message_ids"][0], 103);
}

#[test]
fn a_topic_message_link_is_asked_for() {
    let mut f = topic();
    f.driver
        .get_message_link(ChatId(CHAT), MessageId(103))
        .unwrap();
    assert_eq!(
        f.sent("getMessageProperties").last().unwrap()["message_id"],
        103
    );
}

#[test]
fn a_topic_message_is_pinned() {
    let mut f = topic();
    f.driver
        .toggle_pin_chat_message(ChatId(CHAT), MessageId(103))
        .unwrap();
    assert_eq!(f.sent("pinChatMessage")[0]["message_id"], 103);
}

#[test]
fn a_topic_message_takes_a_reaction() {
    let mut f = topic();
    f.driver
        .toggle_message_reaction(ChatId(CHAT), MessageId(103), "\u{1F44D}")
        .unwrap();
    assert_eq!(f.sent("addMessageReaction")[0]["message_id"], 103);
}

/// Every loaded copy goes: here the topic's row and the main history's.
#[test]
fn a_deleted_message_leaves_every_loaded_copy() {
    let mut f = topic();
    f.ingest(&format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":150,"chat_id":{CHAT},"is_outgoing":false,"topic_id":{{"@type":"messageTopicForum","forum_topic_id":3}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"m","entities":[]}}}}}}}}"#
    ));
    assert!(
        f.driver
            .session
            .loaded_message(ChatId(CHAT), MessageId(150))
            .is_some()
    );
    f.ingest(&format!(
        r#"{{"@type":"updateDeleteMessages","chat_id":{CHAT},"message_ids":[102,150],"is_permanent":true,"from_cache":false}}"#
    ));
    for id in [102, 150] {
        assert!(
            f.driver
                .session
                .all_loaded_messages()
                .all(|message| message.id != MessageId(id)),
            "{id} is still loaded somewhere"
        );
    }
}

/// A download TDLib refuses to take must not leave the topic without its
/// messages.
#[test]
fn a_refused_download_still_asks_for_the_topic() {
    let mut f = Fixture::new();
    f.supergroup(CHAT, true);
    f.driver.session.settings.media_prefs.data_saver = true;
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    f.driver.select_topic(3).unwrap();
    let extra = f.extra("searchChatMessages");
    f.ingest(&format!(
        r#"{{"@type":"foundChatMessages","@extra":"{extra}","total_count":99,"next_from_message_id":101,"messages":[{}]}}"#,
        messages(CHAT, Some(r#"{"@type":"messageTopicForum","forum_topic_id":3}"#))
    ));
    f.driver.deselect_topic();
    f.driver.session.settings.media_prefs.data_saver = false;
    let asked = f.sent("searchChatMessages").len();
    f.recorder.refuse(Some("downloadFile"));
    f.driver.select_topic(3).unwrap();
    assert_eq!(f.sent("searchChatMessages").len(), asked + 1);
}

/// The content of one topic row, downloaded under `setup`'s settings: the
/// files a full download was asked for.
fn topic_downloads(content: &str, setup: impl FnOnce(&mut Fixture)) -> Vec<i64> {
    let mut f = Fixture::new();
    setup(&mut f);
    f.supergroup(CHAT, true);
    f.driver.select_chat(ChatId(CHAT)).unwrap();
    f.driver.select_topic(3).unwrap();
    let extra = f.extra("searchChatMessages");
    f.ingest(&format!(
        r#"{{"@type":"foundChatMessages","@extra":"{extra}","total_count":1,"next_from_message_id":0,"messages":[{{"id":101,"chat_id":{CHAT},"is_outgoing":false,"topic_id":{{"@type":"messageTopicForum","forum_topic_id":3}},"content":{content}}}]}}"#
    ));
    f.downloaded().into_iter().collect()
}

fn file(id: i32, size: i64) -> String {
    format!(
        r#"{{"@type":"file","id":{id},"size":{size},"expected_size":{size},"local":{{"@type":"localFile","path":"","can_be_downloaded":true}}}}"#
    )
}

fn video(size: i64, secret: bool) -> String {
    format!(
        r#"{{"@type":"messageVideo","video":{{"@type":"video","duration":1,"width":320,"height":240,"file_name":"v.mp4","mime_type":"video/mp4","video":{}}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"is_secret":{secret}}}"#,
        file(32, size)
    )
}

#[test]
fn a_topic_downloads_nothing_its_rules_forbid() {
    let spoiler = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","sizes":[{{"@type":"photoSize","type":"y","width":1280,"height":960,"photo":{}}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"has_spoiler":true}}"#,
        file(12, 24)
    );
    assert!(
        topic_downloads(&spoiler, |_| {}).is_empty(),
        "spoiler photo"
    );
    assert!(
        topic_downloads(&video(24, true), |_| {}).is_empty(),
        "secret video"
    );
    let saver = |f: &mut Fixture| f.driver.session.settings.media_prefs.data_saver = true;
    assert!(
        topic_downloads(&video(24, false), saver).is_empty(),
        "data saver"
    );
    let over = 2 << 20;
    assert!(
        topic_downloads(&video(over, false), |_| {}).is_empty(),
        "over the limit"
    );
    // The control: the same video within the limit downloads.
    assert_eq!(topic_downloads(&video(24, false), |_| {}), vec![32]);
}
