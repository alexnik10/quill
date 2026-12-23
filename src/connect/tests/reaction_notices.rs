//! What a reaction notification says, how often, and what it waits for.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const GROUP: i64 = 14;
const ADA: i64 = 31;

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    dyn_sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    /// A group, reactions notified from everyone, the app in the background.
    fn new(show_preview: bool) -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink = Arc::new(MemorySink::new());
        let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
        let mut rig = Self {
            driver,
            recorder,
            dyn_sink,
            seq,
            dir,
        };
        rig.ingest(
            json!({"@type": "updateNewChat", "chat": {"id": GROUP, "title": "Crew",
            "type": {"@type": "chatTypeSupergroup", "supergroup_id": 14, "is_channel": false},
            "unread_count": 0}}),
        );
        rig.ingest(
            json!({"@type": "updateUser", "user": {"id": ADA, "first_name": "Ada",
            "type": {"@type": "userTypeRegular"}, "status": {"@type": "userStatusEmpty"}}}),
        );
        rig.ingest(json!({"@type": "updateReactionNotificationSettings",
            "notification_settings": {"@type": "reactionNotificationSettings",
                "message_reaction_source": {"@type": "reactionNotificationSourceAll"},
                "story_reaction_source": {"@type": "reactionNotificationSourceNone"},
                "poll_vote_source": {"@type": "reactionNotificationSourceNone"},
                "sound_id": "-1", "show_preview": show_preview}}));
        rig.driver.session.app_active = false;
        rig
    }

    fn ingest(&mut self, value: Value) {
        self.driver
            .ingest(copy_and_parse(&value.to_string(), &self.seq, &self.dyn_sink).unwrap())
            .unwrap();
    }

    /// The newest request of type `ty`, if one was sent.
    fn asked(&self, ty: &str) -> Option<Value> {
        self.recorder
            .snapshot()
            .iter()
            .map(|sent| serde_json::from_str::<Value>(sent).unwrap())
            .rfind(|sent| sent["@type"] == ty)
    }

    fn react(&mut self, message: i64, reaction: Value, count: i32) {
        let unread: Vec<Value> = (count > 0)
            .then(|| {
                json!({"@type": "unreadReaction", "type": reaction, "is_big": false,
                    "sender_id": {"@type": "messageSenderUser", "user_id": ADA}})
            })
            .into_iter()
            .collect();
        self.ingest(
            json!({"@type": "updateMessageUnreadReactions", "chat_id": GROUP,
            "message_id": message, "unread_reactions": unread, "unread_reaction_count": count}),
        );
    }

    /// Answer the `getMessage` for message `id`, if it was asked.
    fn answer_message(&mut self, id: i64, content: Value) {
        if let Some(ask) = self.asked("getMessage") {
            self.ingest(
                json!({"@type": "message", "@extra": ask["@extra"], "id": id,
                "chat_id": GROUP, "is_outgoing": true, "content": content}),
            );
        }
    }

    /// The bodies of the notifications queued since the last call.
    fn bodies(&mut self) -> Vec<String> {
        std::mem::take(&mut self.driver.session.settings.pending_notifications)
            .into_iter()
            .map(|queued| queued.body)
            .collect()
    }
}

fn heart() -> Value {
    json!({"@type": "reactionTypeEmoji", "emoji": "\u{2764}"})
}

fn text(text: &str) -> Value {
    json!({"@type": "messageText",
        "text": {"@type": "formattedText", "text": text, "entities": []}})
}

fn said(rig: &mut Rig, content: Value) -> Vec<String> {
    rig.react(5, heart(), 1);
    rig.answer_message(5, content);
    rig.bodies()
}

#[test]
fn a_reaction_taken_back_and_added_again_notifies_once() {
    let mut rig = Rig::new(true);
    assert_eq!(said(&mut rig, text("hi")).len(), 1);
    rig.react(5, heart(), 0);
    rig.react(5, heart(), 1);
    rig.answer_message(5, text("hi"));
    assert_eq!(rig.bodies(), Vec::<String>::new());
}

#[test]
fn the_notification_says_what_was_reacted_to() {
    let photo = json!({"@type": "messagePhoto", "has_spoiler": false, "is_secret": false,
        "caption": {"@type": "formattedText", "text": "beach", "entities": []},
        "photo": {"@type": "photo", "sizes": []}});
    let contact = json!({"@type": "messageContact", "contact": {"@type": "contact",
        "phone_number": "1", "first_name": "Grace", "last_name": "Hopper",
        "vcard": "", "user_id": 0}});
    let spoiler = json!({"@type": "messageText", "text": {"@type": "formattedText",
        "text": "it was Bo", "entities": [{"@type": "textEntity", "offset": 7, "length": 2,
            "type": {"@type": "textEntityTypeSpoiler"}}]}});
    for (content, what) in [
        (text("See you"), "\"See you\""),
        (photo, "photo"),
        (contact, "contact Grace Hopper"),
        (spoiler, "\"it was \u{259a}\u{259a}\""),
    ] {
        let mut rig = Rig::new(true);
        assert_eq!(
            said(&mut rig, content),
            [format!("Ada: \u{2764} to your {what}")]
        );
    }
}

