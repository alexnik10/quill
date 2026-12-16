//! Driver tests: conference calls (`parity:calls-conference`): joining an
//! invitation, a 1:1 call taken into a conference, following the other
//! side's upgrade, rejoining, and the engine's frame crypto and ssrc owners.
use super::*;
use crate::ids::RequestId;
use crate::state::ConferenceInput;

type Harness = (
    std::path::PathBuf,
    ConnectDriver<Arc<RecordingSender>>,
    Arc<RecordingSender>,
    MockEngine,
    Arc<dyn DiagnosticSink>,
    std::sync::atomic::AtomicU64,
);

fn conference_driver() -> Harness {
    let (dir, mut driver, recorder, sink, seq) = call_driver();
    let mock = MockEngine::new();
    let handle = mock.clone();
    driver.set_call_engine(Box::new(mock));
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    (dir, driver, recorder, handle, sink, seq)
}

fn feed(harness: &mut Harness, json: &str) {
    let (_, driver, _, _, sink, seq) = harness;
    ingest_call_json(driver, seq, sink, json);
}

fn answer(extra: &Value, group_call_id: i32) -> String {
    format!(
        r#"{{"@type":"groupCallInfo","group_call_id":{group_call_id},"join_payload":"answer-{group_call_id}","@extra":{extra}}}"#
    )
}

fn conference_update(id: i32, invite_link: &str, need_rejoin: bool) -> String {
    format!(
        r#"{{"@type":"updateGroupCall","group_call":{{"@type":"groupCall","id":{id},"unique_id":"9{id}","title":"","invite_link":"{invite_link}","paid_message_star_count":0,"scheduled_start_date":0,"enabled_start_notification":false,"is_active":true,"is_video_chat":false,"is_live_story":false,"is_rtmp_stream":false,"is_joined":true,"need_rejoin":{need_rejoin},"is_owned":true,"can_be_managed":false,"participant_count":2,"has_hidden_listeners":false,"loaded_all_participants":true,"message_sender_id":null,"recent_speakers":[],"is_my_video_enabled":false,"is_my_video_paused":false,"can_enable_video":true,"mute_new_participants":false,"can_toggle_mute_new_participants":false,"can_send_messages":true,"are_messages_allowed":true,"can_toggle_are_messages_allowed":false,"can_delete_messages":false,"record_duration":0,"is_video_recorded":false,"duration":0}}}}"#
    )
}

fn one_to_one(state: &str) -> String {
    format!(
        r#"{{"@type":"updateCall","call":{{"@type":"call","id":5,"unique_id":"105","user_id":41,"is_outgoing":true,"is_video":false,"state":{state}}}}}"#
    )
}

const READY_SUPPORTING_CONFERENCE: &str = r#"{"@type":"callStateReady","protocol":{"@type":"callProtocol","udp_p2p":true,"udp_reflector":true,"min_layer":65,"max_layer":92,"library_versions":["13.0.0"]},"servers":[],"config":"{}","encryption_key":"AQIDBA==","emojis":[],"allow_p2p":false,"is_group_call_supported":true,"custom_parameters":"{}"}"#;

