//! Connect-driver tests: TDLib 1.8.72 Newsfeed core, channel hide-from-chat-lists,
//! and manual-clock `sendMessageViewMetrics` integration.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, MessageId, RequestId};
use crate::platform::MemorySecretStore;
use crate::state::fetch::Fetch;
use crate::state::{
    FeedEdge, FeedPage, InterestSave, NewsfeedOutcome, NewsfeedSponsored, RecommendedSearch,
};
use crate::telegram::client::copy_and_parse;
use crate::telegram::envelope::{
    ChatJoinResult, NewsfeedPosition, NewsfeedRecommendation, ReportSponsoredResult,
};
use crate::telegram::requests::{MessageSource, NewsfeedAction, NewsfeedEvent};
use crate::view_metrics::VisibleMessage;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

struct Rig {
    driver: ConnectDriver<Arc<RecordingSender>>,
    recorder: Arc<RecordingSender>,
    seq: AtomicU64,
    sink: Arc<dyn DiagnosticSink>,
    _dir: std::path::PathBuf,
}

impl Rig {
    fn new() -> Self {
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let driver = ready_driver(&recorder, prepared, &sink, &seq);
        Self {
            driver,
            recorder,
            seq,
            sink,
            _dir: dir,
        }
    }

    fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.sink).unwrap())
            .unwrap();
    }

    fn set_bool_option(&mut self, name: &str, value: bool) {
        self.ingest(&format!(
            r#"{{"@type":"updateOption","name":"{name}","value":{{"@type":"optionValueBoolean","value":{value}}}}}"#
        ));
    }

    fn set_me_premium(&mut self, is_premium: bool) {
        self.ingest(
            r#"{"@type":"updateOption","name":"my_id","value":{"@type":"optionValueInteger","value":"7"}}"#,
        );
        self.ingest(&format!(
            r#"{{"@type":"updateUser","user":{{"@type":"user","id":7,"first_name":"Me","is_premium":{is_premium}}}}}"#
        ));
    }

    fn enable_newsfeed(&mut self) {
        self.set_bool_option("is_newsfeed_available", true);
        self.set_bool_option("need_premium_for_newsfeed", false);
    }

    fn last(&self) -> Value {
        serde_json::from_str(&self.recorder.snapshot().last().cloned().unwrap()).unwrap()
    }

    fn ok(&mut self, extra: RequestId) {
        self.ingest(&format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0));
    }

    fn error(&mut self, extra: RequestId, message: &str) {
        self.ingest(&format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"{message}"}}"#,
            extra.0
        ));
    }
}

fn msg_json(chat_id: i64, id: i64, date: i32) -> String {
    format!(
        r#"{{"@type":"message","id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"post {id}","entities":[]}}}}}}"#
    )
}

#[test]
fn option_gates_block_and_allow_newsfeed_and_premium() {
    let mut rig = Rig::new();
    assert!(!rig.driver.session.newsfeed_available());
    assert_eq!(
        rig.driver.fetch_newsfeed(0, FeedPage::Newest, 20).unwrap(),
        None
    );
    assert_eq!(
        rig.driver
            .fetch_recommended_newsfeed(20, false, false)
            .unwrap(),
        None
    );
    assert_eq!(
        rig.driver.search_recommended_newsfeed("rust", 20).unwrap(),
        None
    );
    assert_eq!(
        rig.driver
            .toggle_chat_is_hidden_from_chat_lists(-1001, true)
            .unwrap(),
        None
    );

    // Available, but requires Premium and user is not Premium.
    rig.set_bool_option("is_newsfeed_available", true);
    rig.set_bool_option("need_premium_for_newsfeed", true);
    rig.set_me_premium(false);
    assert!(!rig.driver.session.newsfeed_available());
    assert_eq!(
        rig.driver.fetch_newsfeed(0, FeedPage::Newest, 20).unwrap(),
        None
    );

    // User becomes Premium -> allowed.
    rig.set_me_premium(true);
    assert!(rig.driver.session.newsfeed_available());
    let req = rig
        .driver
        .fetch_newsfeed(0, FeedPage::Newest, 20)
        .unwrap()
        .expect("fetch_newsfeed should send");
    assert_eq!(rig.last()["@type"], "getNewsfeed");
    assert_eq!(rig.last()["@extra"], req.as_extra());
}

