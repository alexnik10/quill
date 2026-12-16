//! Driver tests: the join payload arrives after the press, as tgcalls makes
//! it off the UI thread. Each site sends once it lands, and a press, a leave
//! or a failure during the wait leaves no half-open call.
use super::*;
use crate::clock::Instant;

fn sent_count(recorder: &RecordingSender, type_name: &str) -> usize {
    recorder
        .snapshot()
        .iter()
        .filter(|json| json.contains(&format!(r#""@type":"{type_name}""#)))
        .count()
}

fn land(driver: &mut ConnectDriver<Arc<RecordingSender>>, handle: &MockEngine) -> bool {
    handle.release_group_offers();
    driver.pump_call_media(Instant::now())
}

fn tracked(driver: &ConnectDriver<Arc<RecordingSender>>) -> &crate::state::ActiveGroupCall {
    driver
        .session
        .calls
        .active_group_call
        .as_ref()
        .expect("tracked call")
}

fn sharable(handle: &MockEngine, driver: &mut ConnectDriver<Arc<RecordingSender>>) {
    handle.set_devices(vec![MediaDevice {
        id: "screen-0".into(),
        name: "Test screen".into(),
        kind: MediaDeviceKind::Screen,
    }]);
    driver.refresh_call_devices();
    driver
        .session
        .calls
        .active_group_call
        .as_mut()
        .expect("tracked call")
        .is_joined = true;
}

#[test]
fn a_join_goes_out_when_its_payload_lands_with_the_mute_of_that_moment() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    driver.session.set_group_call_self_muted(false);
    handle.hold_group_offers();
    let extra = driver
        .join_video_chat_with(555, false)
        .expect("join tracked call");
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 0);
    assert!(!driver.pump_call_media(Instant::now()));

    let muted = !tracked(&driver).is_muted_self;
    driver
        .set_group_call_self_mute(muted)
        .expect("a press during the wait is kept for the join");

    assert!(land(&mut driver, &handle), "the UI redraws");
    let join = sent_request(&recorder, "joinVideoChat");
    assert_eq!(join["join_parameters"]["payload"], "mock-group-offer-555");
    assert_eq!(join["join_parameters"]["is_muted"], muted);
    assert_eq!(join["@extra"], extra.as_extra());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_second_press_during_the_wait_is_the_same_join() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    handle.hold_group_offers();
    let first = driver.join_video_chat(555).expect("join tracked call");
    let second = driver.join_video_chat(555).expect("the same join");
    assert_eq!(first, second);
    land(&mut driver, &handle);
    assert_eq!(handle.group_offers().len(), 1);
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn leaving_during_the_wait_sends_no_join_and_leaves_no_instance() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    handle.hold_group_offers();
    let extra = driver.join_video_chat(555).expect("join tracked call");
    driver.drop_group_call_locally();
    assert!(driver.session.requests.get(extra).is_none());
    assert!(!land(&mut driver, &handle));
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 0);
    assert!(handle.group_leaves().contains(&555));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_call_answered_during_the_wait_stops_the_join() {
    let (dir, mut driver, recorder, handle, sink, seq) = ready_group_call_driver();
    handle.hold_group_offers();
    driver.join_video_chat(555).expect("join tracked call");
    let call = r#"{"@type":"updateCall","call":{"@type":"call","id":77,"unique_id":"99","user_id":41,"is_outgoing":false,"is_video":false,"state":{"@type":"callStatePending","is_created":true,"is_received":false}}}"#;
    driver
        .ingest(copy_and_parse(call, &seq, &sink).unwrap())
        .unwrap();
    assert!(driver.session.calls.active_call.is_some());
    land(&mut driver, &handle);
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 0);
    assert!(handle.group_leaves().contains(&555));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_offer_that_lands_after_the_call_ended_ends_its_instance() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    handle.hold_group_offers();
    let extra = driver.join_video_chat(555).expect("join tracked call");
    driver.session.leave_group_call_local();
    land(&mut driver, &handle);
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 0);
    assert!(driver.session.requests.get(extra).is_none());
    assert!(handle.group_leaves().contains(&555));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_payload_sends_no_join_and_the_button_starts_over() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    handle.fail_group_offer();
    let extra = driver.join_video_chat(555).expect("the press is taken");
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 0);
    assert!(driver.session.requests.get(extra).is_none());
    assert!(tracked(&driver).transport.error().is_some());
    assert!(handle.group_leaves().contains(&555));

    driver.join_video_chat(555).expect("join again");
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn join_video_chat_defaults_to_muted() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    assert!(tracked(&driver).is_muted_self);
    handle.hold_group_offers();
    driver.join_video_chat(555).expect("join starts");
    assert!(land(&mut driver, &handle));
    let join = sent_request(&recorder, "joinVideoChat");
    assert_eq!(join["join_parameters"]["is_muted"], true);
    assert!(tracked(&driver).is_muted_self);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Push-to-talk joins muted: the join carries it, the tracked mark follows
