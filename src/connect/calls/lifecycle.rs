//! Connect driver: starting, accepting, swapping and ending one-to-one calls.
use super::*;
use crate::lang::{keys, tr};
use crate::notify_accounts::ringing_incoming_call;

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase C1: `createCall` for a user. Gated on a known non-bot
    /// user (like `createNewSecretChat`) and on no call already being
    /// active. Phase C1b: `is_video: true` starts video-call
    /// *signaling* — media transport is still Phase C2, so the call
    /// carries no audio or video; the UI says so. The `callId` answer
    /// starts tracking the outgoing call; its states arrive as
    /// `updateCall`.
    pub fn start_call(
        &mut self,
        user_id: i64,
        is_video: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || !self.ensure_call_engine() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.calls.active_call.is_some() || !self.session.calls.creates.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let user = self.session.user(user_id);
        let is_bot = user.is_some_and(|u| u.is_bot);
        let is_self = self.session.my_user_id.is_some_and(|me| me == user_id);
        if user.is_none() || is_bot || is_self {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request_for_user(
            RequestPurpose::Calls(CallsPurpose::CreateCall { is_video }),
            user_id,
        );
        let protocol = self.engine_protocol_json();
        if let Err(err) = self.sender.send_json(&create_call_with_protocol(
            extra, user_id, is_video, &protocol,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.calls.creates.begin(extra, ());
        self.decline_ringing_invite(None);
        Ok(extra)
    }

    /// Phase C1: `acceptCall` for the tracked incoming call. Requires an
    /// incoming `Pending` call — answering a call that already moved on
    /// is rejected here, not sent.
    pub fn accept_call(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || !self.ensure_call_engine() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let call_id = match &self.session.calls.active_call {
            Some(call)
                if !call.is_outgoing && matches!(call.phase(), CallState::Pending { .. }) =>
            {
                call.id
            }
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        // A second click while the accept is out sends nothing more.
        if let Some(accepted) = self.session.calls.accept_request(call_id) {
            return Ok(accepted);
        }
        let extra = self
            .session
            .request(CallsPurpose::AcceptCall { call_id }.into(), None);
        let protocol = self.engine_protocol_json();
        if let Err(err) = self
            .sender
            .send_json(&accept_call_with_protocol(extra, call_id, &protocol))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.calls.answer_call(call_id, extra);
        if let Some(engine) = self.call_engine.as_deref_mut() {
            // TDLib remains the call-state source of truth; this only marks
            // the already-tracked engine-side call accepted.
            let _ = engine.accept_call(call_id);
        }
        Ok(extra)
    }

    /// Phase C1: `discardCall` for the tracked call (decline an
    /// incoming call / hang up an active one). Marks the call
    /// `HangingUp` while the request is in flight (`calls.hang_up`): the
    /// discard states arrive as `updateCall`, and an error puts the call
    /// back. A second hang-up while one is in flight sends nothing and
    /// returns the first request. `duration` is the connected time in
    /// seconds.
    pub fn discard_call(&mut self) -> Result<RequestId, ConnectSendError> {
        self.discard_call_with_link("")
    }

    /// Hang up, handing the other side `invite_link` when the call was
    /// taken into a conference call (empty otherwise).
    pub(crate) fn discard_call_with_link(
        &mut self,
        invite_link: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let (call_id, duration_secs, is_video) = match &self.session.calls.active_call {
            Some(call) => (call.id, call.connected_secs() as i32, call.is_video),
            None => return Err(ConnectSendError::InvalidRequest),
        };
        if let Some(hang_up) = self.session.calls.hang_up()
            && hang_up.call_id == call_id
        {
            return Ok(hang_up.request);
        }
        let extra = self.session.request(RequestPurpose::DiscardCall, None);
        if let Err(err) = self.sender.send_json(&discard_call_into_conference(
            extra,
            call_id,
            false,
            invite_link,
            duration_secs,
            is_video,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session
            .calls
            .hang_up_sent(crate::state::HangUp::new(extra, call_id));
        // The engine hangs up once TDLib took the hang-up (its `ok` or
        // the terminal updateCall, through `pump_call_engine`): an error
        // puts the call back, and its sound with it.
        Ok(extra)
    }

    /// The account is closing (quit, account switch): end its calls, as
    /// tdesktop's `Instance::isQuitPrevent` does. A call still ringing in
    /// stays unanswered, so the caller's other devices can still take it;
    /// one answered here is hung up even before TDLib moves it on, as
    /// tdesktop's `Call::answer` leaves the waiting state at once.
    pub(crate) fn hang_up_for_close(&mut self) {
        let (call_running, joined) = (self.call_running(), self.group_call_joined());
        if call_running && self.discard_call().is_ok() {
            // The client goes now: no answer will come back to wait for.
            let hanging_up = self.session.calls.hang_up().map(|h| h.call_id);
            if let (Some(call_id), Some(engine)) = (hanging_up, self.call_engine.as_deref_mut()) {
                let _ = engine.hangup(call_id);
            }
        }
        if joined {
            let _ = self.leave_group_call();
        }
    }

    /// A call or a joined voice chat that closing this client would end.
    /// A call still ringing in is not one: it can be answered elsewhere.
    pub fn call_in_progress(&self) -> bool {
        self.call_running() || self.group_call_joined()
    }

    fn call_running(&self) -> bool {
        let calls = &self.session.calls;
        let running = calls.active_call.as_ref().is_some_and(|call| {
            !matches!(
                call.phase(),
                CallState::HangingUp | CallState::Discarded { .. } | CallState::Error { .. }
            )
        });
        let ringing =
            ringing_incoming_call(&self.session).is_some_and(|(id, _, _)| !calls.answered(id));
        running && !ringing
    }

    fn group_call_joined(&self) -> bool {
        self.session
            .calls
            .active_group_call
            .as_ref()
            .is_some_and(|call| call.is_joined)
    }

    pub(crate) fn hang_up_pending(&self) -> bool {
        let calls = &self.session.calls;
        let hanging_up = calls
            .active_call
            .as_ref()
            .is_some_and(|call| matches!(call.phase(), CallState::HangingUp));
        let leaving = calls
            .active_group_call
            .as_ref()
            .is_some_and(|call| call.rejoin.is_left());
        hanging_up || leaving
    }

    /// Swap prompt: decline the pending incoming call as busy.
    /// Clears the prompt; the caller's terminal update is a no-op
    /// afterwards.
    pub fn decline_swap_call(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let prompt = self.session.calls.second_call;
        let (call_id, _user_id, is_video) = self
            .session
            .calls
            .second_call
            .take_prompt()
            .ok_or(ConnectSendError::InvalidRequest)?;
        let extra = self.session.request(RequestPurpose::DiscardCall, None);
        if let Err(err) = self
            .sender
            .send_json(&discard_call_request(extra, call_id, false, 0, is_video))
        {
            self.session.requests.take(extra);
            // Nothing went out: the prompt stays up.
            self.session.calls.second_call = prompt;
            return Err(err);
        }
        Ok(())
    }

    /// Swap prompt: end the current call and answer the pending
    /// incoming one. `discardCall` for the active call goes out
    /// immediately; `acceptCall` for the pending call fires from the
    /// driver pump once the terminal updateCall lands (TDLib allows a
    /// single active call, so the accept must wait for the discard).
    pub fn accept_swap_call(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let prompt = self.session.calls.second_call;
        let (call_id, user_id, is_video) = self
            .session
            .calls
            .second_call
            .take_prompt()
            .ok_or(ConnectSendError::InvalidRequest)?;
        if self.session.calls.active_call.is_some()
            && let Err(err) = self.discard_call()
        {
            // The current call goes on: answering later would take a
            // call the person no longer sees, so the prompt stays up.
            self.session.calls.second_call = prompt;
            return Err(err);
        }
        self.session.calls.second_call = crate::state::SecondCall::AcceptAfterHangup {
            call_id,
            user_id,
            is_video,
        };
        self.maybe_accept_queued_swap()
    }

    /// Driver pump: fire the queued post-swap `acceptCall` once no
    /// call is active. Called from `ingest` next to
    /// `maybe_decline_busy_calls`. If the caller hung up meanwhile,
    /// the server rejects the accept and the update stream records it.
    /// If the accept cannot be sent, the second call rings as the
    /// incoming call, so it can be answered again, and the error shows.
    pub(crate) fn maybe_accept_queued_swap(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() || self.session.calls.active_call.is_some() {
            return Ok(());
        }
        let Some((call_id, user_id, is_video)) =
            self.session.calls.second_call.take_queued_accept()
        else {
            return Ok(());
        };
        let extra = self
            .session
            .request(CallsPurpose::AcceptCall { call_id }.into(), None);
        let protocol = self.engine_protocol_json();
        if let Err(err) = self
            .sender
            .send_json(&accept_call_with_protocol(extra, call_id, &protocol))
        {
            self.session.requests.take(extra);
            self.session.ring_second_call(call_id, user_id, is_video);
            self.session.calls.error = Some(tr(keys::Q_OPS_COULD_NOT_ANSWER_THE_CALL).to_string());
            self.start_engine_for_tracked_call();
            return Err(err);
        }
        self.session.calls.answer_call(call_id, extra);
        if let Some(engine) = self.call_engine.as_deref_mut() {
            let _ = engine.accept_call(call_id);
        }
        Ok(())
    }

    /// Phase C2c: real mute through the native engine. When an available
    /// engine is installed and the transport exists, the engine is
    /// called first and its error propagates *without* flipping the
    /// session flag; otherwise the flag is stored (it applies to the
    /// transport on connect).
    pub fn set_call_muted(&mut self, muted: bool) -> Result<(), EngineError> {
        let Some(call) = self.session.calls.active_call.as_mut() else {
            return Err(EngineError::NoActiveCall);
        };
        if call.transport.started()
            && let Some(engine) = self.call_engine.as_deref_mut()
            && engine.is_available()
        {
            // Engine first: a failed native call must not flip the flag.
            engine.set_muted(call.id, muted)?;
        }
        call.muted = muted;
        Ok(())
    }

    /// Phase C2c: pick the (microphone, speaker) device ids. `None`
    /// means the engine default. The pair is always stored; it is
    /// forwarded to the native engine only when a transport is already
    /// connected, and a failed forward propagates before the stored
    /// selection changes.
    pub fn select_call_devices(
        &mut self,
        mic: Option<String>,
        speaker: Option<String>,
    ) -> Result<(), EngineError> {
        let selection = (mic, speaker);
        if let Some(call) = self.session.calls.active_call.as_ref()
            && call.transport.started()
            && let Some(engine) = self.call_engine.as_deref_mut()
        {
            engine.select_devices(call.id, selection.0.as_deref(), selection.1.as_deref())?;
        }
        for group_call_id in self.session.calls.group_call_ids().into_iter().flatten() {
            let Some(engine) = self.call_engine.as_deref_mut() else {
                break;
            };
            match engine.set_group_playback(
                group_call_id,
                selection.1.as_deref(),
                self.group_playback_muted.contains(&group_call_id),
            ) {
                // No native call (joined without the engine): nothing plays.
                Ok(()) | Err(EngineError::NoSuchCall(_)) => {}
                Err(err) => return Err(err),
            }
        }
        self.selected_devices = selection;
        Ok(())
    }

    /// Mute or unmute group call `group_call_id`'s sound for yourself only
    /// (tdesktop's local mute in the live stream's settings, the live
    /// story's sound toggle).
    pub fn set_group_call_playback_muted(
        &mut self,
        group_call_id: i32,
        muted: bool,
    ) -> Result<(), EngineError> {
        if self.session.calls.group_call(group_call_id).is_none() {
            return Err(EngineError::NoSuchCall(group_call_id));
        }
        if let Some(engine) = self.call_engine.as_deref_mut() {
            match engine.set_group_playback(
                group_call_id,
                self.selected_devices.1.as_deref(),
                muted,
            ) {
                Ok(()) | Err(EngineError::NoSuchCall(_)) => {}
                Err(err) => return Err(err),
            }
        }
        self.group_playback_muted
            .retain(|id| self.session.calls.group_call(*id).is_some());
        if muted {
            self.group_playback_muted.insert(group_call_id);
        } else {
            self.group_playback_muted.remove(&group_call_id);
        }
        Ok(())
    }

    pub fn group_call_playback_muted(&self, group_call_id: i32) -> bool {
        self.session.calls.group_call(group_call_id).is_some()
            && self.group_playback_muted.contains(&group_call_id)
    }

    /// Phase C1: `sendCallRating` for the last ended call (the 1–5
    /// rating card, `callStateDiscarded.need_rating`). Marks the summary
    /// so the card can show "Thanks" while the `ok` confirms.
    /// Phase C2i: `sendCallRating` with problems + comment (schema
    /// 1.8.67 :14234). `problems` are `CallProblem` constructor names
    /// (`callProblemEcho`, …).
    pub fn send_call_rating(
        &mut self,
        draft: &crate::state::RatingDraft,
        comment: &str,
        problems: &[&str],
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let call_id = match &self.session.calls.summary {
            Some(summary) if summary.rating.is_open() => summary.call_id,
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        let extra = self.session.request(RequestPurpose::SendCallRating, None);
        if let Err(err) = self.sender.send_json(&send_call_rating_detail(
            extra,
            call_id,
            draft.stars,
            comment,
            problems,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        if let Some(summary) = self.session.calls.summary.as_mut() {
            summary.rating = crate::state::CallRating::Sending {
                request: extra,
                draft: draft.clone(),
            };
        }
        Ok(extra)
    }
}
