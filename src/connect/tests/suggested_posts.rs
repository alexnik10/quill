//! Connect-driver tests: suggested posts in channel direct messages
//! (recorded TDLib JSON in, requests out).
use super::super::*;
use super::*;
use crate::composer::{DraftTopic, SendOptions};
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId};
use crate::platform::MemorySecretStore;
use crate::suggested_posts::{
    DirectMessagesRole, SuggestBar, SuggestTerms, SuggestedPostState, SuggestedPrice,
};
use crate::telegram::client::copy_and_parse;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const CHAT: ChatId = ChatId(-1_000_000_000_077);

struct Fixture {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    dyn_sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let dyn_sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
        Self {
            driver,
            recorder,
            dyn_sink,
            seq,
            dir,
        }
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.dyn_sink).unwrap())
            .unwrap();
    }

    fn sent(&self, ty: &str) -> Vec<Value> {
        self.recorder
            .snapshot()
            .into_iter()
            .filter_map(|j| serde_json::from_str::<Value>(&j).ok())
            .filter(|v| v["@type"] == ty)
            .collect()
    }

    fn last(&self, ty: &str) -> Value {
        self.sent(ty).last().cloned().unwrap_or(Value::Null)
    }

    /// The direct messages group of a channel, as a member, opened.
    fn open_direct_messages(&mut self, administered: bool) {
        self.ingest(&format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{},"title":"News","type":{{"@type":"chatTypeSupergroup","supergroup_id":77,"is_channel":false}},"unread_count":0}}}}"#,
            CHAT.0
        ));
        self.ingest(&format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":77,"is_channel":false,"is_direct_messages_group":true,"is_administered_direct_messages_group":{administered},"status":{{"@type":"chatMemberStatusMember"}}}}}}"#
        ));
        self.driver.select_chat(CHAT).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stars(count: i64, send_date: i32) -> SuggestTerms {
    SuggestTerms {
        price: Some(SuggestedPrice::Stars(count)),
        send_date,
    }
}

#[test]
fn supergroup_flags_give_the_role() {
    let mut f = Fixture::new();
    f.open_direct_messages(false);
    assert_eq!(
        f.driver.session.direct_messages_role(CHAT),
        Some(DirectMessagesRole::Member)
    );
    f.ingest(
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":77,"is_direct_messages_group":true,"is_administered_direct_messages_group":true,"status":{"@type":"chatMemberStatusMember"}}}"#,
    );
    assert_eq!(
        f.driver.session.direct_messages_role(CHAT),
        Some(DirectMessagesRole::Admin)
    );
    f.ingest(
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":77,"status":{"@type":"chatMemberStatusMember"}}}"#,
    );
    assert_eq!(f.driver.session.direct_messages_role(CHAT), None);
}

#[test]
fn approve_sends_the_date_and_blocks_a_second_tap() {
    let mut f = Fixture::new();
    f.open_direct_messages(true);
    // An offer that already names a time: the request sends 0.
    f.ingest(&format!(
        r#"{{"@type":"updateNewMessage","message":{{"@type":"message","id":{id},"chat_id":{chat},"sender_id":{{"@type":"messageSenderUser","user_id":5}},"is_outgoing":false,"date":1700000000,"topic_id":{{"@type":"messageTopicDirectMessages","direct_messages_chat_topic_id":42}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Post me","entities":[]}}}},"suggested_post_info":{{"@type":"suggestedPostInfo","price":null,"send_date":1900000000,"state":{{"@type":"suggestedPostStatePending"}},"can_be_approved":true,"can_be_declined":true}}}}}}"#,
        id = 4 << 20,
        chat = CHAT.0
    ));
    f.driver
        .approve_suggested_post(CHAT, MessageId(4 << 20), 1_900_000_000)
        .unwrap();
    assert_eq!(f.last("approveSuggestedPost")["send_date"], 0);
    // A post without a time sends the one picked in the time box.
    f.driver
        .approve_suggested_post(CHAT, MessageId(5 << 20), 1_900_000_000)
        .unwrap();
    let sent = f.last("approveSuggestedPost");
    assert_eq!(sent["chat_id"], CHAT.0);
    assert_eq!(sent["message_id"], 5 << 20);
    assert_eq!(sent["send_date"], 1_900_000_000);
    assert!(
        f.driver
            .approve_suggested_post(CHAT, MessageId(5 << 20), 0)
            .is_err()
    );
    let extra = sent["@extra"].as_str().unwrap_or_default().to_string();
    f.ingest(&format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#));
    f.driver
        .approve_suggested_post(CHAT, MessageId(5 << 20), 0)
        .unwrap();
    assert_eq!(f.last("approveSuggestedPost")["send_date"], 0);
}

#[test]
fn decline_sends_the_reason_and_an_error_becomes_a_note() {
    let mut f = Fixture::new();
    f.open_direct_messages(true);
    f.driver
        .decline_suggested_post(CHAT, MessageId(6 << 20), "  Not our topic ")
        .unwrap();
    let sent = f.last("declineSuggestedPost");
    assert_eq!(sent["comment"], "Not our topic");
    let extra = sent["@extra"].as_str().unwrap_or_default().to_string();
    f.ingest(&format!(
        r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"SUGGESTED_POST_WRONG"}}"#
    ));
    let failures = f.driver.session.take_suggested_post_failures();
    assert_eq!(
        failures,
        vec![crate::suggested_posts::SuggestedPostFailure::Note(
            "Couldn't decline the post: invalid request.".to_string()
        )]
    );
    assert!(!f.driver.session.suggested_post_busy(CHAT.0, 6 << 20));
}