/// once it goes out, and a join whose offer failed leaves the call unmuted
/// for the next Join (sweep 17-005).
#[test]
fn a_muted_join_marks_the_call_only_once_it_goes_out() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    driver.session.set_group_call_self_muted(false);
    assert!(!tracked(&driver).is_muted_self);
    handle.fail_group_offer();
    driver
        .join_video_chat_with(555, true)
        .expect("the press is taken");
    assert!(
        !tracked(&driver).is_muted_self,
        "a join that never left marked nothing"
    );

    handle.hold_group_offers();
    driver.join_video_chat_with(555, true).expect("join again");
    assert!(!tracked(&driver).is_muted_self, "not sent yet");
    assert!(land(&mut driver, &handle));
    let join = sent_request(&recorder, "joinVideoChat");
    assert_eq!(join["join_parameters"]["is_muted"], true);
    assert!(tracked(&driver).is_muted_self, "the join went out muted");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_rejoin_waits_without_touching_the_missing_instance() {
    let (dir, mut driver, recorder, handle, sink, seq) = ready_group_call_driver();
    let extra = driver.join_video_chat(555).expect("join tracked call");
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        &format!(r#"{{"@type":"text","text":"a","@extra":{}}}"#, extra.0),
    );
    let syncs = handle.group_video_syncs().len();
    driver
        .session
        .calls
        .active_group_call
        .as_mut()
        .expect("tracked call")
        .rejoin = crate::state::GroupCallRejoin::Wanted { attempts: 0 };
    handle.hold_group_offers();

    driver.rejoin_group_call(true).expect("rejoin starts");
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 1);
    driver.maybe_auto_rejoin_group_call().expect("a no-op");
    ingest_call_json(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateConnectionState","state":{"@type":"connectionStateReady"}}"#,
    );
    assert_eq!(handle.group_video_syncs().len(), syncs);
    assert_eq!(tracked(&driver).transport.error(), None);
    assert!(matches!(
        tracked(&driver).rejoin,
        crate::state::GroupCallRejoin::InFlight { attempt: 1, .. }
    ));
    assert!(
        tracked(&driver).reconnecting(),
        "the banner stays while the offer is built"
    );

    land(&mut driver, &handle);
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 2);
    assert!(matches!(
        tracked(&driver).rejoin,
        crate::state::GroupCallRejoin::InFlight { attempt: 1, .. }
    ));
    assert!(
        tracked(&driver).reconnecting(),
        "and while the join is sent"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_rejoin_counts_and_is_tried_again() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    driver
        .session
        .calls
        .active_group_call
        .as_mut()
        .expect("tracked call")
        .rejoin = crate::state::GroupCallRejoin::Wanted { attempts: 0 };
    handle.fail_group_offer();
    driver.rejoin_group_call(true).expect("the press is taken");
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 0);
    let call = tracked(&driver);
    assert!(call.reconnecting());
    assert_eq!(
        call.rejoin,
        crate::state::GroupCallRejoin::Wanted { attempts: 1 }
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stopping_a_share_during_the_wait_sends_neither_start_nor_end() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    sharable(&handle, &mut driver);
    handle.hold_group_offers();
    let start = driver
        .toggle_group_call_screen_share()
        .expect("start sharing");
    assert!(tracked(&driver).screen_share.is_starting());
    driver
        .toggle_group_call_screen_share()
        .expect("changed my mind");
    assert!(!tracked(&driver).screen_share.is_starting());
    assert!(driver.session.requests.get(start).is_none());
    land(&mut driver, &handle);
    assert_eq!(sent_count(&recorder, "startGroupCallScreenSharing"), 0);
    assert_eq!(sent_count(&recorder, "endGroupCallScreenSharing"), 0);
    assert!(!handle.presentation_active(555));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unwanted_rejoin_offer_is_not_left_in_flight() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    driver
        .session
        .calls
        .active_group_call
        .as_mut()
        .expect("tracked call")
        .rejoin = crate::state::GroupCallRejoin::Wanted { attempts: 0 };
    handle.hold_group_offers();
    driver.rejoin_group_call(true).expect("rejoin starts");
    assert!(matches!(
        tracked(&driver).rejoin,
        crate::state::GroupCallRejoin::InFlight { .. }
    ));
    driver
        .session
        .calls
        .group_call_mut(555)
        .expect("tracked call")
        .rejoin
        .leave();
    land(&mut driver, &handle);
    assert_eq!(sent_count(&recorder, "joinVideoChat"), 0);
    assert_eq!(
        tracked(&driver).rejoin,
        crate::state::GroupCallRejoin::Left,
        "leaving ends the rejoin"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unwanted_share_offer_clears_the_pending_share() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    sharable(&handle, &mut driver);
    handle.hold_group_offers();
    driver
        .toggle_group_call_screen_share()
        .expect("start sharing");
    assert!(tracked(&driver).screen_share.is_starting());
    // The call stopped being joined while the payload was made.
    driver
        .session
        .calls
        .active_group_call
        .as_mut()
        .expect("tracked call")
        .is_joined = false;
    land(&mut driver, &handle);
    assert_eq!(sent_count(&recorder, "startGroupCallScreenSharing"), 0);
    assert!(!tracked(&driver).screen_share.is_starting());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_share_payload_clears_the_pending_share() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    sharable(&handle, &mut driver);
    handle.fail_group_offer();
    driver
        .toggle_group_call_screen_share()
        .expect("the press is taken");
    assert_eq!(sent_count(&recorder, "startGroupCallScreenSharing"), 0);
    let call = tracked(&driver);
    assert!(!call.screen_share.is_starting());
    assert!(call.screen_share.error().is_some());
    assert_eq!(call.transport.error(), None, "the call itself still works");
    assert!(!handle.presentation_active(555));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Joining again starts clean: an error left from the last time in the
/// call (a failed mute, say) is not this join's failure.
#[test]
fn a_new_join_drops_the_last_transport_error() {
    let (dir, mut driver, _recorder, handle, _sink, _seq) = ready_group_call_driver();
    sharable(&handle, &mut driver);
    handle.fail_group_offer();
    driver
        .toggle_group_call_screen_share()
        .expect("the press is taken");
    if let Some(call) = driver.session.calls.active_group_call.as_mut() {
        call.is_joined = false;
        call.transport.fail("set_muted failed");
    }
    driver.join_video_chat(555).expect("join again");
    let call = tracked(&driver);
    assert_eq!(call.transport.error(), None);
    assert!(
        call.screen_share.error().is_some(),
        "the last share's failure is its own, not the join's"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A voice chat opened from a link before its chat loaded: the join still
/// gets its instance and carries the real payload, not an empty one that
/// would show you in a call you can't hear.
#[test]
fn a_voice_chat_in_no_known_chat_joins_with_an_instance_and_its_payload() {
    let (dir, mut driver, recorder, handle, _sink, _seq) = ready_group_call_driver();
    let video_chat = driver
        .session
        .chats
        .get_mut(&51)
        .and_then(|chat| chat.video_chat.take());
    assert_eq!(
        driver.group_call_chat_id(555),
        None,
        "no chat holds the call"
    );
    driver.join_video_chat(555).expect("join tracked call");
    land(&mut driver, &handle);
    assert_eq!(
        handle.group_offers(),
        [(555, 0)],
        "an instance, keyed by no chat"
    );
    let join = sent_request(&recorder, "joinVideoChat");
    assert_eq!(join["join_parameters"]["payload"], "mock-group-offer-555");
    assert!(handle.group_rekeys().is_empty());
    if let Some(chat) = driver.session.chats.get_mut(&51) {
        chat.video_chat = video_chat;
    }
    driver.pump_call_media(Instant::now());
    driver.pump_call_media(Instant::now());
    assert_eq!(
        handle.group_rekeys(),
        [(555, 51)],
        "once, when the chat loads"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// r2-14, 02-072: replacing the engine while a share waits for its payload
/// fails that share instead of leaving it `Starting` for a gone request.
#[test]
fn replacing_the_engine_fails_the_waiting_share() {
    let (dir, mut driver, _recorder, handle, _sink, _seq) = ready_group_call_driver();
    sharable(&handle, &mut driver);
    handle.hold_group_offers();
    driver
        .toggle_group_call_screen_share()
        .expect("start sharing");
    assert!(tracked(&driver).screen_share.is_starting());
    driver.set_call_engine(Box::new(MockEngine::new()));
    let call = tracked(&driver);
    assert!(!call.screen_share.is_starting());
    assert!(call.screen_share.error().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
