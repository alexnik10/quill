//! Connect driver: group calls and video chats.
use super::*;
use crate::calls::engine::{
    GroupCallRole, GroupOfferKey, GroupVideoSource, group_offer_audio_source_id,
};
use crate::calls::tile_pin::TileKey;
use crate::ids::RequestId;
use crate::locks::LockExt;
use crate::state::CallsPurpose;
use crate::state::RequestPurpose;
use crate::telegram::envelope::{ChatKind, MessageSender};
use crate::telegram::requests::{
    GroupCallJoinParams, InputGroupCallRef, MessageSenderRef, ban_group_call_participants,
    create_video_chat, decline_group_call_invitation, end_group_call, end_group_call_recording,
    end_group_call_screen_sharing, get_group_call, get_video_chat_available_participants,
    get_video_chat_invite_link, get_video_chat_rtmp_url, invite_group_call_participant,
    invite_video_chat_participants, join_group_call, join_live_story as join_live_story_request,
    join_video_chat, leave_group_call, load_group_call_participants, replace_video_chat_rtmp_url,
    revoke_group_call_invite_link, send_group_call_message,
    set_group_call_participant_volume_level, set_video_chat_default_participant,
    set_video_chat_title, start_group_call_recording, start_group_call_screen_sharing,
    start_scheduled_video_chat, toggle_group_call_are_messages_allowed,
    toggle_group_call_is_my_video_enabled, toggle_group_call_is_my_video_paused,
    toggle_group_call_participant_is_hand_raised, toggle_group_call_participant_is_muted,
    toggle_video_chat_enabled_start_notification, toggle_video_chat_mute_new_participants,
};

mod admin;
mod conference;
mod engine_sync;
pub(crate) use conference::ConferenceCrypto;
pub(crate) use engine_sync::GroupEngineSync;
mod controls;
pub use controls::SelfMuteError;
mod offers;
use offers::OfferSend;
pub(crate) use offers::WaitingOffer;
mod join;
pub(crate) mod levels;
mod link;
pub(crate) mod live_feeds;
mod live_story;
pub use live_story::LiveDeleteFailed;
mod live_story_extras;
pub(crate) mod muted_hint;
mod rtmp_start;
pub(crate) mod stream;

#[derive(Default)]
pub(crate) struct GroupCallSeen {
    feeds: Option<live_feeds::FeedInputs>,
    ssrc_owners: Option<(u64, bool)>,
    videos: Option<VideoInputs>,
}

