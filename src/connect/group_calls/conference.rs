//! Connect driver: conference calls, the end-to-end encrypted group calls
//! that aren't bound to a chat (docs/decisions/tgcalls-conference-calls.md).
//! One is joined from a `messageGroupCall` invitation or a call link, or
//! created by "Add people" in a 1:1 call, which then ends with the
//! conference's link (tdesktop `startOrJoinConferenceCall`).
use super::*;
use crate::state::{
    ActiveGroupCall, ConferenceInput, ConferenceInviteResults, ConferenceOrigin, ConferenceUpgrade,
    GroupCallRejoin,
};
use crate::telegram::envelope::{CallState, CallsPayload, Envelope, EnvelopePayload};
use crate::telegram::group_call_crypto::GroupCallCrypto;
use crate::telegram::requests::{search_chats_on_server, search_public_chats};
use std::sync::Arc;

/// The engine key of a conference call whose join hasn't answered yet:
/// the call's id comes with the answer, and the instance is renamed then
/// (`CallEngine::rekey_group_call`). TDLib's group call ids are positive.
pub(crate) const PENDING_CONFERENCE_KEY: i32 = -1;

/// The engine key a conference call's instance is under.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ConferenceKey {
    /// The join is out as this request and unanswered: the instance waits
    /// under [`PENDING_CONFERENCE_KEY`], with its offer, until the answer
    /// (or error) of that very request names the call or ends the join.
    Joining(RequestId),
    /// The call's own id.
    Call(i32),
}

impl ConferenceKey {
    /// The key the engine knows the instance by.
    pub(crate) fn engine_key(self) -> i32 {
        match self {
            Self::Joining(_) => PENDING_CONFERENCE_KEY,
            Self::Call(id) => id,
        }
    }
}

/// A conference call's frame encryption and the engine key it is under.
pub(crate) struct ConferenceCrypto {
    pub(crate) key: ConferenceKey,
    pub(crate) crypto: Arc<GroupCallCrypto>,
}

pub(super) fn input_ref(input: ConferenceInput) -> InputGroupCallRef {
    match input {
        ConferenceInput::Link(link) => InputGroupCallRef::Link(link),
        ConferenceInput::Message {
            chat_id,
            message_id,
        } => InputGroupCallRef::Message {
            chat_id,
            message_id,
        },
    }
}

impl<S: JsonSender> ConnectDriver<S> {
    /// Accept a `messageGroupCall` invitation: `joinGroupCall` with
    /// `inputGroupCallMessage` ("Use joinGroupCall to accept the call",
    /// tdesktop `acceptConferenceInvite`).
    pub fn accept_group_call_invitation(
        &mut self,
        chat_id: i64,
        message_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        self.join_conference(
            ConferenceOrigin::Invitation {
                chat_id,
                message_id,
            },
            false,
        )
    }

    /// Join a conference call by its link (`internalLinkTypeGroupCall`).
    pub fn join_conference_link(&mut self, link: String) -> Result<RequestId, ConnectSendError> {
        self.join_conference(ConferenceOrigin::Link { link }, false)
    }