#[test]
fn a_custom_emoji_is_written_as_its_plain_emoji() {
    let mut rig = Rig::new(true);
    rig.react(
        5,
        json!({"@type": "reactionTypeCustomEmoji", "custom_emoji_id": "900"}),
        1,
    );
    rig.answer_message(5, text("hi"));
    if let Some(ask) = rig.asked("getCustomEmojiStickers") {
        rig.ingest(
            json!({"@type": "stickers", "@extra": ask["@extra"], "stickers": [
            {"@type": "sticker", "id": "900", "set_id": "1", "width": 100, "height": 100,
             "emoji": "\u{1f525}", "format": {"@type": "stickerFormatWebp"},
             "full_type": {"@type": "stickerFullTypeCustomEmoji", "custom_emoji_id": "900",
                "needs_repainting": false},
             "sticker": {"@type": "file", "id": 3, "size": 1, "expected_size": 1,
                "local": {"@type": "localFile", "path": "", "can_be_downloaded": true,
                    "is_downloading_active": false, "is_downloading_completed": false},
                "remote": {"@type": "remoteFile", "id": "r", "unique_id": "u"}}}]}),
        );
    }
    assert_eq!(rig.bodies(), ["Ada: \u{1f525} to your \"hi\""]);
}

#[test]
fn a_hidden_text_or_sender_stays_hidden() {
    // "Show sender and emoji" off: neither, and no text either.
    let mut rig = Rig::new(false);
    let body = said(&mut rig, text("secret plans"));
    assert_eq!(body, ["New reaction to your message"]);
    // "Show message preview" off: the sender and emoji, nothing of the text.
    let mut rig = Rig::new(true);
    rig.driver.session.settings.notify_view = crate::notify::NotifyView::ShowName;
    assert_eq!(
        said(&mut rig, text("secret plans")),
        ["Ada: \u{2764} to your message"]
    );
}

/// A `getMessage` TDLib refuses still notifies, naming no kind.
#[test]
fn a_message_that_cannot_be_read_is_your_message() {
    let mut rig = Rig::new(true);
    rig.react(5, heart(), 1);
    let ask = rig.asked("getMessage").expect("asked for the message");
    rig.ingest(
        json!({"@type": "error", "@extra": ask["@extra"], "code": 404,
        "message": "Not Found"}),
    );
    assert_eq!(rig.bodies(), ["Ada: \u{2764} to your message"]);
}

fn custom(id: i64) -> Value {
    json!({"@type": "reactionTypeCustomEmoji", "custom_emoji_id": id.to_string()})
}

/// The poll loop's timed work, `seconds` from now.
fn ticks_after(rig: &mut Rig, seconds: u64) {
    let later = crate::clock::Instant::now() + std::time::Duration::from_secs(seconds);
    let network = crate::net_watch::NetworkState {
        epoch: 0,
        available: true,
    };
    rig.driver.poll_ticks(TickScope::Background, later, network);
}

#[test]
fn a_reaction_taken_back_while_its_notice_waits_is_not_announced() {
    let mut rig = Rig::new(true);
    rig.react(5, heart(), 1);
    rig.react(5, heart(), 0);
    rig.answer_message(5, text("hi"));
    assert_eq!(rig.bodies(), Vec::<String>::new());
}

/// An answer that never comes, for this emoji or for another one, holds
/// nothing back for long.
#[test]
fn a_lost_emoji_lookup_does_not_hold_the_notice() {
    let mut rig = Rig::new(true);
    rig.driver.lookup_custom_emoji(&[111]).expect("sent");
    rig.react(5, custom(900), 1);
    rig.answer_message(5, text("hi"));
    let ask = rig.asked("getCustomEmojiStickers").expect("asked");
    assert_eq!(
        ask["custom_emoji_ids"],
        json!(["900"]),
        "its own lookup goes out beside the lost one"
    );
    assert_eq!(rig.bodies(), Vec::<String>::new(), "still waiting");
    assert!(
        rig.driver
            .next_deadline(crate::clock::Instant::now(), 0)
            .is_some(),
        "the poll loop wakes for it"
    );
    ticks_after(&mut rig, 11);
    assert_eq!(rig.bodies(), ["Ada: Reaction to your \"hi\""]);
}

#[test]
fn a_spoiler_in_a_rich_message_stays_masked() {
    let rich = json!({"@type": "messageRichMessage", "message": {"@type": "richMessage",
    "is_full": true, "is_rtl": false, "blocks": [{"@type": "pageBlockParagraph",
    "text": {"@type": "richTexts", "texts": [
        {"@type": "richTextPlain", "text": "it was "},
        {"@type": "richTextSpoiler", "text": {"@type": "richTextPlain", "text": "Bo"}}
    ]}}]}});
    let mut rig = Rig::new(true);
    assert_eq!(
        said(&mut rig, rich.clone()),
        ["Ada: \u{2764} to your \"it was \u{259a}\u{259a}\""]
    );
    // An ordinary message notification, too.
    rig.ingest(
        json!({"@type": "updateNewMessage", "message": {"id": 1048576,
        "chat_id": GROUP, "is_outgoing": false, "content": rich,
        "sender_id": {"@type": "messageSenderUser", "user_id": ADA}}}),
    );
    let bodies = rig.bodies();
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0].ends_with("it was \u{259a}\u{259a}"), "{bodies:?}");
}

/// A notice dropped before it was shown silences nothing.
#[test]
fn a_dropped_notice_leaves_the_next_one_to_show() {
    let mut rig = Rig::new(true);
    rig.react(5, heart(), 1);
    // The person looks at the chat before the message arrives.
    rig.driver.select_chat(crate::ids::ChatId(GROUP)).unwrap();
    rig.driver.session.app_active = true;
    rig.answer_message(5, text("hi"));
    assert_eq!(rig.bodies(), Vec::<String>::new());
    rig.driver.session.app_active = false;
    rig.react(5, heart(), 0);
    rig.react(5, heart(), 1);
    rig.answer_message(5, text("hi"));
    assert_eq!(rig.bodies().len(), 1);
}