#[derive(PartialEq)]
struct VideoInputs {
    participants: Option<u64>,
    story: Vec<GroupVideoSource>,
    large_tile: Option<TileKey>,
}

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase C2g: native group-call transport lifecycle, after every
    /// reducer update. Finishes the connect handshake once the join answer arrives,
    /// keeps the outgoing camera and the incoming video subscriptions in
    /// sync with the tracked participants, finishes the presentation
    /// handshake, and tears the transport down when a tracked call goes
    /// away.
    pub(crate) fn pump_group_call_transport(
        &mut self,
        before: [Option<i32>; 2],
        now: crate::clock::Instant,
    ) -> Result<(), ConnectSendError> {
        let after = self.session.calls.group_call_ids();
        for before_id in before.into_iter().flatten() {
            if !after.contains(&Some(before_id)) {
                // The tracked call ended or was replaced: the native
                // transport must not linger, and stale frames must not
                // render. A stream's pending parts are answered first.
                self.teardown_group_call_transport(before_id);
            }
        }
        for group_call_id in after.into_iter().flatten() {
            self.pump_one_group_call(group_call_id, now)?;
        }
        Ok(())
    }

    /// Per poll: keep each connected call's transport in step with what
    /// changes without a Telegram update: the picked camera, the device
    /// list, and a mute or camera switch the engine refused, which is
    /// retried here. A call still connecting is driven by its join answer,
    /// an update, so a failing connect is not retried every poll.
    pub(crate) fn pump_connected_group_calls(&mut self, now: crate::clock::Instant) {
        let connected = self.session.calls.group_call_ids().map(|id| {
            id.filter(|id| {
                self.session
                    .calls
                    .group_call(*id)
                    .is_some_and(|call| call.transport.is_connected())
            })
        });
        for group_call_id in connected.into_iter().flatten() {
            // A send failure is retried by the next pump.
            let _ = self.pump_one_group_call(group_call_id, now);
        }
    }

    fn pump_one_group_call(
        &mut self,
        group_call_id: i32,
        now: crate::clock::Instant,
    ) -> Result<(), ConnectSendError> {
        // Track feeds whose video went off end now, engine or not.
        self.sync_call_feeds(group_call_id);
        let engine_available = self
            .call_engine
            .as_ref()
            .is_some_and(|engine| engine.is_available());
        if !engine_available {
            return Ok(());
        }
        // The instance isn't there yet: nothing to drive until it lands.
        if self
            .offer_waiting(GroupOfferKey::Call(group_call_id))
            .is_some()
        {
            return Ok(());
        }
        let connected = self
            .session
            .calls
            .group_call(group_call_id)
            .is_some_and(|call| call.transport.is_connected());
        if !connected {
            let seen = self.group_seen.entry(group_call_id).or_default();
            seen.ssrc_owners = None;
            seen.videos = None;
        }
        self.sync_conference_ssrc_owners(group_call_id);
        // Finish the join handshake once the `joinVideoChat` answer is
        // stored on the tracked call.
        let join_answer = self
            .session
            .calls
            .group_call(group_call_id)
            .filter(|call| !call.transport.is_connected())
            .map(|call| (call.transport.answer().to_string(), call.my_video.is_live()));
        if let Some((answer, video_enabled)) = join_answer
            && !answer.is_empty()
        {
            // The device list as of joining, for the camera and for the
            // screen-share availability gate.
            self.refresh_call_devices();
            let camera = video_enabled.then(|| self.camera_to_join_with()).flatten();
            let Some(engine) = self.call_engine.as_deref_mut() else {
                return Ok(());
            };
            let result = engine.connect_group_call(group_call_id, &answer, camera.as_deref());
            // Join muted if you muted before the transport was up.
            if result.is_ok() {
                let muted = self
                    .session
                    .calls
                    .group_call(group_call_id)
                    .is_some_and(|call| call.is_muted_self);
                if let Some(engine) = self.call_engine.as_deref_mut()
                    && engine.set_group_muted(group_call_id, muted).is_ok()
                {
                    self.group_engine
                        .entry(group_call_id)
                        .or_default()
                        .mute
                        .applied(muted);
                }
            }
            let connected = result.is_ok();
            // A camera that failed to start does not fail the join: the
            // call is up with audio, and the camera step below retries it
            // and reports it.
            let camera_failed = matches!(result, Ok(Some(_)));
            if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
                match result {
                    Ok(_) => call.transport.connected(),
                    // The answer is spent: only a rejoin or the Join
                    // button brings a new one, so no update retries it.
                    Err(err) => call.transport.connect_failed(err.to_string()),
                }
            }
            self.note_stream_rtmp_info(group_call_id, &answer);
            if connected {
                self.start_stream_feeder(group_call_id);
                if !camera_failed {
                    self.group_engine
                        .entry(group_call_id)
                        .or_default()
                        .camera
                        .applied(camera);
                }
            }
        }
        let transport_ready = self
            .session
            .calls
            .group_call(group_call_id)
            .is_some_and(|call| call.transport.is_connected());
        if !transport_ready {
            return Ok(());
        }
        // The microphone follows the tracked `is_muted_self`, which Telegram
        // settles through the participant update for you: when the server
        // muted you (an admin, or another device), the engine is muted to
        // match. An admin hold also wins while a local toggle is in flight
        // (the reducer then ignores the row for `is_muted_self`), so it is
        // read off the row here. Re-issued only on change, and retried
        // after a growing wait while the engine refuses it
        // (`engine_sync`).
        let wanted_mute = self
            .session
            .calls
            .group_call(group_call_id)
            .is_some_and(|call| call.is_muted_self || call.is_force_muted());
        let mute_due = self
            .group_engine
            .get(&group_call_id)
            .is_none_or(|sync| sync.mute.due(&wanted_mute, now));
        if mute_due && let Some(engine) = self.call_engine.as_deref_mut() {
            let sync = self.group_engine.entry(group_call_id).or_default();
            match engine.set_group_muted(group_call_id, wanted_mute) {
                Ok(()) => sync.mute.applied(wanted_mute),
                Err(err) => {
                    sync.mute.refused(wanted_mute, now);
                    // Retried after the backoff; the error is recorded once
                    // so a failing engine does not rewrite it every tick.
                    if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
                        call.transport.note_error_once(err.to_string());
                    }
                }
            }
        }
        // Outgoing camera follows the TDLib video flags; re-issue only on
        // change (mirrors the 1:1 `set_call_camera` discipline).
        let wanted_camera = self
            .session
            .calls
            .group_call(group_call_id)
            .is_some_and(|call| call.my_video.is_live())
            .then(|| self.call_camera_device())
            .flatten();
        let camera_due = self
            .group_engine
            .get(&group_call_id)
            .is_none_or(|sync| sync.camera.due(&wanted_camera, now));
        if camera_due {
            let Some(engine) = self.call_engine.as_deref_mut() else {
                return Ok(());
            };
            let result = engine.set_group_camera(group_call_id, wanted_camera.as_deref());
            let sync = self.group_engine.entry(group_call_id).or_default();
            match result {
                Ok(()) => {
                    sync.camera.applied(wanted_camera);
                    if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
                        call.transport.clear_error();
                    }
                }
                Err(err) => {
                    sync.camera.refused(wanted_camera, now);
                    // Retried after the backoff; the error is recorded once
                    // so a failing engine does not rewrite it every tick.
                    if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
                        call.transport.note_error_once(err.to_string());
                    }
                }
            }
        }
        self.sync_incoming_video(group_call_id);
        // Finish the presentation handshake once the
        // `startGroupCallScreenSharing` answer is stored.
        let share_answer = self
            .session
            .calls
            .group_call(group_call_id)
            .filter(|call| call.screen_share.is_starting())
            .map(|call| call.screen_share.answer().to_string());
        if let Some(answer) = share_answer
            && !answer.is_empty()
        {
            let Some(engine) = self.call_engine.as_deref_mut() else {
                return Ok(());
            };
            let result = engine.connect_screen_share(group_call_id, &answer);
            if result.is_err() {
                // Telegram already lists the screen as shared: end it, or
                // the others keep watching a share that never starts.
                let _ = self.send_end_screen_sharing(group_call_id);
            }
            if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
                match result {
                    Ok(()) => call.screen_share.connected(),
                    Err(err) => call.screen_share.fail(err.to_string()),
                }
            }
        }
        // Phase C2g: reconcile the native presentation against the
        // tracked screen-share flags. A failed start request or a bad
        // answer clears the tracked flags without touching the engine,
        // so a stray initialized-but-unwanted presentation is stopped
        // here instead of lingering.
        let want_presentation = self
            .session
            .calls
            .group_call(group_call_id)
            .is_some_and(|call| call.screen_share.is_on());
        if !want_presentation
            && let Some(engine) = self.call_engine.as_deref_mut()
            && engine.presentation_active(group_call_id)
        {
            let _ = engine.stop_screen_share(group_call_id);
        }
        Ok(())
    }

    /// The tile the UI shows large in a window someone can see, or `None`.
    pub fn set_group_call_large_tile(&mut self, tile: Option<TileKey>) {
        if self.group_large_tile == tile {
            return;
        }
        self.group_large_tile = tile;
        let connected = self
            .session
            .calls
            .active_group_call
            .as_ref()
            .filter(|call| call.transport.is_connected())
            .map(|call| call.id);
        if let Some(group_call_id) = connected {
            self.sync_incoming_video(group_call_id);
        }
    }

    /// Incoming video follows the participants' `video_info` /
    /// `screen_sharing_video_info`; the engine diffs add/remove.
    fn sync_incoming_video(&mut self, group_call_id: i32) {
        let call = self.session.calls.group_call(group_call_id);
        let inputs = VideoInputs {
            participants: call.map(|call| call.participants.revision()),
            story: self.live_story_video_sources(group_call_id),
            large_tile: self.group_large_tile,
        };
        let seen = self
            .group_seen
            .get(&group_call_id)
            .and_then(|seen| seen.videos.as_ref());
        if seen == Some(&inputs) {
            return;
        }
        let mut sources = call
            .map(|call| group_video_sources(&call.participants, inputs.large_tile))
            .unwrap_or_default();
        // A live story's streamer may not be in the participant list (and
        // may be a channel): subscribe to its video as well.
        for source in &inputs.story {
            if !sources.iter().any(|s| s.endpoint == source.endpoint) {
                sources.push(source.clone());
            }
        }
        let Some(engine) = self.call_engine.as_deref_mut() else {
            return;
        };
        match engine.sync_group_video(group_call_id, &sources) {
            Ok(()) => {
                self.group_seen.entry(group_call_id).or_default().videos = Some(inputs);
            }
            Err(err) => {
                if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
                    call.transport.fail(err.to_string());
                }
            }
        }
    }
}