    /// "Add people" in an established 1:1 call: a new conference call is
    /// created with you in it; once it has its link the 1:1 call ends
    /// with it, so the other side follows, and `invite` are invited (or
    /// the link is shown, `share_link`). tdesktop toasts "wait until the
    /// call is established" before then, and offers "Add people" only
    /// when the other side's app takes conference calls.
    pub fn upgrade_call_to_conference(
        &mut self,
        invite: Vec<i64>,
        share_link: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let upgrade = match &self.session.calls.active_call {
            Some(call)
                if matches!(call.state(), CallState::Ready(_))
                    && call
                        .ready_params()
                        .is_some_and(|ready| ready.is_group_call_supported) =>
            {
                ConferenceUpgrade {
                    call_id: call.id,
                    peer_user_id: call.user_id,
                    is_video: call.is_video,
                    invite: invite
                        .into_iter()
                        .filter(|user_id| *user_id != call.user_id)
                        .collect(),
                    share_link,
                }
            }
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        let muted = self
            .session
            .calls
            .active_call
            .as_ref()
            .is_some_and(|call| call.muted);
        self.join_conference(
            ConferenceOrigin::Create {
                upgrade: Some(upgrade),
            },
            muted,
        )
    }

    /// `joinGroupCall` or `createGroupCall` for a conference call. The
    /// engine instance is made first, under [`PENDING_CONFERENCE_KEY`], so
    /// the request goes out with its tgcalls offer when that lands. Refused without an engine
    /// (no media would flow), while another join is in flight, while you
    /// are in a group call, and during a 1:1 call unless it is the one
    /// being taken into the conference. A conference whose rejoins are
    /// spent (or whose transport failed) is dead and gives way to the new
    /// join, as a call only looked at does.
    fn join_conference(
        &mut self,
        origin: ConferenceOrigin,
        muted: bool,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.ensure_call_engine() {
            return Err(ConnectSendError::CallsUnavailable);
        }
        if self.session.calls.pending_conference.is_some()
            || self
                .session
                .calls
                .active_group_call
                .as_ref()
                .is_some_and(|call| {
                    (call.is_joined || call.is_conference()) && !conference_dead(call)
                })
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let migrating = match &origin {
            ConferenceOrigin::Create {
                upgrade: Some(upgrade),
            } => Some(upgrade.call_id),
            _ => None,
        };
        let in_call = self.session.calls.active_call.as_ref().is_some_and(|call| {
            !matches!(
                call.state(),
                CallState::HangingUp | CallState::Discarded { .. } | CallState::Error { .. }
            )
        });
        let active_call = self.session.calls.active_call.as_ref().map(|call| call.id);
        if in_call && (migrating.is_none() || migrating != active_call) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let Some(link) = self.sender.crypto_link() else {
            return Err(ConnectSendError::CallsUnavailable);
        };
        // A call only looked at, or a dead conference, gives way
        // (tdesktop's single current call).
        // A dead conference TDLib still counts as joined is left there too.
        if self
            .session
            .calls
            .active_group_call
            .as_ref()
            .is_some_and(|call| call.is_joined)
        {
            // Only a step before the new join: its `ok` must not clear the
            // new call when both are the same conference.
            if let Ok(leave) = self.leave_group_call() {
                self.session.requests.take(leave);
            }
        }
        if self.session.calls.active_group_call.is_some() {
            self.drop_group_call_locally();
        }
        // Another conference takes over from a ringing invitation; the one
        // being accepted stays until its join goes out.
        let accepting = match &origin {
            ConferenceOrigin::Invitation {
                chat_id,
                message_id,
            } => Some((*chat_id, *message_id)),
            _ => None,
        };
        self.decline_ringing_invite(accepting);
        self.forget_conference_crypto();
        let crypto = Arc::new(GroupCallCrypto::new(link));
        let extra = self.session.request(RequestPurpose::JoinConference, None);
        self.conference_crypto = Some(ConferenceCrypto {
            key: ConferenceKey::Joining(extra),
            crypto: crypto.clone(),
        });
        self.session.begin_conference(extra, origin, muted);
        let started = self.start_conference_instance(PENDING_CONFERENCE_KEY, crypto);
        self.wait_for_offer(
            GroupOfferKey::Call(PENDING_CONFERENCE_KEY),
            extra,
            OfferSend::Conference,
            started,
        );
        Ok(extra)
    }

    /// A conference call never starts with the camera on (tdesktop joins
    /// it with the 1:1 call's camera; Quill turns it on from the panel).
    fn start_conference_instance(
        &mut self,
        key: i32,
        crypto: Arc<GroupCallCrypto>,
    ) -> Result<(), crate::calls::engine::EngineError> {
        let Some(engine) = self.call_engine.as_deref_mut() else {
            return Err(crate::calls::engine::EngineError::Unavailable);
        };
        let crypto: Arc<dyn crate::calls::engine::FrameCrypto> = crypto;
        engine.create_conference_call(key, crypto)
    }

    /// A conference rejoin (`need_rejoin`): a fresh instance under the
    /// call's id, joined by its link (or how it was first reached).
    pub(super) fn start_conference_rejoin(
        &mut self,
        extra: RequestId,
        group_call_id: i32,
        send: OfferSend,
    ) {
        let crypto = match &self.conference_crypto {
            Some(known) if known.key == ConferenceKey::Call(group_call_id) => known.crypto.clone(),
            _ => {
                let link = self
                    .sender
                    .crypto_link()
                    .unwrap_or_else(|| Arc::new(crate::telegram::group_call_crypto::RefusingLink));
                let crypto = Arc::new(GroupCallCrypto::new(link));
                crypto.bind(group_call_id);
                self.conference_crypto = Some(ConferenceCrypto {
                    key: ConferenceKey::Call(group_call_id),
                    crypto: crypto.clone(),
                });
                crypto
            }
        };
        let started = self.start_conference_instance(group_call_id, crypto);
        self.wait_for_offer(GroupOfferKey::Call(group_call_id), extra, send, started);
    }

    /// Before the reducer sees it: the answer to a conference join names
    /// the call, so the engine instance takes its id and frames start
    /// being encrypted for it (tdesktop `setCallId`). A refused join drops
    /// the instance.
    pub(crate) fn note_conference_answer(&mut self, envelope: &Envelope) {
        let Some(extra) = envelope.extra else {
            return;
        };
        // The join the driver's own stage waits for: an answer of another
        // request (an earlier join, a rejoin) leaves it alone.
        let ours = self
            .conference_crypto
            .as_ref()
            .is_some_and(|known| known.key == ConferenceKey::Joining(extra));
        if !ours {
            return;
        }
        match &envelope.payload {
            EnvelopePayload::Calls(CallsPayload::GroupCallInfo { group_call_id, .. }) => {
                let group_call_id = *group_call_id;
                if let Some(engine) = self.call_engine.as_deref_mut()
                    && let Err(err) = engine.rekey_group_call(PENDING_CONFERENCE_KEY, group_call_id)
                {
                    eprintln!("quill: conference call instance not renamed: {err}");
                }
                if let Some(known) = self.conference_crypto.as_mut()
                    && known.key == ConferenceKey::Joining(extra)
                {
                    known.key = ConferenceKey::Call(group_call_id);
                    known.crypto.bind(group_call_id);
                }
            }
            EnvelopePayload::Error(_) => {
                self.forget_conference_crypto();
                if let Some(engine) = self.call_engine.as_deref_mut() {
                    let _ = engine.leave_group_call(PENDING_CONFERENCE_KEY);
                }
            }
            _ => {}
        }
    }

    /// The call `group_call_id` is over here: frames still in flight are
    /// dropped (tdesktop `clearCallId`).
    pub(super) fn forget_conference_call(&mut self, group_call_id: i32) {
        if self
            .conference_crypto
            .as_ref()
            .is_some_and(|known| known.key == ConferenceKey::Call(group_call_id))
        {
            self.forget_conference_crypto();
        }
    }

    /// A join that did not reach a call (its offer failed): the session's
    /// pending join and the driver's crypto, offer and instance go in one
    /// step.
    pub(crate) fn abandon_conference_join(&mut self) {
        self.session.calls.pending_conference = None;
        self.forget_conference_crypto();
    }

    /// Unbinds the crypto (waking every frame waiting on TDLib), then
    /// drops a join's instance still under the provisional key.
    pub(super) fn forget_conference_crypto(&mut self) {
        if let Some(known) = self.conference_crypto.take() {
            known.crypto.unbind();
            if matches!(known.key, ConferenceKey::Joining(_)) {
                let engine_key = known.key.engine_key();
                self.drop_group_offers(engine_key);
                if let Some(engine) = self.call_engine.as_deref_mut() {
                    let _ = engine.leave_group_call(engine_key);
                }
            }
        }
    }

    /// Who sends each audio ssrc, for the engine's decryption.
    pub(super) fn sync_conference_ssrc_owners(&mut self, group_call_id: i32) {
        let owners = match self.session.calls.group_call(group_call_id) {
            Some(call) if call.is_conference() => {
                let inputs = (call.participants.revision(), call.loaded_all_participants);
                let seen = self.group_seen.entry(group_call_id).or_default();
                if seen.ssrc_owners == Some(inputs) {
                    return;
                }
                seen.ssrc_owners = Some(inputs);
                crate::calls::engine::conference_ssrc_owners(
                    &call.participants,
                    call.loaded_all_participants,
                )
            }
            _ => return,
        };
        if let Some(engine) = self.call_engine.as_deref_mut() {
            engine.set_group_ssrc_owners(group_call_id, &owners);
        }
    }

    /// An invitation that came in while you were in a call, or too old to
    /// ring, or rang out unanswered, is declined (tdesktop
    /// `declineIncomingConferenceInvites`).
    pub(crate) fn send_conference_declines(&mut self) {
        for (chat_id, message_id) in
            std::mem::take(&mut self.session.calls.conference_invite_declines)
        {
            let _ = self.decline_group_call_invitation(chat_id.0, message_id.0);
        }
    }

    /// After every update: a conference made from a 1:1 call, once it has
    /// its link, ends the 1:1 call with it and invites the people picked
    /// (tdesktop `startedConferenceReady`: `finishConferenceInvitations`,
    /// then `destroyCurrentCall` with the slug). The other side, told by
    /// `callDiscardReasonUpgradeToGroupCall`, joins by the link
    /// (`finishByMigration`).
    pub(crate) fn maybe_continue_conference(&mut self) -> Result<(), ConnectSendError> {
        self.send_conference_declines();
        // Following the other side into its conference: a join that
        // can't go out, or fails later (`error.rs`), ends the 1:1 call as
        // failed, with its end screen (tdesktop `finishByMigration`).
        if let Some(upgrade) = self.session.calls.call_upgrade.take() {
            let joined = self.join_conference(
                ConferenceOrigin::Link {
                    link: upgrade.invite_link,
                },
                upgrade.muted,
            );
            match joined {
                Ok(_) => {
                    if let Some(pending) = self.session.calls.pending_conference.as_mut() {
                        pending.follows = Some(upgrade.ended);
                    }
                }
                Err(_) => self.session.conference_follow_failed(upgrade.ended),
            }
        }
        if let Some(result) = self.leave_failed_handover() {
            return result;
        }
        let ready = self
            .session
            .calls
            .active_group_call
            .as_ref()
            .filter(|call| !call.invite_link.is_empty())
            .and_then(|call| {
                let upgrade = call.conference.as_ref()?.upgrade()?.clone();
                Some((call.id, call.invite_link.clone(), upgrade))
            });
        let Some((group_call_id, invite_link, upgrade)) = ready else {
            return Ok(());
        };
        if let Some(conference) = self
            .session
            .calls
            .active_group_call
            .as_mut()
            .and_then(|call| call.conference.as_mut())
        {
            let from = upgrade.call_id;
            conference.stage = if upgrade.share_link && upgrade.invite.is_empty() {
                crate::state::ConferenceStage::SharingLink { from }
            } else {
                crate::state::ConferenceStage::Upgraded { from }
            };
        }
        let mut result = Ok(());
        let mut invites = ConferenceInviteResults::default();
        for user_id in &upgrade.invite {
            match self.invite_group_call_participant(*user_id) {
                Ok(request) => invites.sent(request, *user_id),
                Err(err) => {
                    invites.failed.push(*user_id);
                    result = Err(err);
                }
            }
        }
        if !upgrade.invite.is_empty()
            && let Some(call) = self.session.calls.group_call_mut(group_call_id)
        {
            call.invite_results = Some(invites.for_call(group_call_id));
        }
        let still_in_call = self
            .session
            .calls
            .active_call
            .as_ref()
            .is_some_and(|call| call.id == upgrade.call_id);
        if still_in_call && let Err(err) = self.discard_call_with_link(&invite_link) {
            result = Err(err);
        }
        result
    }
}

impl<S: JsonSender> ConnectDriver<S> {
    /// A conference made from a 1:1 call whose `getGroupCall` failed, was
    /// lost or answered with no link (`ConferenceStage::HandoverFailed`)
    /// never gets its link: it leaves the handover (the invites
    /// count as failed), and the 1:1 call ends instead of staying up for a
    /// link that will not come. `None` when no handover failed.
    fn leave_failed_handover(&mut self) -> Option<Result<(), ConnectSendError>> {
        let (group_call_id, upgrade) =
            self.session
                .calls
                .active_group_call
                .as_ref()
                .and_then(|call| {
                    Some((call.id, call.conference.as_ref()?.failed_upgrade()?.clone()))
                })?;
        if let Some(conference) = self
            .session
            .calls
            .active_group_call
            .as_mut()
            .and_then(|call| call.conference.as_mut())
        {
            conference.stage = crate::state::ConferenceStage::Upgraded {
                from: upgrade.call_id,
            };
        }
        if !upgrade.invite.is_empty()
            && let Some(call) = self.session.calls.active_group_call.as_mut()
        {
            call.invite_results = Some(ConferenceInviteResults::all_failed(
                group_call_id,
                upgrade.invite.clone(),
            ));
        }
        let still_in_call = self
            .session
            .calls
            .active_call
            .as_ref()
            .is_some_and(|call| call.id == upgrade.call_id);
        if still_in_call {
            return Some(self.discard_call_with_link("").map(|_| ()));
        }
        Some(Ok(()))
    }
}

/// People asked of `searchChatsOnServer` (tdesktop `SearchPeopleLimit`).
const ADD_PEOPLE_SEARCH_LIMIT: i32 = 5;

impl<S: JsonSender> ConnectDriver<S> {
    /// The "Add People" box's query changed: the server's people for it
    /// (tdesktop `PeerListGlobalSearchController`, whose `contacts.search`
    /// TDLib splits into `searchChatsOnServer` and `searchPublicChats`).
    /// The contacts are filtered locally (`Session::add_people_view`). An
    /// empty query clears the search; answers of an older query are
    /// dropped by the reducer.
    pub fn search_add_people(&mut self, query: &str) -> Result<(), ConnectSendError> {
        let query = query.trim();
        if query.is_empty() {
            self.session.calls.add_people_search.clear();
            return Ok(());
        }
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self.session.calls.add_people_search.query() == query {
            return Ok(());
        }
        let mine = self
            .session
            .request(RequestPurpose::SearchAddPeopleOnServer, None);
        let public = self
            .session
            .request(RequestPurpose::SearchAddPeoplePublic, None);
        self.session
            .calls
            .add_people_search
            .begin(query, mine, public);
        let result = self
            .sender
            .send_json(&search_chats_on_server(
                mine,
                query,
                ADD_PEOPLE_SEARCH_LIMIT,
            ))
            .and_then(|()| self.sender.send_json(&search_public_chats(public, query)));
        if result.is_err() {
            self.session.requests.take(mine);
            self.session.requests.take(public);
            self.session.calls.add_people_search.clear();
        }
        result
    }
}

/// A conference that no longer carries the call: its rejoins are spent.
/// A recorded `transport_error` alone is not enough: a failed screen
/// share or mute leaves a working call.
fn conference_dead(call: &ActiveGroupCall) -> bool {
    call.is_conference() && call.rejoin == GroupCallRejoin::GaveUp
}
