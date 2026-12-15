//! Applies TDLib updates and answers for one-to-one calls, group calls and video chats.
use crate::state::*;
use crate::telegram::envelope::CallsPayload;

impl Session {
    /// Applies one calls payload; called by
    /// [`Session::apply_payload`].
    pub(crate) fn apply_calls_payload(
        &mut self,
        payload: CallsPayload,
        pending: Option<&PendingRequest>,
        extra: Option<RequestId>,
        seq: u64,
    ) {
        match payload {
            // Phase C1: call signaling (schema 1.8.67, lines 10816 /
            // 10862). `updateCall` drives the single-call state machine;
            // signaling data is queued as a diagnostic record and also fed
            // to the engine by the C2b driver bridge; `callId` is the answer
            // that starts tracking the outgoing call.
            CallsPayload::UpdateCall { call } => {
                self.accept_call_update(&call);
            }
            CallsPayload::UpdateNewCallSignalingData { call_id, data } => {
                self.accept_call_signaling_data(call_id, data);
            }
            CallsPayload::CallId { id } => self.apply_call_id(id, pending, extra, seq),
            // Phase C3a: `groupCallId` — the `createVideoChat` answer.
            // Queue a `getGroupCall` fetch so tracking starts even if
            // the `updateGroupCall` is delayed; the update remains the
            // source of truth.
            CallsPayload::GroupCallId { id } => {
                if let Some(RequestPurpose::Calls(CallsPurpose::CreateVideoChat { .. })) =
                    pending.map(|p| p.purpose)
                {
                    if !self.calls.group_call_fetch_queue.contains(&id) {
                        self.calls.group_call_fetch_queue.push(id);
                    }
                    if let Some(request) = extra {
                        self.calls.answered_creates.push(request);
                        // Nobody drains this for an account off screen: keep
                        // the latest few.
                        let old = self.calls.answered_creates.len().saturating_sub(8);
                        self.calls.answered_creates.drain(..old);
                    }
                }
                self.calls.group_call_error = None;
            }
            // `groupCallInfo`: the answer to a conference join or create.
            // The call is tracked at once with its tgcalls answer and
            // fetched in full; `updateGroupCall` stays the source of truth
            // for `is_joined`.
            CallsPayload::GroupCallInfo {
                group_call_id,
                join_payload,
            } => {
                if let Some(RequestPurpose::JoinConference) = pending.map(|p| p.purpose) {
                    self.accept_conference_joined(extra, group_call_id, join_payload);
                }
            }
            // Phase C3a: group-call signaling (schema 1.8.67, lines
            // 10819 / 10824 / 10830 / 10836 / 10576). `updateGroupCall`
            // drives the tracked-call state; participant updates feed
            // the grid; the verification state feeds the E2E emoji UI;
            // `updateChatVideoChat` refreshes the chat's join affordance.
            // All signaling-only — no media transport until Phase C2.
            CallsPayload::UpdateGroupCall { group_call } => {
                self.accept_group_call_update(&group_call, pending);
                // The answer to the handover's own `getGroupCall` with no
                // link ends the handover; an update never does.
                if let Some(pending) = pending
                    && matches!(
                        pending.purpose,
                        RequestPurpose::Calls(CallsPurpose::GetGroupCall { .. })
                    )
                {
                    let linked = self.calls.active_group_call.as_ref().is_some_and(|call| {
                        call.id == group_call.id && !call.invite_link.is_empty()
                    });
                    self.group_call_fetch_ended(pending.id, linked);
                }
            }
            CallsPayload::UpdateGroupCallParticipant {
                group_call_id,
                participant,
            } => {
                self.accept_group_call_participant_update(group_call_id, &participant);
            }
            CallsPayload::UpdateGroupCallParticipants {
                group_call_id,
                participant_user_ids,
            } => {
                self.accept_group_call_participants_update(group_call_id, &participant_user_ids);
            }
            CallsPayload::UpdateGroupCallVerificationState {
                group_call_id,
                generation,
                emojis,
            } => {
                self.accept_group_call_verification_state(group_call_id, generation, &emojis);
            }
            CallsPayload::UpdateChatVideoChat {
                chat_id,
                video_chat,
            } => {
                self.accept_chat_video_chat(ChatId(chat_id), &video_chat);
            }
            // Phase C2h: in-call chat message updates.
            CallsPayload::UpdateNewGroupCallMessage {
                group_call_id,
                message,
            } => {
                self.accept_new_group_call_message(group_call_id, &message);
            }
            CallsPayload::UpdateGroupCallMessageSendFailed {
                group_call_id,
                message_id,
                error,
            } => {
                // A live story comment stays, marked as failed.
                if self.live_story_message_failed(group_call_id, message_id) {
                    return;
                }
                if self
                    .calls
                    .active_group_call
                    .as_ref()
                    .is_some_and(|c| c.id == group_call_id)
                {
                    self.calls.group_call_error = Some(call_request_error_line(
                        &error,
                        "Could not send the message",
                    ));
                }
            }
            CallsPayload::UpdateGroupCallMessagesDeleted {
                group_call_id,
                message_ids,
            } => {
                self.accept_group_call_messages_deleted(group_call_id, &message_ids);
                self.after_live_story_messages_deleted(group_call_id);
            }
            CallsPayload::LiveStory(payload) => self.apply_live_story_payload(payload, pending),
            // Phase C2h: `rtmpUrl` — the `getVideoChatRtmpUrl` /
            // `replaceVideoChatRtmpUrl` answer. Stored on the tracked
            // call whose chat the request targeted.
            CallsPayload::RtmpUrl { url, stream_key } => {
                if let Some(
                    RequestPurpose::Calls(CallsPurpose::GetVideoChatRtmpUrl { chat_id })
                    | RequestPurpose::Calls(CallsPurpose::ReplaceVideoChatRtmpUrl { chat_id }),
                ) = pending.map(|p| p.purpose)
                {
                    // "Stream with...": a chat with no call has nothing
                    // tracked; the answer feeds its box instead.
                    if let Some(start) = self.calls.rtmp_start.as_mut() {
                        start.accept(
                            extra,
                            crate::calls::rtmp_start::RtmpInfo {
                                url: url.clone(),
                                key: stream_key.clone(),
                            },
                        );
                    }
                    let call_id = self
                        .chats
                        .get(&chat_id)
                        .and_then(|c| c.video_chat.as_ref())
                        .map(|vc| vc.group_call_id);
                    if let (Some(call_id), Some(tracked)) =
                        (call_id, self.calls.active_group_call.as_mut())
                        && tracked.id == call_id
                    {
                        tracked.rtmp = Some(crate::calls::rtmp_start::RtmpInfo {
                            url,
                            key: stream_key,
                        });
                    }
                }
            }
            // Stream answers go to the driver's stream feeder before the
            // reducer (`connect::group_calls::stream`); one that still
            // lands here belongs to a feeder that is gone.
            CallsPayload::GroupCallStreams { .. } | CallsPayload::Data { .. } => {}
            // Phase C2f: `inviteGroupCallParticipant` answer. A success
            // clears any earlier invite error; the three failure
            // variants surface honestly via `group_call_error` (shown
            // on the group-call overlay).
            CallsPayload::InviteGroupCallParticipantResult(result) => {
                // One of "Add People"'s invitations: its toast tells.
                if let Some(results) = self.calls.invite_results_mut()
                    && let Some(pending) = pending
                    && results.owns(Some(pending.id))
                {
                    results.answered(pending.id, Some(result));
                } else if matches!(
                    pending.map(|p| p.purpose),
                    Some(RequestPurpose::Calls(
                        CallsPurpose::InviteGroupCallParticipant { .. }
                    ))
                ) {
                    self.calls.group_call_error = match result {
                        InviteGroupCallParticipantResult::Success { .. } => None,
                        InviteGroupCallParticipantResult::UserPrivacyRestricted => Some(
                            "Couldn't invite: that user restricts group-call invitations."
                                .to_string(),
                        ),
                        InviteGroupCallParticipantResult::UserAlreadyParticipant => {
                            Some("That user is already in the voice chat.".to_string())
                        }
                        InviteGroupCallParticipantResult::UserWasBanned => {
                            Some("That user was banned from the voice chat.".to_string())
                        }
                    };
                }
            }
            CallsPayload::CallPacketRecoveryModel { version, file } => {
                let effective = if file.usable_path().is_none()
                    && let Some(known) = self.media.files.get(&file.id.0)
                    && known.usable_path().is_some()
                {
                    known.clone()
                } else {
                    file.clone()
                };
                if self
                    .calls
                    .packet_recovery_model
                    .apply_model(extra, version, &effective)
                {
                    self.remember_files(std::slice::from_ref(&file));
                }
            }
        }
    }
}