#[test]
fn chronological_feed_paging_dedup_edges_and_read_position() {
    let mut rig = Rig::new();
    rig.enable_newsfeed();

    // First page (Newest)
    let req1 = rig
        .driver
        .fetch_newsfeed(0, FeedPage::Newest, 20)
        .unwrap()
        .unwrap();
    // In-flight dedup blocks second fetch for same folder.
    assert_eq!(
        rig.driver.fetch_newsfeed(0, FeedPage::Newest, 20).unwrap(),
        None
    );
    let m1 = msg_json(-1001, 10, 1000);
    let m2 = msg_json(-1002, 20, 2000);
    rig.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{}","total_count":2,"messages":[{m1},{m2}]}}"#,
        req1.0
    ));
    let feed = rig.driver.session.newsfeed.feed(0).unwrap();
    assert_eq!(feed.items.len(), 2);
    // Newest first.
    assert_eq!(feed.items[0].id, MessageId(20));
    assert_eq!(feed.items[1].id, MessageId(10));
    assert_eq!(feed.cursor().newer, FeedEdge::End);
    assert_eq!(feed.cursor().older, FeedEdge::More);
    // Newer is at End so FeedPage::Newer is a no-op.
    assert_eq!(
        rig.driver.fetch_newsfeed(0, FeedPage::Newer, 20).unwrap(),
        None
    );

    // Older page uses oldest_position and merges without duplicates.
    let req2 = rig
        .driver
        .fetch_newsfeed(0, FeedPage::Older, 20)
        .unwrap()
        .unwrap();
    assert_eq!(rig.last()["from_position"]["message_id"], 10);
    let m0 = msg_json(-1001, 5, 500);
    rig.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{}","total_count":2,"messages":[{m1},{m0}]}}"#,
        req2.0
    ));
    assert_eq!(rig.driver.session.newsfeed.feed(0).unwrap().items.len(), 3);

    // Empty older page marks Older = End.
    let req3 = rig
        .driver
        .fetch_newsfeed(0, FeedPage::Older, 20)
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{}","total_count":0,"messages":[]}}"#,
        req3.0
    ));
    assert_eq!(
        rig.driver.session.newsfeed.feed(0).unwrap().cursor().older,
        FeedEdge::End
    );
    assert_eq!(
        rig.driver.fetch_newsfeed(0, FeedPage::Older, 20).unwrap(),
        None
    );

    // readNewsfeed + updateNewsfeedReadPosition monotonic guard.
    let pos1 = NewsfeedPosition {
        date: 1000,
        chat_id: -1001,
        message_id: 10,
    };
    let read_req = rig.driver.read_newsfeed(0, pos1).unwrap().unwrap();
    // Same or older position while in flight is skipped.
    assert_eq!(rig.driver.read_newsfeed(0, pos1).unwrap(), None);
    rig.ok(read_req);
    rig.ingest(
        r#"{"@type":"updateNewsfeedReadPosition","chat_folder_id":0,"read_position":{"@type":"newsfeedPosition","date":1000,"chat_id":-1001,"message_id":10}}"#,
    );
    assert_eq!(
        rig.driver.session.newsfeed.read_positions.get(&0),
        Some(&pos1)
    );
    assert!(!rig.driver.session.newsfeed.read_moves(0, &pos1));
}

