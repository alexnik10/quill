//! Connect driver: starting, joining, rejoining and leaving group calls.
use super::*;
use crate::state::GroupCallRejoin;

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase C3a / C2h: `createVideoChat` — start a voice chat on a
    /// group or channel (schema 1.8.67, :14256). Signaling only: the
    /// chat-bound creation path. The `groupCallId` answer queues a
    /// `getGroupCall` fetch; live state arrives as `updateGroupCall`.
    /// `start_date`: Unix timestamp, 0 = start immediately; otherwise
    /// at least 10s and at most 8 days in the future (schema). Empty
    /// title falls back to the chat title (schema).
    pub fn start_video_chat(
        &mut self,
        chat_id: i64,
        title: String,
        start_date: i64,
    ) -> Result<RequestId, ConnectSendError> {
        self.create_video_chat_request(chat_id, title, start_date, false)
    }

    /// Everything `createVideoChat` needs but the call you are in: the UI
    /// asks before it leaves that call, so a request the driver would
    /// refuse costs the user nothing. Returns the cleaned title and the
    /// start date to send.
    pub fn check_create_video_chat(
        &self,
        chat_id: i64,
        title: String,
        start_date: i64,
    ) -> Result<(String, i64), ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let is_group_or_channel = self.session.chats.get(&chat_id).is_some_and(|chat| {
            matches!(
                chat.kind,
                ChatKind::BasicGroup { .. } | ChatKind::Supergroup { .. }
            )
        });
        if !is_group_or_channel {
            return Err(ConnectSendError::InvalidRequest);
        }
        let title = title.trim().to_string();
        if title.chars().count() > 64 {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Schema :14256 — scheduled start must be ≥10s and ≤8d out.
        let start_date = if start_date == 0 {
            0
        } else {
            let now = crate::clock::SystemTime::now()
                .duration_since(crate::clock::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if !(now + 10..=now + 8 * 86400).contains(&start_date) {
                return Err(ConnectSendError::InvalidRequest);
            }
            start_date.min(i32::MAX as i64)
        };
        Ok((title, start_date))
    }

    /// `createVideoChat`, shared by an ordinary start and "Stream with..."
    /// (`is_rtmp_stream`).
    pub(super) fn create_video_chat_request(
        &mut self,
        chat_id: i64,
        title: String,
        start_date: i64,
        is_rtmp_stream: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let (title, start_date) = self.check_create_video_chat(chat_id, title, start_date)?;
        // A 1:1 call being hung up no longer counts: the UI ends it right
        // before creating (tdesktop `createGroupCall` →
        // `destroyCurrentCall`).
        use crate::telegram::envelope::CallState;
        let in_call = self.session.calls.active_call.as_ref().is_some_and(|call| {
            !matches!(
                call.state(),
                CallState::HangingUp | CallState::Discarded { .. } | CallState::Error { .. }
            )
        });
        if self.session.calls.active_group_call.is_some() || in_call {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Calls(CallsPurpose::CreateVideoChat { chat_id }),
            None,
        );
        if let Err(err) = self.sender.send_json(&create_video_chat(
            extra,
            chat_id,
            &title,
            i32::try_from(start_date).unwrap_or(i32::MAX),
            is_rtmp_stream,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(extra)
    }

    /// Phase C3a: `joinVideoChat` for a chat-bound voice chat (schema
    /// 1.8.67, :14292). Joins as self; the TDLib `Text` answer is stored
    /// on the tracked call and consumed by the driver pump to finish the
    /// native handshake.
    /// Phase C2g: the native group transport is created first so the
    /// join carries the real tgcalls join payload as its payload, with
    /// `audio_source_id` read from it, so the request goes out when the
    /// payload lands (`offers.rs`). Without an engine nothing is sent
    /// (`CallsUnavailable`): a join would show you in the call while you
    /// hear and see nothing.
    pub fn join_video_chat(&mut self, group_call_id: i32) -> Result<RequestId, ConnectSendError> {
        self.join_video_chat_with(group_call_id, false)
    }

    /// [`Self::join_video_chat`] with the microphone closed when `muted`
    /// (push-to-talk): the join carries it, and the tracked mark follows
    /// once the join goes out.
    pub fn join_video_chat_with(
        &mut self,
        group_call_id: i32,
        muted: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.ensure_call_engine() {
            return Err(ConnectSendError::CallsUnavailable);
        }
        // Never join while a 1:1 call is active. A tracked group call is
        // fine to join when it is the same call and not yet joined (the
        // normal flow: getGroupCall creates the unjoined tracker, then the
        // overlay's Join button calls this). Reject a different tracked call
        // or one already joined.
        if self.session.calls.active_call.is_some() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self
            .session
            .calls
            .active_group_call
            .as_ref()
            .is_some_and(|call| call.id == group_call_id && !call.is_joined)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Joining it again: its joined updates count once more.
        // A join starts over: a transport error left by the last time in
        // the call is not this join's failure.
        if let Some(call) = self.session.calls.active_group_call.as_mut() {
            call.rejoin.leave_over();
            call.transport.clear_error();
        }
        self.decline_ringing_invite(None);
        Ok(self.start_group_join(group_call_id, muted))
    }

    /// One join at a time: a second press is the same join.
    fn start_group_join(&mut self, group_call_id: i32, muted: bool) -> RequestId {
        if let Some(extra) = self.offer_waiting(GroupOfferKey::Call(group_call_id)) {
            return extra;
        }
        let extra = self.session.request(
            RequestPurpose::Calls(CallsPurpose::JoinVideoChat { group_call_id }),
            None,
        );
        if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
            call.transport.begin_join(extra);
        }
        self.start_group_offer(group_call_id, extra, OfferSend::Join { muted });
        extra
    }

    /// Select the schema method for initial joins, overlay retries, and reconnects.
    pub(super) fn group_join_request(
        &self,
        extra: RequestId,
        id: i32,
        params: &GroupCallJoinParams,
    ) -> String {
        if self
            .session
            .calls
            .story_stream
            .as_ref()
            .is_some_and(|call| call.id == id)
        {
            join_live_story_request(extra, id, params)
        } else {
            let as_ref = self
                .session
                .calls
                .active_group_call
                .as_ref()
                .and_then(|call| call.join_as)
                .map(|sender| match sender {
                    MessageSender::User { user_id } => MessageSenderRef::User(user_id),
                    MessageSender::Chat { chat_id } => MessageSenderRef::Chat(chat_id),
                });
            let hash = self.session.calls.call_link_stage.hash_for(id);
            join_video_chat(extra, id, as_ref.as_ref(), params, hash)
        }
    }

    /// The chat a tracked voice chat belongs to (`groupCall` carries no
    /// chat id; the chat's `video_chat` association does). A live story
    /// has no `video_chat`: its poster's chat is the one.
    pub(crate) fn group_call_chat_id(&self, group_call_id: i32) -> Option<i64> {
        self.session
            .chat_for_group_call(group_call_id)
            .map(|chat| chat.0)
            .or_else(|| {
                self.session
                    .stories
                    .live
                    .as_ref()
                    .filter(|live| live.group_call_id == group_call_id)
                    .map(|live| live.chat_id)
            })
    }

    /// `getVideoChatAvailableParticipants`, once per unjoined chat-bound
    /// call, so the join screen can offer "join as". Called from `ingest`.
    pub(crate) fn maybe_fetch_join_as(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let group_call_id = match &self.session.calls.active_group_call {
            Some(call)
                if !call.is_joined && call.join_as_options.is_idle() && call.is_video_chat =>
            {
                call.id
            }
            _ => return Ok(()),
        };
        let Some(chat_id) = self.group_call_chat_id(group_call_id) else {
            return Ok(());
        };
        let extra = self.session.request(
            RequestPurpose::Calls(CallsPurpose::GetVideoChatAvailableParticipants {
                group_call_id,
            }),
            None,
        );
        if let Err(err) = self
            .sender
            .send_json(&get_video_chat_available_participants(extra, chat_id))
        {
            // Not asked: the next ingest tries again.
            self.session.requests.take(extra);
            return Err(err);
        }
        // Asked once; an answered or failed request is not repeated (the
        // picker is optional, so a failure just leaves it out).
        if let Some(call) = self.session.calls.active_group_call.as_mut() {
            call.join_as_options.begin_with(extra);
        }
        Ok(())
    }

    /// Pick the identity to join as and remember it as the chat default
    /// (`setVideoChatDefaultParticipant`), as tdesktop's join-as box does.
    pub fn choose_group_call_join_as(
        &mut self,
        sender: MessageSender,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let group_call_id = match &self.session.calls.active_group_call {
            Some(call) if !call.is_joined => call.id,
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        let chat_id = self
            .group_call_chat_id(group_call_id)
            .ok_or(ConnectSendError::InvalidRequest)?;
        self.session.set_group_call_join_as(Some(sender));
        let sender_ref = match sender {
            MessageSender::User { user_id } => MessageSenderRef::User(user_id),
            MessageSender::Chat { chat_id } => MessageSenderRef::Chat(chat_id),
        };
        let extra = self.session.request(
            RequestPurpose::Calls(CallsPurpose::SetVideoChatDefaultParticipant { group_call_id }),
            None,
        );
        if let Err(err) = self.sender.send_json(&set_video_chat_default_participant(
            extra,
            chat_id,
            &sender_ref,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(extra)
    }

    /// stories-live-play: the story viewer's "Join live" sets
    /// `pending_live_story_join`; once the `getGroupCall` answer has
    /// created the unjoined tracker, issue `join_video_chat` for it.
    /// The intent is kept while the `getGroupCall` request is in flight
    /// and dropped when the request completes without a tracker (fetch
    /// failed — a later tap can retry). The group-call overlay's Join
    /// button stays the manual fallback either way.
    pub(crate) fn maybe_join_live_story(&mut self) -> Result<(), ConnectSendError> {
        let extras = self.maybe_fetch_live_story_extras();
        let bursts = self.maybe_fetch_live_bursts();
        extras?;
        bursts?;
        self.maybe_resolve_live_story_custom_emoji()?;
        let intent = match self.session.calls.pending_live_story_join {
            Some(intent) => intent,
            None => return Ok(()),
        };
        let ready = self
            .session
            .calls
            .story_stream
            .as_ref()
            .is_some_and(|call| call.id == intent.group_call_id && !call.is_joined);
        if ready {
            self.session.calls.pending_live_story_join = None;
            if !self.refuse_story_stream_in_member_chat(intent.group_call_id) {
                self.join_story_stream(intent.group_call_id)?;
            }
            return Ok(());
        }
        // The `getGroupCall` request finished without producing a
        // tracker: the fetch failed. Drop the intent so a later tap can
        // retry; while the request is still in flight the intent is kept,
        // so the join can't fire before the tracker exists and can't be
        // lost to an early ingest either.
        if self.session.requests.get(intent.request).is_none() {
            self.session.calls.pending_live_story_join = None;
        }
        Ok(())
    }

    /// `joinLiveStory` for the story stream: muted, beside any call you
    /// are in (tdesktop's video stream is never the current call).
    fn join_story_stream(&mut self, group_call_id: i32) -> Result<RequestId, ConnectSendError> {
        if !self
            .session
            .calls
            .story_stream
            .as_ref()
            .is_some_and(|call| call.id == group_call_id && !call.is_joined)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Muted whatever is passed: `set_join_flags` closes the story's mic.
        Ok(self.start_group_join(group_call_id, true))
    }

    /// Phase C3a: `getGroupCall` for a known call id (schema 1.8.67,
    /// :14274), the call the person asked to open: its answer may take the
    /// current call slot (`Session::want_group_call`), unless a later ask
    /// replaced it. Used to start tracking a voice chat found via a chat's
    /// `video_chat` affordance.
    pub fn fetch_group_call(&mut self, group_call_id: i32) -> Result<RequestId, ConnectSendError> {
        let extra = self.send_get_group_call(group_call_id)?;
        self.session.want_group_call(extra);
        Ok(extra)
    }

    /// `getGroupCall` whose answer only refreshes what is known about the
    /// call (a live story's call goes to its own slot): it never takes the
    /// current call slot by itself.
    pub(crate) fn send_get_group_call(
        &mut self,
        group_call_id: i32,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Calls(CallsPurpose::GetGroupCall { group_call_id }),
            None,
        );
        if let Err(err) = self.sender.send_json(&get_group_call(extra, group_call_id)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session
            .note_group_call_fetch_sent(group_call_id, extra);
        Ok(extra)
    }

    /// Phase C3a: drain `Session::group_call_fetch_queue` — `getGroupCall`
    /// for freshly created voice chats. Called from `ingest`.
    pub(crate) fn maybe_fetch_group_calls(&mut self) -> Result<(), ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(());
        }
        let queued: Vec<i32> = std::mem::take(&mut self.session.calls.group_call_fetch_queue);
        for group_call_id in queued {
            // A call already tracked (a conference handover) only needs its
            // details again; it must not replace the call the person asked
            // for last.
            let sent = if self.session.calls.is_current_group_call(group_call_id) {
                self.send_get_group_call(group_call_id)
            } else {
                self.fetch_group_call(group_call_id)
            };
            if let Err(err) = sent {
                // Best-effort: re-queue for the next ingest tick; the
                // `updateGroupCall` backstop still tracks the call.
                let _ = err;
                self.session
                    .calls
                    .group_call_fetch_queue
                    .push(group_call_id);
            }
        }
        Ok(())
    }

    /// Phase C2f: rejoin after `need_rejoin` (schema 1.8.67, line 7154
    /// docs: "user was kicked from the call because of network loss and
    /// the call needs to be rejoined"). Same attempt discipline as the
    /// C2d 1:1 reconnect: at most 3 attempts with identical join params
    /// (current self-mute state, a fresh payload). A failed attempt
    /// makes the next one due (`GroupCallRejoin::attempt_failed`, from the
    /// offer or the `JoinVideoChat` error arm) so the driver's auto-rejoin
    /// retries; `manual` (the UI Rejoin button)
    /// resets the counter — explicit user intent starts the attempts
    /// over.
    pub fn rejoin_group_call(&mut self, manual: bool) -> Result<RequestId, ConnectSendError> {
        let Some(group_call_id) = self
            .session
            .calls
            .active_group_call
            .as_ref()
            .map(|call| call.id)
        else {
            return Err(ConnectSendError::InvalidRequest);
        };
        self.rejoin_tracked_group_call(group_call_id, manual)
    }

    fn rejoin_tracked_group_call(
        &mut self,
        group_call_id: i32,
        manual: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.ensure_call_engine() {
            return Err(ConnectSendError::CallsUnavailable);
        }
        if let Some(extra) = self.offer_waiting(GroupOfferKey::Call(group_call_id)) {
            return Ok(extra);
        }
        let pending = |request| self.session.requests.get(request).is_some();
        let Some(call) = self.session.calls.group_call(group_call_id) else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let mut rejoin = call.rejoin;
        // One rejoin at a time. A manual press may restart one whose request
        // is no longer pending (answered, or its offer was dropped): the user
        // asked, and nothing else would.
        if let Some(request) = rejoin.in_flight()
            && (!manual || pending(request))
        {
            return Ok(request);
        }
        // Explicit user intent starts the attempts over.
        if manual && !matches!(rejoin, GroupCallRejoin::Idle | GroupCallRejoin::Left) {
            rejoin = GroupCallRejoin::Wanted { attempts: 0 };
        }
        let Some(attempt) = rejoin.next_attempt() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        let conference = call.is_conference().then(|| call.conference_input());
        // A conference call is rejoined by its link; without one known
        // there is nothing to rejoin with.
        if conference == Some(None) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let purpose = if conference.is_some() {
            RequestPurpose::JoinConference
        } else {
            RequestPurpose::Calls(CallsPurpose::JoinVideoChat { group_call_id })
        };
        let extra = self.session.request(purpose, None);
        // Review fix: the new native context starts unconnected, and
        // `create_group_call` below replaces the old media entry — a
        // live presentation would be orphaned (still capturing on the
        // native side). Snapshot it before the entry is replaced.
        let mut orphaned_presentation = self
            .call_engine
            .as_ref()
            .is_some_and(|engine| engine.presentation_active(group_call_id));
        // A stream's pending parts are answered, then the old native call
        // stops, before the fresh context replaces it. Without the stop
        // the old instance keeps asking for parts that nobody serves. The
        // new connect starts a new feeder.
        self.drain_stream_feeder(group_call_id);
        if let Some(engine) = self.call_engine.as_deref_mut()
            && engine.leave_group_call(group_call_id).is_ok()
        {
            // The leave stopped the presentation first (privacy order).
            orphaned_presentation = false;
        }
        self.drop_group_offer(GroupOfferKey::Screen(group_call_id));
        if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
            call.rejoin = GroupCallRejoin::InFlight {
                request: extra,
                attempt,
            };
            // Review fix: the fresh native context must run the join
            // handshake again — reset the transport gate, the stale
            // answer, and the stale screen-share state so the pump
            // doesn't drop the new `joinVideoChat` answer.
            call.transport.reset();
            call.screen_share.stop();
        }
        match conference.flatten() {
            Some(input) => {
                let send = OfferSend::Rejoin {
                    conference: Some(input),
                    orphaned_presentation,
                };
                self.start_conference_rejoin(extra, group_call_id, send);
            }
            None => {
                let send = OfferSend::Rejoin {
                    conference: None,
                    orphaned_presentation,
                };
                self.start_group_offer(group_call_id, extra, send);
            }
        }
        Ok(extra)
    }

    /// Phase C2f: auto-rejoin a dropped group call (`need_rejoin`) —
    /// one attempt per ingest tick while a rejoin is due
    /// (`GroupCallRejoin::Wanted`) and attempts remain (capped at 3, the
    /// C2d discipline). One in flight is never restarted.
    pub(crate) fn maybe_auto_rejoin_group_call(&mut self) -> Result<(), ConnectSendError> {
        for group_call_id in self.session.calls.group_call_ids().into_iter().flatten() {
            let wants = self
                .session
                .calls
                .group_call(group_call_id)
                .is_some_and(|call| call.rejoin.next_attempt().is_some());
            if wants {
                let _ = self.rejoin_tracked_group_call(group_call_id, false);
            }
        }
        Ok(())
    }

    /// Phase C2g: start the native group context for a (re)join, so the
    /// request carries the real tgcalls offer. The joins that call this
    /// refuse first without an engine.
    fn start_group_offer(&mut self, group_call_id: i32, extra: RequestId, send: OfferSend) {
        self.refresh_call_devices();
        // The native call key is the chat id; resolve it through the
        // chat's `video_chat` association (schema `groupCall` carries no
        // chat id).
        let chat_id = self.group_call_chat_id(group_call_id);
        let role = if self
            .session
            .calls
            .story_stream
            .as_ref()
            .is_some_and(|call| call.id == group_call_id)
        {
            GroupCallRole::Viewer
        } else {
            GroupCallRole::Member
        };
        if role == GroupCallRole::Member
            && let Some(chat_id) = chat_id
        {
            self.yield_story_stream_to_chat(chat_id);
        }
        let key = GroupOfferKey::Call(group_call_id);
        // A call in no chat known here (opened from a link before its chat
        // loaded) still gets its instance: the chat only keys stream
        // channels, and a conference uses 0 the same way. With no engine
        // the offer fails, as a join without media would show you in a
        // call you can't hear.
        if chat_id.is_none() {
            self.note_group_call_without_chat(group_call_id);
        }
        let started = match self.call_engine.as_deref_mut() {
            Some(engine) if engine.is_available() => {
                engine.create_group_call(group_call_id, chat_id.unwrap_or(0), role)
            }
            _ => Err(crate::calls::engine::EngineError::Unavailable),
        };
        self.wait_for_offer(key, extra, send, started);
    }

    /// Phase C3a: `leaveGroupCall` (schema 1.8.67, :14458). Drops the
    /// tracked call; the `ok` confirms (state also handles the
    /// `!is_active` backstop).
    pub fn leave_group_call(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let group_call_id = match &self.session.calls.active_group_call {
            Some(call) => call.id,
            None => return Err(ConnectSendError::InvalidRequest),
        };
        let extra = self.session.request(
            RequestPurpose::Calls(CallsPurpose::LeaveGroupCall { group_call_id }),
            None,
        );
        if let Err(err) = self
            .sender
            .send_json(&leave_group_call(extra, group_call_id))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
            call.rejoin.leave();
            call.invite_results = None;
        }
        // Phase C2g: tear the native group transport down eagerly; the
        // pump's before/after backstop covers server-driven ends.
        self.teardown_group_call_transport(group_call_id);
        Ok(extra)
    }

    /// Drop the tracked group call without a request (one only looked
    /// at, or given up for another), and stop its native transport if it
    /// has one: the pump's before/after check only sees reducer updates.
    pub fn drop_group_call_locally(&mut self) {
        let tracked = self
            .session
            .calls
            .active_group_call
            .as_ref()
            .map(|call| call.id);
        if let Some(group_call_id) = tracked {
            self.teardown_group_call_transport(group_call_id);
        }
        self.session.leave_group_call_local();
    }

    /// Phase C2g: drop the native transport and retained frames for one
    /// group call id. Unknown ids succeed (idempotent cleanup).
    /// A conference call's crypto is unbound first: frames in flight are
    /// answered at once instead of holding up the instance's destroy.
    pub(super) fn teardown_group_call_transport(&mut self, group_call_id: i32) {
        self.drop_group_offers(group_call_id);
        self.forget_conference_call(group_call_id);
        self.drain_stream_feeder(group_call_id);
        if let Some(engine) = self.call_engine.as_deref_mut() {
            let _ = engine.leave_group_call(group_call_id);
        }
        self.close_call_feeds(group_call_id);
        self.group_engine.remove(&group_call_id);
        self.group_seen.remove(&group_call_id);
    }

    /// Phase C3a: `endGroupCall` (schema 1.8.67, :14461). Gated on
    /// `groupCall.can_be_managed` for a video chat, and on `is_owned` for
    /// a conference call ("requires groupCall.is_owned for group calls").
    pub fn end_group_call(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let group_call_id = match &self.session.calls.active_group_call {
            Some(call) if call.can_be_managed || (call.is_conference() && call.is_owned) => call.id,
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        let extra = self.session.request(
            RequestPurpose::Calls(CallsPurpose::EndGroupCall { group_call_id }),
            None,
        );
        if let Err(err) = self.sender.send_json(&end_group_call(extra, group_call_id)) {
            self.session.requests.take(extra);
            return Err(err);
        }
        if let Some(call) = self.session.calls.group_call_mut(group_call_id) {
            call.rejoin.leave();
            call.invite_results = None;
        }
        // Phase C2g: same native teardown as leaving; the server-driven
        // end also lands via the pump backstop.
        self.teardown_group_call_transport(group_call_id);
        Ok(extra)
    }
}

/// The driver going away (its account switched or signed out, the app
/// quitting) drops the engine and every instance with it: the crypto is
/// unbound first, so no media thread waits on TDLib during those destroys.
impl<S: JsonSender> Drop for ConnectDriver<S> {
    fn drop(&mut self) {
        if let Some(known) = self.conference_crypto.take() {
            known.crypto.unbind();
        }
    }
}