#[test]
fn a_low_balance_asks_for_a_top_up_instead_of_a_toast() {
    let mut f = Fixture::new();
    f.open_direct_messages(false);
    f.driver
        .add_offer(CHAT, MessageId(3 << 20), stars(900, 0))
        .unwrap();
    let extra = f.last("addOffer")["@extra"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    f.ingest(&format!(
        r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"BALANCE_TOO_LOW"}}"#
    ));
    assert_eq!(
        f.driver.session.take_suggested_post_failures(),
        vec![crate::suggested_posts::SuggestedPostFailure::BalanceLow(
            crate::suggested_posts::SuggestedPostPurpose::AddOffer {
                chat_id: CHAT.0,
                message_id: 3 << 20,
                price: Some(SuggestedPrice::Stars(900)),
            }
        )]
    );
}

/// Sweep s4-payments-2, 13-108: two refused payments between two frames
/// are both kept for the UI, not only the last.
#[test]
fn two_low_balance_refusals_between_frames_are_both_kept() {
    let mut f = Fixture::new();
    f.open_direct_messages(false);
    for message in [3_i64, 4] {
        f.driver
            .add_offer(CHAT, MessageId(message << 20), stars(900, 0))
            .unwrap();
        let extra = f.last("addOffer")["@extra"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        f.ingest(&format!(
            r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"BALANCE_TOO_LOW"}}"#
        ));
    }
    assert_eq!(f.driver.session.take_suggested_post_failures().len(), 2);
    assert!(f.driver.session.take_suggested_post_failures().is_empty());
}

/// Failures nobody shows (a locked app) are capped, the oldest dropped.
#[test]
fn unshown_failures_are_capped_and_keep_the_newest() {
    use crate::suggested_posts::{MAX_FAILURES, SuggestedPostFailure};
    let mut f = Fixture::new();
    let posts = &mut f.driver.session.payments.suggested_posts;
    for n in 0..(MAX_FAILURES + 5) {
        posts.push_failure(SuggestedPostFailure::Note(n.to_string()));
    }
    let kept = f.driver.session.take_suggested_post_failures();
    assert_eq!(kept.len(), MAX_FAILURES);
    assert_eq!(
        kept.last(),
        Some(&SuggestedPostFailure::Note((MAX_FAILURES + 4).to_string()))
    );
    assert_eq!(
        kept.first(),
        Some(&SuggestedPostFailure::Note("5".to_string()))
    );
}