#[test]
fn recommended_append_search_and_interest_categories() {
    let mut rig = Rig::new();
    rig.enable_newsfeed();

    // Fetch initial recommended list.
    let req1 = rig
        .driver
        .fetch_recommended_newsfeed(50, false, false)
        .unwrap()
        .unwrap();
    let m1 = msg_json(-1001, 100, 1000);
    rig.ingest(&format!(
        r#"{{"@type":"newsfeedRecommendations","@extra":"{}","recommendation_id":"111","items":[{{"@type":"newsfeedItemMessage","message":{m1},"recommendation_rank":1}}]}}"#,
        req1.0
    ));
    assert_eq!(
        rig.driver.session.newsfeed.recommendation_of(-1001, 100),
        Some(NewsfeedRecommendation {
            recommendation_id: 111,
            rank: 1,
        })
    );

    // Append a second recommended list.
    let req2 = rig
        .driver
        .fetch_recommended_newsfeed(50, false, true)
        .unwrap()
        .unwrap();
    let m2 = msg_json(-1002, 200, 1001);
    rig.ingest(&format!(
        r#"{{"@type":"newsfeedRecommendations","@extra":"{}","recommendation_id":"222","items":[{{"@type":"newsfeedItemMessage","message":{m2},"recommendation_rank":1}}]}}"#,
        req2.0
    ));
    assert_eq!(
        rig.driver
            .session
            .newsfeed
            .recommended
            .data()
            .unwrap()
            .len(),
        2
    );

    // Search recommended: empty clears to Inactive, non-empty loads & answers, stale ignored.
    let s1 = rig
        .driver
        .search_recommended_newsfeed("first", 20)
        .unwrap()
        .unwrap();
    let s2 = rig
        .driver
        .search_recommended_newsfeed("second", 20)
        .unwrap()
        .unwrap();
    // Stale s1 answer must be ignored.
    rig.ingest(&format!(
        r#"{{"@type":"newsfeedRecommendations","@extra":"{}","recommendation_id":"333","items":[]}}"#,
        s1.0
    ));
    assert!(matches!(
        rig.driver.session.newsfeed.search,
        RecommendedSearch::Loading { request, .. } if request == s2
    ));
    rig.ingest(&format!(
        r#"{{"@type":"newsfeedRecommendations","@extra":"{}","recommendation_id":"444","items":[]}}"#,
        s2.0
    ));
    assert!(matches!(
        rig.driver.session.newsfeed.search,
        RecommendedSearch::Ready { ref query, .. } if query == "second"
    ));
    assert_eq!(
        rig.driver.search_recommended_newsfeed("   ", 20).unwrap(),
        None
    );
    assert_eq!(
        rig.driver.session.newsfeed.search,
        RecommendedSearch::Inactive
    );

    // Interest categories fetch + save (ok updates selection, error keeps old).
    let cat_req = rig
        .driver
        .fetch_newsfeed_interest_categories()
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"newsfeedInterestCategories","@extra":"{}","categories":[{{"@type":"newsfeedInterestCategory","id":1,"title":"Tech","emoji":"","custom_emoji_id":"0"}}],"selected_category_ids":[]}}"#,
        cat_req.0
    ));
    let save_ok = rig
        .driver
        .set_newsfeed_interest_categories(vec![1])
        .unwrap()
        .unwrap();
    assert!(matches!(
        rig.driver.session.newsfeed.interest_save,
        InterestSave::Saving { request, .. } if request == save_ok
    ));
    rig.ok(save_ok);
    assert_eq!(
        rig.driver.session.newsfeed.interest_save,
        InterestSave::Idle
    );
    assert_eq!(
        rig.driver
            .session
            .newsfeed
            .interests
            .data()
            .unwrap()
            .selected_category_ids,
        vec![1]
    );

    let save_err = rig
        .driver
        .set_newsfeed_interest_categories(vec![2])
        .unwrap()
        .unwrap();
    rig.error(save_err, "CATEGORY_INVALID");
    assert!(matches!(
        rig.driver.session.newsfeed.interest_save,
        InterestSave::Failed(_)
    ));
    // Old selection preserved on failure.
    assert_eq!(
        rig.driver
            .session
            .newsfeed
            .interests
            .data()
            .unwrap()
            .selected_category_ids,
        vec![1]
    );

    // setNewsfeedMessageInterest dedup + settle + sendNewsfeedEvent.
    let mi = rig
        .driver
        .set_newsfeed_message_interest(-1001, 100, true)
        .unwrap()
        .unwrap();
    assert!(
        rig.driver
            .session
            .newsfeed
            .message_interest_in_flight(-1001, 100)
    );
    assert_eq!(
        rig.driver
            .set_newsfeed_message_interest(-1001, 100, false)
            .unwrap(),
        None
    );
    rig.ok(mi);
    assert!(
        !rig.driver
            .session
            .newsfeed
            .message_interest_in_flight(-1001, 100)
    );

    let ev = rig
        .driver
        .send_newsfeed_event(&NewsfeedEvent {
            chat_id: -1001,
            message_id: 100,
            action: NewsfeedAction::OpenMessage,
            duration_ms: 0,
            source: Some(MessageSource::Newsfeed),
            recommendation: None,
        })
        .unwrap()
        .unwrap();
    assert_eq!(rig.last()["@type"], "sendNewsfeedEvent");
    rig.ok(ev);
}