fn sent_count(recorder: &RecordingSender, type_name: &str) -> usize {
    recorder
        .snapshot()
        .iter()
        .filter(|json| json.contains(&format!(r#""@type":"{type_name}""#)))
        .count()
}

fn bound_call(driver: &ConnectDriver<Arc<RecordingSender>>) -> Option<(i32, Option<i32>)> {
    driver
        .conference_crypto
        .as_ref()
        .map(|known| (known.key.engine_key(), known.crypto.group_call_id()))
}

#[test]
fn an_invitation_is_accepted_with_an_encrypted_instance_renamed_by_the_answer() {
    let mut harness = conference_driver();
    let request = harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("accept sends");
    let join = sent_request(&harness.2, "joinGroupCall");
    assert_eq!(join["input_group_call"]["@type"], "inputGroupCallMessage");
    assert_eq!(join["input_group_call"]["chat_id"], 3);
    assert_eq!(join["input_group_call"]["message_id"], 42);
    assert_eq!(
        join["join_parameters"]["payload"],
        "mock-conference-offer--1"
    );
    assert_eq!(
        harness.3.conferences().first().map(|(key, _)| *key),
        Some(-1),
        "the instance waits under the provisional key"
    );
    assert_eq!(bound_call(&harness.1), Some((-1, None)));
    // A second join while the first is in flight is refused.
    assert_eq!(
        harness.1.accept_group_call_invitation(3, 43),
        Err(ConnectSendError::InvalidRequest)
    );

    let extra = serde_json::to_string(&request.as_extra()).unwrap();
    let extra: Value = serde_json::from_str(&extra).unwrap();
    feed(&mut harness, &answer(&extra, 555));
    assert_eq!(harness.3.rekeys(), vec![(-1, 555)]);
    assert_eq!(bound_call(&harness.1), Some((555, Some(555))));
    let call = harness.1.session.calls.active_group_call.as_ref().unwrap();
    assert_eq!(call.id, 555);
    assert!(call.is_conference());
    assert_eq!(
        sent_request(&harness.2, "getGroupCall")["group_call_id"],
        555
    );
    assert!(
        harness
            .3
            .group_connects()
            .iter()
            .any(|(id, payload, _)| *id == 555 && payload == "answer-555"),
        "the pump connects with the join answer"
    );

    // Leaving drops the frames still in flight.
    let crypto = harness
        .1
        .conference_crypto
        .as_ref()
        .map(|known| known.crypto.clone())
        .unwrap();
    harness.1.leave_group_call().expect("leave sends");
    assert_eq!(crypto.group_call_id(), None);
    assert!(harness.1.conference_crypto.is_none());
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn a_refused_join_drops_the_instance() {
    let mut harness = conference_driver();
    let request = harness
        .1
        .join_conference_link("https://t.me/call/abc".into())
        .expect("join sends");
    assert_eq!(
        sent_request(&harness.2, "joinGroupCall")["input_group_call"]["link"],
        "https://t.me/call/abc"
    );
    let extra = serde_json::to_string(&request.as_extra()).unwrap();
    feed(
        &mut harness,
        &format!(
            r#"{{"@type":"error","code":400,"message":"GROUPCALL_INVALID","@extra":{extra}}}"#
        ),
    );
    assert!(harness.3.conferences().is_empty());
    assert!(harness.1.conference_crypto.is_none());
    assert!(harness.1.session.calls.active_group_call.is_none());
    assert!(harness.1.session.calls.group_call_error.is_some());
    let _ = std::fs::remove_dir_all(&harness.0);
}

/// r2-14, 02-061: the join's stage answers to its own request only: an
/// error of some other request leaves the join waiting.
#[test]
fn another_requests_error_leaves_the_join_waiting() {
    let mut harness = conference_driver();
    let request = harness
        .1
        .join_conference_link("https://t.me/call/abc".into())
        .expect("join sends");
    let other = serde_json::to_string(&crate::ids::RequestId(request.0 + 1000).as_extra()).unwrap();
    feed(
        &mut harness,
        &format!(
            r#"{{"@type":"error","code":400,"message":"GROUPCALL_INVALID","@extra":{other}}}"#
        ),
    );
    assert_eq!(
        bound_call(&harness.1),
        Some((-1, None)),
        "still under the provisional key"
    );
    assert!(harness.1.session.calls.pending_conference.is_some());
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn without_an_engine_or_during_a_call_nothing_is_joined() {
    let (dir, mut driver, recorder, sink, seq) = call_driver();
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
    );
    assert_eq!(
        driver.accept_group_call_invitation(3, 42),
        Err(ConnectSendError::CallsUnavailable)
    );
    assert_eq!(sent_count(&recorder, "joinGroupCall"), 0);
    let _ = std::fs::remove_dir_all(&dir);

    let mut harness = conference_driver();
    feed(
        &mut harness,
        &one_to_one(r#"{"@type":"callStatePending","is_created":true,"is_received":true}"#),
    );
    assert_eq!(
        harness.1.accept_group_call_invitation(3, 42),
        Err(ConnectSendError::InvalidRequest)
    );
    // "Add people" waits until the call is established.
    assert_eq!(
        harness.1.upgrade_call_to_conference(vec![42], false),
        Err(ConnectSendError::InvalidRequest)
    );
    assert_eq!(sent_count(&harness.2, "joinGroupCall"), 0);
    assert_eq!(sent_count(&harness.2, "createGroupCall"), 0);
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn add_people_takes_the_call_into_a_new_conference_and_ends_it_with_the_link() {
    let mut harness = conference_driver();
    feed(
        &mut harness,
        &one_to_one(r#"{"@type":"callStatePending","is_created":true,"is_received":true}"#),
    );
    feed(&mut harness, &one_to_one(READY_SUPPORTING_CONFERENCE));
    let request = harness
        .1
        .upgrade_call_to_conference(vec![41, 42], false)
        .expect("create sends");
    let create = sent_request(&harness.2, "createGroupCall");
    assert_eq!(
        create["join_parameters"]["payload"],
        "mock-conference-offer--1"
    );
    let extra = serde_json::to_string(&request.as_extra()).unwrap();
    let extra: Value = serde_json::from_str(&extra).unwrap();
    feed(&mut harness, &answer(&extra, 600));
    // The 1:1 call goes on until the conference has its link.
    assert_eq!(sent_count(&harness.2, "discardCall"), 0);
    assert!(harness.1.session.calls.active_call.is_some());

    feed(
        &mut harness,
        &conference_update(600, "https://t.me/call/xyz", false),
    );
    let discard = sent_request(&harness.2, "discardCall");
    assert_eq!(discard["call_id"], 5);
    assert_eq!(discard["invite_link"], "https://t.me/call/xyz");
    // The other side follows the link; only the others are invited.
    let invite = sent_request(&harness.2, "inviteGroupCallParticipant");
    assert_eq!(invite["group_call_id"], 600);
    assert_eq!(invite["user_id"], 42);
    assert_eq!(sent_count(&harness.2, "inviteGroupCallParticipant"), 1);
    // Later updates don't do it again.
    feed(
        &mut harness,
        &conference_update(600, "https://t.me/call/xyz", false),
    );
    assert_eq!(sent_count(&harness.2, "discardCall"), 1);

    // The 1:1 call ends with no end screen: the conference goes on.
    feed(
        &mut harness,
        &one_to_one(
            r#"{"@type":"callStateDiscarded","reason":{"@type":"callDiscardReasonHungUp"},"need_rating":true,"need_debug_information":false,"need_log":false}"#,
        ),
    );
    assert!(harness.1.session.calls.active_call.is_none());
    assert!(harness.1.session.calls.summary.is_none());
    assert_eq!(
        harness
            .1
            .session
            .calls
            .active_group_call
            .as_ref()
            .map(|call| call.id),
        Some(600)
    );
    let _ = std::fs::remove_dir_all(&harness.0);
}

/// A 1:1 call upgraded to the conference 600, with its handover waiting on
/// the `getGroupCall` the driver sent; returns that request's `@extra`.
fn handover_waiting(harness: &mut Harness) -> Value {
    feed(
        harness,
        &one_to_one(r#"{"@type":"callStatePending","is_created":true,"is_received":true}"#),
    );
    feed(harness, &one_to_one(READY_SUPPORTING_CONFERENCE));
    let request = harness
        .1
        .upgrade_call_to_conference(vec![41, 42], false)
        .expect("create sends");
    let extra = serde_json::to_string(&request.as_extra()).unwrap();
    let extra: Value = serde_json::from_str(&extra).unwrap();
    feed(harness, &answer(&extra, 600));
    let call = harness.1.session.calls.active_group_call.as_ref().unwrap();
    assert!(call.conference.as_ref().unwrap().upgrade().is_some());
    sent_request(&harness.2, "getGroupCall")["@extra"].clone()
}

fn assert_handover_left(harness: &Harness) {
    let discard = sent_request(&harness.2, "discardCall");
    assert_eq!(discard["call_id"], 5);
    assert_eq!(discard["invite_link"], "");
    assert_eq!(sent_count(&harness.2, "inviteGroupCallParticipant"), 0);
    let call = harness.1.session.calls.active_group_call.as_ref().unwrap();
    let conference = call.conference.as_ref().unwrap();
    assert!(conference.upgrade().is_none() && conference.failed_upgrade().is_none());
    let results = harness.1.session.calls.invite_results().unwrap();
    assert_eq!(
        results.failed,
        vec![42],
        "the other side of the call is not invited"
    );
}

#[test]
fn a_handover_leaves_when_its_own_group_call_fetch_is_refused() {
    let mut harness = conference_driver();
    let fetch = handover_waiting(&mut harness);
    // Another request's refusal and a UI mark change nothing.
    harness.1.session.calls.note_group_call_fetch_failed(600);
    feed(
        &mut harness,
        r#"{"@type":"error","@extra":999,"code":400,"message":"NOPE"}"#,
    );
    assert!(
        harness
            .1
            .session
            .calls
            .active_group_call
            .as_ref()
            .and_then(|call| call.conference.as_ref())
            .is_some_and(|conference| conference.upgrade().is_some())
    );
    feed(
        &mut harness,
        &format!(
            r#"{{"@type":"error","@extra":{fetch},"code":400,"message":"GROUPCALL_INVALID"}}"#
        ),
    );
    assert_handover_left(&harness);
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn a_handover_leaves_when_its_group_call_answers_with_no_link() {
    let mut harness = conference_driver();
    let fetch = handover_waiting(&mut harness);
    let mut answered: Value = serde_json::from_str(&conference_update(600, "", false)).unwrap();
    let mut group_call = answered["group_call"].take();
    group_call["@extra"] = fetch;
    feed(&mut harness, &group_call.to_string());
    assert_handover_left(&harness);
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn a_handover_waits_while_an_update_brings_no_link() {
    let mut harness = conference_driver();
    let _fetch = handover_waiting(&mut harness);
    feed(&mut harness, &conference_update(600, "", false));
    let call = harness.1.session.calls.active_group_call.as_ref().unwrap();
    assert!(call.conference.as_ref().unwrap().upgrade().is_some());
    assert_eq!(sent_count(&harness.2, "discardCall"), 0);
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn the_other_side_of_an_upgraded_call_joins_by_its_link() {
    let mut harness = conference_driver();
    feed(
        &mut harness,
        &one_to_one(r#"{"@type":"callStatePending","is_created":true,"is_received":true}"#),
    );
    feed(
        &mut harness,
        &one_to_one(
            r#"{"@type":"callStateDiscarded","reason":{"@type":"callDiscardReasonUpgradeToGroupCall","invite_link":"https://t.me/call/xyz"},"need_rating":false,"need_debug_information":false,"need_log":false}"#,
        ),
    );
    assert!(harness.1.session.calls.summary.is_none());
    let join = sent_request(&harness.2, "joinGroupCall");
    assert_eq!(join["input_group_call"]["@type"], "inputGroupCallLink");
    assert_eq!(join["input_group_call"]["link"], "https://t.me/call/xyz");
    assert!(harness.1.session.calls.pending_conference.is_some());

    // The link's join fails: the 1:1 call ends as failed, on its end
    // screen (tdesktop `finishByMigration`).
    let extra = join["@extra"].clone();
    feed(
        &mut harness,
        &format!(
            r#"{{"@type":"error","code":400,"message":"GROUPCALL_INVALID","@extra":{extra}}}"#
        ),
    );
    let summary = harness
        .1
        .session
        .calls
        .summary
        .as_ref()
        .expect("end screen");
    assert_eq!(summary.call_id, 5);
    assert_eq!(summary.end_line, crate::state::CONFERENCE_FOLLOW_FAILED);
    assert!(harness.1.session.calls.pending_conference.is_none());
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn a_dead_conference_gives_way_to_a_new_join() {
    let mut harness = conference_driver();
    let request = harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("accept sends");
    let extra = serde_json::to_string(&request.as_extra()).unwrap();
    let extra: Value = serde_json::from_str(&extra).unwrap();
    feed(&mut harness, &answer(&extra, 555));
    // A live conference refuses another join.
    assert_eq!(
        harness
            .1
            .join_conference_link("https://t.me/call/new".into()),
        Err(ConnectSendError::InvalidRequest)
    );
    // A failed screen share leaves it working: still refused.
    harness
        .1
        .session
        .calls
        .active_group_call
        .as_mut()
        .unwrap()
        .transport
        .fail("screen share failed");
    assert_eq!(
        harness
            .1
            .join_conference_link("https://t.me/call/new".into()),
        Err(ConnectSendError::InvalidRequest)
    );
    // Its rejoins are spent: the new link replaces it, and it is left.
    let call = harness.1.session.calls.active_group_call.as_mut().unwrap();
    call.is_joined = true;
    call.rejoin = crate::state::GroupCallRejoin::GaveUp;
    harness
        .1
        .join_conference_link("https://t.me/call/new".into())
        .expect("join sends");
    let join = sent_request(&harness.2, "joinGroupCall");
    assert_eq!(join["input_group_call"]["link"], "https://t.me/call/new");
    assert!(harness.1.session.calls.active_group_call.is_none());
    assert!(harness.3.group_leaves().contains(&555));
    assert_eq!(sent_count(&harness.2, "leaveGroupCall"), 1);
    assert_eq!(bound_call(&harness.1), Some((-1, None)));
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn rejoining_a_dead_conference_survives_the_old_leaves_ok() {
    let mut harness = conference_driver();
    let request = harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("accept sends");
    let extra: Value =
        serde_json::from_str(&serde_json::to_string(&request.as_extra()).unwrap()).unwrap();
    feed(&mut harness, &answer(&extra, 555));
    let call = harness.1.session.calls.active_group_call.as_mut().unwrap();
    call.is_joined = true;
    call.rejoin = crate::state::GroupCallRejoin::GaveUp;
    // The same conference again, by its link.
    harness
        .1
        .join_conference_link("https://t.me/call/same".into())
        .expect("join sends");
    let leave = sent_request(&harness.2, "leaveGroupCall");
    let join = sent_request(&harness.2, "joinGroupCall");
    feed(&mut harness, &answer(&join["@extra"], 555));
    feed(
        &mut harness,
        &format!(r#"{{"@type":"ok","@extra":{}}}"#, leave["@extra"]),
    );
    let tracked = harness.1.session.calls.active_group_call.as_ref();
    assert_eq!(tracked.map(|call| call.id), Some(555));
    assert_eq!(bound_call(&harness.1).map(|(id, _)| id), Some(555));
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn a_dropped_conference_rejoins_by_its_link_under_its_id() {
    let mut harness = conference_driver();
    let request = harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("accept sends");
    let extra = serde_json::to_string(&request.as_extra()).unwrap();
    let extra: Value = serde_json::from_str(&extra).unwrap();
    feed(&mut harness, &answer(&extra, 555));
    feed(
        &mut harness,
        &conference_update(555, "https://t.me/call/abc", true),
    );
    let call = harness.1.session.calls.active_group_call.as_ref().unwrap();
    assert_eq!(
        call.conference_input(),
        Some(ConferenceInput::Link("https://t.me/call/abc".into()))
    );
    let rejoin = sent_request(&harness.2, "joinGroupCall");
    assert_eq!(rejoin["input_group_call"]["@type"], "inputGroupCallLink");
    assert_eq!(rejoin["input_group_call"]["link"], "https://t.me/call/abc");
    assert_eq!(
        rejoin["join_parameters"]["payload"],
        "mock-conference-offer-555"
    );
    assert_eq!(sent_count(&harness.2, "joinVideoChat"), 0);
    // The same crypto, still bound to the call.
    assert_eq!(bound_call(&harness.1), Some((555, Some(555))));
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn the_engine_learns_who_sends_each_audio_source() {
    let mut harness = conference_driver();
    let request = harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("accept sends");
    let extra = serde_json::to_string(&request.as_extra()).unwrap();
    let extra: Value = serde_json::from_str(&extra).unwrap();
    feed(&mut harness, &answer(&extra, 555));
    feed(
        &mut harness,
        r#"{"@type":"updateGroupCallParticipant","group_call_id":555,"participant":{"@type":"groupCallParticipant","participant_id":{"@type":"messageSenderUser","user_id":41},"audio_source_id":1234,"screen_sharing_audio_source_id":0,"video_info":null,"screen_sharing_video_info":null,"bio":"","is_current_user":false,"is_speaking":false,"is_hand_raised":false,"can_be_muted_for_all_users":false,"can_be_unmuted_for_all_users":false,"can_be_muted_for_current_user":false,"can_be_unmuted_for_current_user":false,"is_muted_for_all_users":false,"is_muted_for_current_user":false,"can_unmute_self":false,"volume_level":10000,"order":"a1"}}"#,
    );
    let owners = harness.3.ssrc_owners();
    let (id, last) = owners.last().expect("owners set");
    assert_eq!(*id, 555);
    assert_eq!(last.owner(1234), Some(41));
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn an_invitation_during_a_call_is_declined() {
    let invitation = |id: i64| {
        format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":41,"sender_id":{{"@type":"messageSenderUser","user_id":41}},"is_outgoing":false,"date":{},"content":{{"@type":"messageGroupCall","unique_id":"77","is_active":false,"was_missed":false,"is_video":false,"duration":0,"other_participant_ids":[]}}}}}}"#,
            crate::local_time::now_unix()
        )
    };
    let mut harness = conference_driver();
    feed(
        &mut harness,
        &one_to_one(r#"{"@type":"callStatePending","is_created":true,"is_received":true}"#),
    );
    feed(&mut harness, &invitation(91));
    let decline = sent_request(&harness.2, "declineGroupCallInvitation");
    assert_eq!(decline["chat_id"], 41);
    assert_eq!(decline["message_id"], 91);
    assert_eq!(harness.1.session.calls.conference_invite, None);
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn an_invitation_older_than_the_ring_timeout_is_declined() {
    let date = crate::local_time::now_unix() - crate::state::CONFERENCE_INVITE_RING_SECS - 1;
    let mut harness = conference_driver();
    feed(
        &mut harness,
        &format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":92,"chat_id":41,"sender_id":{{"@type":"messageSenderUser","user_id":41}},"is_outgoing":false,"date":{date},"content":{{"@type":"messageGroupCall","unique_id":"77","is_active":false,"was_missed":false,"is_video":false,"duration":0,"other_participant_ids":[]}}}}}}"#
        ),
    );
    let decline = sent_request(&harness.2, "declineGroupCallInvitation");
    assert_eq!(decline["message_id"], 92);
    assert_eq!(harness.1.session.calls.conference_invite, None);
    let _ = std::fs::remove_dir_all(&harness.0);
}

fn user_json(id: i64, first: &str, last: &str) -> String {
    format!(
        r#"{{"@type":"updateUser","user":{{"@type":"user","id":{id},"first_name":"{first}","last_name":"{last}","usernames":null,"phone_number":"","status":{{"@type":"userStatusRecently"}},"profile_photo":null,"is_contact":false,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_scam":false,"is_fake":false,"type":{{"@type":"userTypeRegular"}}}}}}"#
    )
}

fn private_chat_json(id: i64, title: &str) -> String {
    format!(
        r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"{title}","type":{{"@type":"chatTypePrivate","user_id":{id}}},"unread_count":0}}}}"#
    )
}

fn chats_answer(request: &Value, ids: &[i64]) -> String {
    let extra = request["@extra"].as_str().unwrap_or_default();
    format!(
        r#"{{"@type":"chats","@extra":"{extra}","total_count":{},"chat_ids":{ids:?}}}"#,
        ids.len()
    )
}

#[test]
fn add_people_searches_the_server_and_lists_people_outside_your_contacts() {
    let mut harness = conference_driver();
    feed(&mut harness, &user_json(41, "Noa", "Peretz"));
    feed(&mut harness, &user_json(50, "Dana", "Levi"));
    harness.1.session.users_state.contacts = crate::state::fetch::Fetch::Ready(vec![41, 50]);
    harness.1.search_add_people("  da ").expect("search sends");
    let mine = sent_request(&harness.2, "searchChatsOnServer");
    let public = sent_request(&harness.2, "searchPublicChats");
    assert_eq!(mine["query"], "da");
    assert_eq!(mine["limit"], 5);
    assert_eq!(public["query"], "da");
    // The same query again sends nothing.
    harness.1.search_add_people("da").expect("unchanged");
    assert_eq!(sent_count(&harness.2, "searchPublicChats"), 1);
    feed(&mut harness, &user_json(60, "Daria", "Shalev"));
    feed(&mut harness, &private_chat_json(60, "Daria Shalev"));
    feed(&mut harness, &private_chat_json(50, "Dana Levi"));
    feed(&mut harness, &chats_answer(&mine, &[50]));
    feed(&mut harness, &chats_answer(&public, &[60]));
    let view = harness.1.session.add_people_view(41, &[], &[], "da");
    let ids = |rows: &[crate::state::AddPeopleRow]| -> Vec<i64> {
        rows.iter().map(|row| row.user_id).collect()
    };
    assert_eq!(ids(&view.rows), [50]);
    assert_eq!(ids(&view.global), [60]);
    // A newer query's answers replace them; an older answer is dropped.
    harness.1.search_add_people("dar").expect("search sends");
    feed(&mut harness, &chats_answer(&public, &[50]));
    let view = harness.1.session.add_people_view(41, &[], &[], "dar");
    assert!(view.global.is_empty());
    // A failed search ends it: nobody found.
    let public = sent_request(&harness.2, "searchPublicChats");
    let mine = sent_request(&harness.2, "searchChatsOnServer");
    for request in [&mine, &public] {
        let extra = request["@extra"].as_str().unwrap_or_default();
        feed(
            &mut harness,
            &format!(
                r#"{{"@type":"error","@extra":"{extra}","code":400,"message":"QUERY_TOO_SHORT"}}"#
            ),
        );
    }
    let view = harness.1.session.add_people_view(41, &[], &[], "dar");
    assert_eq!(view.empty, Some(crate::state::AddPeopleEmpty::NoResults));
    // Clearing the field forgets the search.
    harness.1.search_add_people("").expect("cleared");
    assert!(harness.1.session.calls.add_people_search.query().is_empty());
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn add_people_invitations_end_in_one_toast() {
    let mut harness = conference_driver();
    feed(
        &mut harness,
        &one_to_one(r#"{"@type":"callStatePending","is_created":true,"is_received":true}"#),
    );
    feed(&mut harness, &one_to_one(READY_SUPPORTING_CONFERENCE));
    let request = harness
        .1
        .upgrade_call_to_conference(vec![42, 43], false)
        .expect("create sends");
    let extra: Value = serde_json::to_value(request.as_extra()).unwrap();
    feed(&mut harness, &answer(&extra, 600));
    feed(
        &mut harness,
        &conference_update(600, "https://t.me/call/xyz", false),
    );
    let invites: Vec<Value> = harness
        .2
        .snapshot()
        .iter()
        .map(|json| serde_json::from_str::<Value>(json).unwrap())
        .filter(|value| value["@type"] == "inviteGroupCallParticipant")
        .collect();
    assert_eq!(invites.len(), 2);
    let extra_of = |at: usize| {
        invites
            .get(at)
            .and_then(|value| value["@extra"].as_str())
            .unwrap_or_default()
            .to_string()
    };
    feed(
        &mut harness,
        &format!(
            r#"{{"@type":"inviteGroupCallParticipantResultSuccess","chat_id":42,"message_id":7,"@extra":"{}"}}"#,
            extra_of(0)
        ),
    );
    let results = harness
        .1
        .session
        .calls
        .invite_results()
        .cloned()
        .expect("results");
    assert!(!results.is_done());
    feed(
        &mut harness,
        &format!(
            r#"{{"@type":"inviteGroupCallParticipantResultUserPrivacyRestricted","@extra":"{}"}}"#,
            extra_of(1)
        ),
    );
    let results = harness
        .1
        .session
        .calls
        .invite_results()
        .cloned()
        .expect("results");
    assert!(results.is_done());
    assert_eq!(results.invited, [42]);
    assert_eq!(results.privacy_restricted, [43]);
    // The toast tells instead of the voice chat error line.
    assert_eq!(harness.1.session.calls.group_call_error, None);
    let _ = std::fs::remove_dir_all(&harness.0);
}

fn invited_into(harness: &mut Harness, group_call_id: i32) {
    let mut results = crate::state::ConferenceInviteResults::default();
    results.invited.push(42);
    let call = harness.1.session.calls.group_call_mut(group_call_id);
    call.expect("the conference is tracked").invite_results = Some(results.for_call(group_call_id));
}

/// Join the conference call 600 by its link: the call is tracked.
fn join_conference_600(harness: &mut Harness) {
    let request = harness
        .1
        .join_conference_link("https://t.me/call/xyz".into())
        .expect("join sends");
    let extra: Value = serde_json::to_value(request.as_extra()).unwrap();
    feed(harness, &answer(&extra, 600));
    feed(
        harness,
        &conference_update(600, "https://t.me/call/xyz", false),
    );
}

#[test]
fn the_invite_toast_goes_with_its_conference_and_the_account() {
    let mut harness = conference_driver();
    join_conference_600(&mut harness);
    // Leaving drops it.
    invited_into(&mut harness, 600);
    harness.1.leave_group_call().expect("leave sends");
    assert_eq!(harness.1.session.calls.invite_results(), None);
    // The server ending the call drops it.
    invited_into(&mut harness, 600);
    // (TDLib has confirmed the leave by now.)
    if let Some(call) = harness.1.session.calls.group_call_mut(600) {
        call.rejoin.leave_over();
    }
    feed(
        &mut harness,
        &conference_update(600, "https://t.me/call/xyz", false)
            .replace(r#""is_active":true"#, r#""is_active":false"#),
    );
    assert!(harness.1.session.calls.active_group_call.is_none());
    assert_eq!(harness.1.session.calls.invite_results(), None);
    // Dropping the call locally drops it.
    join_conference_600(&mut harness);
    invited_into(&mut harness, 600);
    harness.1.drop_group_call_locally();
    assert_eq!(harness.1.session.calls.invite_results(), None);
    // Logging out drops it, and the box's search.
    join_conference_600(&mut harness);
    invited_into(&mut harness, 600);
    harness
        .1
        .session
        .calls
        .add_people_search
        .begin("da", RequestId(1), RequestId(2));
    feed(
        &mut harness,
        r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateLoggingOut"}}"#,
    );
    assert_eq!(harness.1.session.calls.invite_results(), None);
    assert!(harness.1.session.calls.add_people_search.query().is_empty());
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn ending_the_search_works_offline_and_ends_with_the_call() {
    // No authorization yet: a query can't go out, but clearing works.
    let (dir, mut driver, _recorder, sink, seq) = call_driver();
    driver
        .session
        .calls
        .add_people_search
        .begin("da", RequestId(1), RequestId(2));
    assert_eq!(
        driver.search_add_people("dan"),
        Err(ConnectSendError::InvalidRequest)
    );
    assert_eq!(driver.search_add_people(""), Ok(()));
    assert!(driver.session.calls.add_people_search.query().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    drop((sink, seq));

    // The 1:1 call ending forgets the box's search.
    let mut harness = conference_driver();
    feed(&mut harness, &one_to_one(READY_SUPPORTING_CONFERENCE));
    harness.1.search_add_people("da").expect("search sends");
    feed(
        &mut harness,
        &one_to_one(
            r#"{"@type":"callStateDiscarded","reason":{"@type":"callDiscardReasonHungUp"},"need_rating":false,"need_debug_information":false,"need_log":false}"#,
        ),
    );
    assert!(harness.1.session.calls.active_call.is_none());
    assert!(harness.1.session.calls.add_people_search.query().is_empty());
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn an_invitation_stays_until_its_join_goes_out_and_a_failed_payload_clears_the_join() {
    let mut harness = conference_driver();
    harness.3.hold_group_offers();
    harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("the press is taken");
    assert!(harness.1.session.calls.pending_conference.is_some());
    assert_eq!(sent_count(&harness.2, "joinGroupCall"), 0);
    assert!(
        harness.1.accept_group_call_invitation(3, 42).is_err(),
        "one conference join at a time"
    );
    harness.3.release_group_offers();
    harness.1.pump_call_media(crate::clock::Instant::now());
    assert_eq!(sent_count(&harness.2, "joinGroupCall"), 1);
    let _ = std::fs::remove_dir_all(&harness.0);
}

#[test]
fn a_conference_whose_payload_failed_sends_nothing_and_can_be_tried_again() {
    let mut harness = conference_driver();
    harness.3.fail_group_offer();
    harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("the press is taken");
    assert_eq!(sent_count(&harness.2, "joinGroupCall"), 0);
    assert!(harness.1.session.calls.pending_conference.is_none());
    assert!(harness.1.session.calls.group_call_error.is_some());
    assert_eq!(bound_call(&harness.1), None);
    harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("try again");
    assert_eq!(sent_count(&harness.2, "joinGroupCall"), 1);
    let _ = std::fs::remove_dir_all(&harness.0);
}

/// An offer that fails before the join is answered ends the whole join: the
/// session's pending join, the crypto, the offer and the engine instance.
#[test]
fn a_failed_offer_ends_the_whole_join_in_one_step() {
    let mut harness = conference_driver();
    harness
        .1
        .accept_group_call_invitation(3, 42)
        .expect("accept sends");
    assert!(harness.1.session.calls.pending_conference.is_some());
    harness.1.abandon_conference_join();
    assert!(harness.1.session.calls.pending_conference.is_none());
    assert!(harness.1.conference_crypto.is_none());
    assert!(harness.3.conferences().is_empty(), "the instance is gone");
    let _ = std::fs::remove_dir_all(&harness.0);
}