#[test]
fn add_offer_carries_the_complete_terms() {
    let mut f = Fixture::new();
    f.open_direct_messages(false);
    f.driver
        .add_offer(CHAT, MessageId(7 << 20), stars(50, 1_900_000_000))
        .unwrap();
    let sent = f.last("addOffer");
    let info = &sent["options"]["suggested_post_info"];
    assert_eq!(info["@type"], "inputSuggestedPostInfo");
    assert_eq!(info["price"]["@type"], "suggestedPostPriceStar");
    assert_eq!(info["price"]["star_count"], 50);
    assert_eq!(info["send_date"], 1_900_000_000);
    // The first offer is answered before the next one goes out.
    let extra = sent["@extra"].as_str().unwrap_or_default().to_string();
    f.ingest(&format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#));
    // TDLib 1.8.72 no longer accepts suggestedPostPriceGram on input.
    assert!(
        f.driver
            .add_offer(
                CHAT,
                MessageId(7 << 20),
                SuggestTerms {
                    price: Some(SuggestedPrice::TonCents(250)),
                    send_date: 0,
                },
            )
            .is_err()
    );
    assert_eq!(f.sent("addOffer").len(), 1);
    f.driver
        .add_offer(
            CHAT,
            MessageId(7 << 20),
            SuggestTerms {
                price: None,
                send_date: 0,
            },
        )
        .unwrap();
    let info = f.last("addOffer")["options"]["suggested_post_info"].clone();
    assert!(info["price"].is_null());
    assert_eq!(info["send_date"], 0);
}

#[test]
fn changed_content_is_a_new_reply_and_media_is_copied() {
    let mut f = Fixture::new();
    f.open_direct_messages(true);
    // The suggestion sits in a direct messages topic; the change goes there.
    f.ingest(&format!(
        r#"{{"@type":"updateNewMessage","message":{{"@type":"message","id":{id},"chat_id":{chat},"sender_id":{{"@type":"messageSenderUser","user_id":5}},"is_outgoing":false,"date":1700000000,"topic_id":{{"@type":"messageTopicDirectMessages","direct_messages_chat_topic_id":42}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Post me","entities":[]}}}},"suggested_post_info":{{"@type":"suggestedPostInfo","price":null,"send_date":0,"state":{{"@type":"suggestedPostStatePending"}},"can_be_approved":true,"can_be_declined":true}}}}}}"#,
        id = 8 << 20,
        chat = CHAT.0
    ));
    f.driver
        .send_suggested_change(
            CHAT,
            MessageId(8 << 20),
            "New **text**",
            false,
            stars(10, 0),
        )
        .unwrap();
    let sent = f.last("sendMessage");
    assert_eq!(sent["topic_id"]["@type"], "messageTopicDirectMessages");
    assert_eq!(sent["topic_id"]["direct_messages_chat_topic_id"], 42);
    assert_eq!(sent["reply_to"]["message_id"], 8 << 20);
    assert_eq!(sent["input_message_content"]["@type"], "inputMessageText");
    assert_eq!(sent["input_message_content"]["text"]["text"], "New text");
    assert_eq!(
        sent["options"]["suggested_post_info"]["price"]["star_count"],
        10
    );
    f.driver
        .send_suggested_change(CHAT, MessageId(8 << 20), "Caption", true, stars(10, 0))
        .unwrap();
    let content = f.last("sendMessage")["input_message_content"].clone();
    assert_eq!(content["@type"], "inputMessageForwarded");
    assert_eq!(content["copy_options"]["send_copy"], true);
    assert_eq!(content["copy_options"]["replace_caption"], true);
    assert_eq!(content["copy_options"]["new_caption"]["text"], "Caption");
    // TDLib 1.8.72 rejects suggestedPostPriceGram on input.
    let before = f.sent("sendMessage").len();
    assert!(
        f.driver
            .send_suggested_change(
                CHAT,
                MessageId(8 << 20),
                "Gram offer",
                false,
                SuggestTerms {
                    price: Some(SuggestedPrice::TonCents(100)),
                    send_date: 0,
                },
            )
            .is_err()
    );
    assert_eq!(f.sent("sendMessage").len(), before);
}

#[test]
fn a_send_with_the_bar_is_a_suggested_post() {
    let options = SendOptions {
        suggested_post: Some(stars(25, 0)),
        ..SendOptions::default()
    };
    let json = crate::telegram::requests::send_text(
        crate::ids::RequestId(1),
        CHAT,
        None,
        "post me",
        None,
        &options,
    );
    let sent: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
    assert_eq!(
        sent["options"]["suggested_post_info"]["price"]["star_count"],
        25
    );
    let plain = crate::telegram::requests::send_text(
        crate::ids::RequestId(2),
        CHAT,
        None,
        "plain",
        None,
        &SendOptions::default(),
    );
    let plain: Value = serde_json::from_str(&plain).unwrap_or(Value::Null);
    assert!(plain["options"]["suggested_post_info"].is_null());
}

#[test]
fn the_bar_rides_the_draft_both_ways() {
    let mut f = Fixture::new();
    f.open_direct_messages(false);
    // The UI puts the bar up in the session, then flushes the draft.
    f.driver
        .session
        .payments
        .suggested_posts
        .bars
        .insert(CHAT.0, SuggestBar::new(stars(30, 0)));
    let outcome = f
        .driver
        .note_composer_draft_in(CHAT, DraftTopic::Chat, "", None, 1_000, false)
        .unwrap();
    assert_eq!(outcome, DraftSaveOutcome::Sent);
    let draft = f.last("setChatDraftMessage");
    assert_eq!(
        draft["draft_message"]["suggested_post_info"]["price"]["star_count"],
        30
    );
    let stored = f.driver.session.draft_for(CHAT, DraftTopic::Chat).cloned();
    assert_eq!(stored.and_then(|d| d.suggested_post), Some(stars(30, 0)));
    // TDLib answers the save; until then a reported draft is the save.
    let extra = draft["@extra"].as_str().unwrap_or_default().to_owned();
    f.ingest(&format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#));

    // Another client's draft with other terms moves the bar.
    f.ingest(&format!(
        r#"{{"@type":"updateChatDraftMessage","chat_id":{},"draft_message":{{"@type":"draftMessage","reply_to":null,"date":5,"content":{{"@type":"draftMessageContentText","text":{{"@type":"formattedText","text":"hi","entities":[]}},"link_preview_options":null}},"effect_id":"0","suggested_post_info":{{"@type":"inputSuggestedPostInfo","price":{{"@type":"suggestedPostPriceGram","gram_cent_count":120}},"send_date":0}}}},"positions":[]}}"#,
        CHAT.0
    ));
    assert_eq!(
        f.driver
            .session
            .suggest_bar(CHAT)
            .map(|bar| bar.terms.price),
        Some(Some(SuggestedPrice::TonCents(120)))
    );

    // Closing the bar clears the suggestion from the draft.
    f.driver
        .session
        .payments
        .suggested_posts
        .bars
        .remove(&CHAT.0);
    f.driver
        .note_composer_draft_in(CHAT, DraftTopic::Chat, "hi", None, 2_000, false)
        .unwrap();
    let draft = f.last("setChatDraftMessage");
    assert!(draft["draft_message"]["suggested_post_info"].is_null());
    assert_eq!(f.driver.session.suggest_bar(CHAT), None);
}

#[test]
fn info_updates_change_the_loaded_message() {
    let mut f = Fixture::new();
    f.open_direct_messages(true);
    f.ingest(&format!(
        r#"{{"@type":"updateNewMessage","message":{{"@type":"message","id":{id},"chat_id":{chat},"sender_id":{{"@type":"messageSenderUser","user_id":5}},"is_outgoing":false,"date":1700000000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Post me","entities":[]}}}},"suggested_post_info":{{"@type":"suggestedPostInfo","price":null,"send_date":0,"state":{{"@type":"suggestedPostStatePending"}},"can_be_approved":true,"can_be_declined":true}}}}}}"#,
        id = 9 << 20,
        chat = CHAT.0
    ));
    let state = |f: &Fixture| {
        f.driver
            .session
            .histories
            .get(&CHAT.0)
            .and_then(|h| h.messages.get(&(9 << 20)))
            .and_then(|m| m.extras.suggested_post)
            .map(|info| info.state)
    };
    assert_eq!(state(&f), Some(SuggestedPostState::Proposed));
    f.ingest(&format!(
        r#"{{"@type":"updateMessageSuggestedPostInfo","chat_id":{},"message_id":{},"suggested_post_info":{{"@type":"suggestedPostInfo","price":null,"send_date":0,"state":{{"@type":"suggestedPostStateApproved"}},"can_be_approved":false,"can_be_declined":false}}}}"#,
        CHAT.0,
        9 << 20
    ));
    assert_eq!(state(&f), Some(SuggestedPostState::Approved));
    f.ingest(&format!(
        r#"{{"@type":"updateMessageSuggestedPostInfo","chat_id":{},"message_id":{},"suggested_post_info":null}}"#,
        CHAT.0,
        9 << 20
    ));
    assert_eq!(state(&f), None);
}

/// 03-012: the bar of an edit stays up until its send answers; a refusal
/// keeps the terms, the answer takes the bar down.
#[test]
fn the_edit_bar_stays_until_the_send_answers() {
    use crate::suggested_posts::BarSend;
    let mut f = Fixture::new();
    f.open_direct_messages(true);
    let bar = SuggestBar::editing(stars(10, 0), MessageId(8 << 20));
    f.driver
        .session
        .payments
        .suggested_posts
        .bars
        .insert(CHAT.0, bar);
    f.driver
        .send_suggested_change(CHAT, MessageId(8 << 20), "Text", false, stars(10, 0))
        .unwrap();
    let sending = |f: &Fixture| f.driver.session.suggest_bar(CHAT).map(|bar| bar.send());
    assert!(sending(&f).is_some_and(BarSend::is_sending));
    // A second send waits for the first one's answer.
    assert!(
        f.driver
            .send_suggested_change(CHAT, MessageId(8 << 20), "Text", false, stars(10, 0))
            .is_err()
    );
    let extra = f.last("sendMessage")["@extra"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    f.ingest(&format!(
        r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"BALANCE_TOO_LOW"}}"#
    ));
    assert_eq!(sending(&f), Some(BarSend::Idle), "the terms are kept");
    f.driver
        .send_suggested_change(CHAT, MessageId(8 << 20), "Text", false, stars(10, 0))
        .unwrap();
    let extra = f.last("sendMessage")["@extra"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    f.ingest(&format!(
        r#"{{"@type":"message","@extra":"{extra}","id":{id},"chat_id":{chat},"sender_id":{{"@type":"messageSenderUser","user_id":1}},"is_outgoing":true,"date":1700000000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Text","entities":[]}}}}}}"#,
        id = 10 << 20,
        chat = CHAT.0
    ));
    assert_eq!(f.driver.session.suggest_bar(CHAT), None);
}

/// 06-041: an offer update does not free the post while its approve is out.
#[test]
fn an_offer_update_keeps_the_approve_busy_until_it_answers() {
    let mut f = Fixture::new();
    f.open_direct_messages(true);
    f.driver
        .approve_suggested_post(CHAT, MessageId(5 << 20), 1_900_000_000)
        .unwrap();
    f.ingest(&format!(
        r#"{{"@type":"updateMessageSuggestedPostInfo","chat_id":{},"message_id":{},"suggested_post_info":{{"@type":"suggestedPostInfo","price":null,"send_date":0,"state":{{"@type":"suggestedPostStatePending"}},"can_be_approved":true,"can_be_declined":true}}}}"#,
        CHAT.0,
        5 << 20
    ));
    assert!(
        f.driver
            .approve_suggested_post(CHAT, MessageId(5 << 20), 0)
            .is_err(),
        "the first approve is still out"
    );
    assert_eq!(f.sent("approveSuggestedPost").len(), 1);
    let extra = f.last("approveSuggestedPost")["@extra"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    f.ingest(&format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#));
    f.driver
        .approve_suggested_post(CHAT, MessageId(5 << 20), 0)
        .unwrap();
}

/// A second submit of the offer box before the first answer sends nothing;
/// the answer frees the message for the next offer.
#[test]
fn a_second_offer_waits_for_the_first_answer() {
    let mut f = Fixture::new();
    f.open_direct_messages(false);
    let message = MessageId(3 << 20);
    f.driver.add_offer(CHAT, message, stars(900, 0)).unwrap();
    assert!(f.driver.session.suggested_offer_busy(CHAT.0, message.0));
    assert!(f.driver.add_offer(CHAT, message, stars(950, 0)).is_err());
    let sent = |f: &Fixture| f.sent("addOffer").len();
    assert_eq!(sent(&f), 1);
    let extra = f.last("addOffer")["@extra"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    f.ingest(&format!(
        r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"BAD"}}"#
    ));
    assert!(!f.driver.session.suggested_offer_busy(CHAT.0, message.0));
    f.driver.add_offer(CHAT, message, stars(950, 0)).unwrap();
    assert_eq!(sent(&f), 2);
    // The offer's own message answer frees the post too.
    assert!(f.driver.session.suggested_offer_busy(CHAT.0, message.0));
    let extra = f.last("addOffer")["@extra"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    f.ingest(&format!(
        r#"{{"@type":"message","@extra":"{extra}","id":{},"chat_id":{},"is_outgoing":true,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"offer","entities":[]}}}}}}"#,
        (9 << 20),
        CHAT.0,
    ));
    assert!(!f.driver.session.suggested_offer_busy(CHAT.0, message.0));
}