#[test]
fn sponsored_messages_exhausted_rule_view_dedup_and_report() {
    let mut rig = Rig::new();
    rig.enable_newsfeed();

    // Fetch ads for chronological feed -> receives 1 ad.
    let req1 = rig
        .driver
        .fetch_newsfeed_sponsored_messages(false)
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{
            "@type":"newsfeedSponsoredMessages",
            "@extra":"{}",
            "messages":[{{
                "@type":"sponsoredMessage",
                "message_id":900,
                "is_recommended":false,
                "can_be_reported":true,
                "content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Ad","entities":[]}}}},
                "sponsor":{{"@type":"messageSponsor","url":"https://t.me/s","photo":null,"info":""}},
                "title":"Ad",
                "button_text":"Go",
                "accent_color_id":0,
                "background_custom_emoji_id":"0",
                "additional_info":""
            }}],
            "messages_before_first":2,
            "messages_between":5
        }}"#,
        req1.0
    ));
    assert_eq!(
        rig.driver
            .session
            .newsfeed
            .sponsored(false)
            .ads()
            .unwrap()
            .messages
            .len(),
        1
    );

    // View dedup + error rollback.
    let v1 = rig
        .driver
        .view_newsfeed_sponsored_message(900)
        .unwrap()
        .unwrap();
    assert_eq!(
        rig.driver.view_newsfeed_sponsored_message(900).unwrap(),
        None
    );
    rig.error(v1, "RETRY");
    // Error unmarks viewed_ads so next display retries.
    let v2 = rig
        .driver
        .view_newsfeed_sponsored_message(900)
        .unwrap()
        .unwrap();
    rig.ok(v2);

    // Click sponsored.
    let c1 = rig
        .driver
        .click_newsfeed_sponsored_message(900, false, false)
        .unwrap()
        .unwrap();
    assert_eq!(rig.last()["@type"], "clickNewsfeedSponsoredMessage");
    rig.ok(c1);

    // Report sponsored: Ok drops ad from feed.
    let r1 = rig
        .driver
        .report_newsfeed_sponsored_message(900, "")
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"reportSponsoredResultOk","@extra":"{}"}}"#,
        r1.0
    ));
    assert!(matches!(
        rig.driver.session.newsfeed.reports.get(&900),
        Some(Fetch::Ready(ReportSponsoredResult::Ok))
    ));
    assert!(
        rig.driver
            .session
            .newsfeed
            .sponsored(false)
            .ads()
            .unwrap()
            .messages
            .is_empty()
    );

    // Empty answer transitions to Exhausted; blocks further fetches until reopen().
    let req2 = rig
        .driver
        .fetch_newsfeed_sponsored_messages(false)
        .unwrap()
        .unwrap();
    rig.ingest(&format!(
        r#"{{"@type":"newsfeedSponsoredMessages","@extra":"{}","messages":[],"messages_before_first":0,"messages_between":0}}"#,
        req2.0
    ));
    assert_eq!(
        rig.driver.session.newsfeed.sponsored(false),
        &NewsfeedSponsored::Exhausted
    );
    assert_eq!(
        rig.driver.fetch_newsfeed_sponsored_messages(false).unwrap(),
        None
    );
    // Recommended feed ads are tracked independently.
    assert!(
        rig.driver
            .fetch_newsfeed_sponsored_messages(true)
            .unwrap()
            .is_some()
    );

    // Reopen resets Exhausted -> Idle and allows fetching again.
    rig.driver.session.newsfeed.reopen();
    assert!(
        rig.driver
            .fetch_newsfeed_sponsored_messages(false)
            .unwrap()
            .is_some()
    );
}

#[test]
fn toggle_chat_hidden_from_chat_lists_and_account_reset() {
    let mut rig = Rig::new();
    rig.enable_newsfeed();
    rig.ingest(
        r#"{"@type":"updateNewChat","chat":{"@type":"chat","id":-100555,"type":{"@type":"chatTypeSupergroup","supergroup_id":555,"is_channel":true},"title":"Chan"}}"#,
    );
    rig.ingest(
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":555,"is_channel":true,"is_hidden_from_chat_lists":false}}"#,
    );
    assert!(
        !rig.driver
            .session
            .chat_is_hidden_from_chat_lists(ChatId(-100555))
    );

    // Toggle to hidden: optimistic state is true while in flight.
    let req = rig
        .driver
        .toggle_chat_is_hidden_from_chat_lists(-100555, true)
        .unwrap()
        .unwrap();
    assert!(
        rig.driver
            .session
            .chat_is_hidden_from_chat_lists(ChatId(-100555))
    );
    // Duplicate in-flight toggle is ignored.
    assert_eq!(
        rig.driver
            .toggle_chat_is_hidden_from_chat_lists(-100555, false)
            .unwrap(),
        None
    );
    rig.ingest(&format!(
        r#"{{"@type":"chatJoinResultSuccess","@extra":"{}","chat_id":-100555}}"#,
        req.0
    ));
    assert_eq!(
        rig.driver.session.newsfeed.take_outcome(),
        Some(NewsfeedOutcome::HiddenToggled {
            chat_id: -100555,
            is_hidden: true,
            result: ChatJoinResult::Success {
                chat_id: ChatId(-100555),
            },
        })
    );
    // Supergroup update propagates the persisted value.
    rig.ingest(
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":555,"is_channel":true,"is_hidden_from_chat_lists":true}}"#,
    );
    assert!(
        rig.driver
            .session
            .chat_is_hidden_from_chat_lists(ChatId(-100555))
    );

    // Sign-out resets NewsfeedState cleanly.
    rig.ingest(
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateClosed"}}"#,
    );
    assert!(!rig.driver.session.newsfeed_available());
    assert!(rig.driver.session.newsfeed.feeds.is_empty());
}

#[test]
fn connect_driver_view_metrics_manual_clock_flush() {
    let mut rig = Rig::new();
    rig.driver.record_view_activity(1_000);
    let visible = vec![VisibleMessage {
        chat_id: ChatId(-1001),
        message_id: MessageId(77),
        height_to_viewport_ratio_per_mille: 400,
        seen_top_per_mille: 0,
        seen_bottom_per_mille: 1000,
        source: Some(MessageSource::Newsfeed),
        recommendation: Some(NewsfeedRecommendation {
            recommendation_id: 999,
            rank: 3,
        }),
    }];
    assert_eq!(
        rig.driver.update_visible_messages(1_000, &visible).unwrap(),
        0
    );
    // Hide at 1_600 -> 600ms viewed.
    assert_eq!(rig.driver.update_visible_messages(1_600, &[]).unwrap(), 0);
    // At 1_900 (300ms hidden): not yet > 300ms.
    assert!(!rig.driver.view_metrics_tick(1_900));
    // At 1_901 (> 300ms hidden): sends sendMessageViewMetrics.
    assert!(rig.driver.view_metrics_tick(1_901));
    let sent = rig.last();
    assert_eq!(sent["@type"], "sendMessageViewMetrics");
    assert_eq!(sent["chat_id"], -1001);
    assert_eq!(sent["message_id"], 77);
    assert_eq!(sent["time_in_view_ms"], 600);
    assert_eq!(sent["active_time_in_view_ms"], 600);
    assert_eq!(sent["height_to_viewport_ratio_per_mille"], 400);
    assert_eq!(sent["seen_range_ratio_per_mille"], 1000);
    assert_eq!(sent["source"]["@type"], "messageSourceNewsfeed");
    assert_eq!(sent["recommendation"]["recommendation_id"], "999");
    assert_eq!(sent["recommendation"]["rank"], 3);
}
