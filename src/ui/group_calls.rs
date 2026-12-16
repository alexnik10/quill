//! group call state + actions.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::group_call_state::CallBox;
use super::group_call_stream_layout::StreamJoinIntent;
use super::*;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr, tr_with};
use quill::telegram::envelope::MessageSender;

impl QuillApp {
    /// Phase C3a: header voice-chat affordance — join a live voice chat,
    /// or start one for a group/channel with none.
    pub(super) fn start_or_join_video_chat(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Without the call library nothing would play or send: say so, as
        // a 1:1 call does, instead of joining a silent call.
        if self.refuse_without_call_engine(cx) {
            return;
        }
        let group_call_id = self
            .session()
            .and_then(|s| s.chats.get(&chat_id.0))
            .and_then(|c| c.video_chat.clone())
            .map(|vc| vc.group_call_id);
        if let Some(group_call_id) = group_call_id {
            // A live stream joins in its window once it is tracked.
            self.note_stream_join_intent(StreamJoinIntent::Call(group_call_id));
            if let Some(live) = self.live.as_mut() {
                let note = match live.driver.fetch_group_call(group_call_id) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_JOINING_VOICE_CHAT)),
                    Err(_) => {
                        // Nothing was asked for, so nothing will track the
                        // call: the wish must not join it later.
                        self.group_call_screen.clear_stream_wish();
                        StatusNote::error(tr(keys::Q_AV_COULDNT_REACH_THE_VOICE_CHAT))
                    }
                };
                self.screen
                    .connection
                    .set_note_for(&self.screen.windows, note);
            } else if let Some(session) = self.demo_session.as_mut() {
                // Screenshot demo: no live TDLib — the fixture already
                // tracks the call; just surface the overlay.
                let _ = session;
                self.set_note(StatusNote::silent(tr(
                    keys::Q_AV_SCREENSHOT_DEMO_VOICE_CHAT_NO,
                )));
            }
        } else {
            // No call yet: tdesktop's create confirmation (`Context::Create`
            // in `startOrJoinGroupCall`).
            self.begin_group_call_create(
                chat_id,
                quill::calls::group_call_create::CreateKind::Now,
                window,
                cx,
            );
        }
        cx.notify();
    }

    /// Phase C3a: join the tracked voice chat.
    pub(super) fn join_active_group_call(&mut self, cx: &mut Context<Self>) {
        self.send_group_call_join();
        cx.notify();
    }

    /// Send the join for the tracked call, and the request that carries it.
    /// `None` when it could not be sent (no call, a 1:1 call is on, the
    /// connection refused it).
    pub(super) fn send_group_call_join(&mut self) -> Option<super::group_call_state::JoinSent> {
        let id = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .map(|c| c.id);
        let Some(id) = id else {
            self.set_note(StatusNote::silent(tr(keys::Q_AV_NO_VOICE_CHAT_TO_JOIN)));
            return None;
        };
        // Group video chats join with the microphone muted by default
        // (matching tdesktop's `MuteState::Muted`).
        if let Some(live) = self.live.as_mut() {
            // The join carries the mute: the tracked mark follows it once the
            // join goes out, and a join that never leaves (refused, or its
            // offer failing) leaves the call as it was.
            let result = live.driver.join_video_chat_with(id, true);
            let sent = result
                .as_ref()
                .ok()
                .map(|request| super::group_call_state::JoinSent::Request(*request));
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_AV_JOINING_VOICE_CHAT)),
                Err(err) => {
                    super::calls::join_error_note(err, keys::Q_AV_COULDNT_JOIN_THE_VOICE_CHAT)
                }
            });
            sent
        } else if let Some(session) = self.demo_session.as_mut() {
            // As the driver's join: it starts muted and without the last error.
            session.set_group_call_self_muted(true);
            if let Some(call) = session.calls.active_group_call.as_mut() {
                call.transport.clear_error();
                call.is_joined = true;
            }
            self.set_note(StatusNote::silent(tr(
                keys::Q_AV_SCREENSHOT_DEMO_VOICE_CHAT_NO,
            )));
            Some(super::group_call_state::JoinSent::Demo)
        } else {
            None
        }
    }

    /// Phase C3a: leave the tracked voice chat.
    pub(super) fn leave_active_group_call(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.leave_group_call();
            live.driver.drop_group_call_locally();
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_AV_LEFT_THE_VOICE_CHAT)),
                Err(_) => StatusNote::silent(tr(keys::Q_AV_LEFT_THE_VOICE_CHAT_LOCAL)),
            });
        } else if let Some(session) = self.demo_session.as_mut() {
            session.leave_group_call_local();
            self.set_note(StatusNote::silent(tr(
                keys::Q_AV_SCREENSHOT_DEMO_LEFT_THE_VOICE,
            )));
        }
        cx.notify();
    }

    /// Phase C3a: rejoin after `need_rejoin`.
    pub(super) fn rejoin_active_group_call(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.rejoin_group_call(true) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_REJOINING_VOICE_CHAT)),
                    Err(err) => {
                        super::calls::join_error_note(err, keys::Q_AV_COULDNT_REJOIN_THE_VOICE_CHAT)
                    }
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            session.clear_group_call_reconnecting();
            self.set_note(StatusNote::silent(tr(keys::Q_AV_SCREENSHOT_DEMO_REJOINED)));
        }
        cx.notify();
    }

    /// Toggle your microphone: the driver applies it to the engine and
    /// tells Telegram (`set_group_call_self_mute`).
    pub(super) fn toggle_group_call_self_mute(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.toggle_group_call_self_mute() {
                self.note_self_mute_failure(&err);
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            let muted = !session
                .calls
                .active_group_call
                .as_ref()
                .is_some_and(|c| c.is_muted_self);
            session.set_group_call_self_muted(muted);
        }
        cx.notify();
    }

    /// Phase C3a: raise/lower the self hand (live) or flip the demo
    /// fixture's participant flag.
    pub(super) fn toggle_group_call_self_hand(&mut self, raise: bool, cx: &mut Context<Self>) {
        let me = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .and_then(|c| {
                c.participants
                    .iter()
                    .find(|p| p.is_current_user)
                    .map(|p| p.participant_id)
            });
        let Some(me) = me else {
            cx.notify();
            return;
        };
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.toggle_group_call_participant_hand(me, raise) {
                    Ok(_) => {
                        if raise {
                            StatusNote::silent(tr(keys::Q_AV_HAND_RAISED))
                        } else {
                            StatusNote::silent(tr(keys::Q_AV_HAND_LOWERED))
                        }
                    }
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_CHANGE_THE_HAND_STATE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut()
            && let Some(call) = session.calls.active_group_call.as_mut()
            && let Some(p) = call
                .participants
                .edit()
                .iter_mut()
                .find(|p| p.participant_id == me)
        {
            p.is_hand_raised = raise;
        }
        cx.notify();
    }

    /// Phase C3a: `toggleGroupCallIsMyVideoEnabled` (live only). Phase
    /// C2g applies the flag to the native camera capture in the driver
    /// pump once the transport is connected.
    pub(super) fn toggle_group_call_video(&mut self, cx: &mut Context<Self>) {
        let turning_on = self.live.as_ref().is_some_and(|live| {
            live.driver
                .session
                .calls
                .active_group_call
                .as_ref()
                .is_some_and(|call| !call.my_video.is_enabled())
        });
        if turning_on {
            self.with_camera_access(Self::flip_group_call_video, cx);
        } else {
            self.flip_group_call_video(cx);
        }
    }

    fn flip_group_call_video(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let turning_on = live
                .driver
                .session
                .calls
                .active_group_call
                .as_ref()
                .is_some_and(|call| !call.my_video.is_enabled());
            // Others would see your camera as on with nothing sent.
            if turning_on && let Err(err) = live.driver.camera_to_turn_on() {
                self.set_note(super::calls::camera_toggle_note(Err(err), false));
                cx.notify();
                return;
            }
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.toggle_group_call_my_video() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_TOGGLING_VIDEO)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_TOGGLE_VIDEO)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_VIDEO_NEEDS_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// Phase C2g: start/stop group-call screen sharing (live only).
    /// The driver runs the presentation handshake
    /// (the engine's presentation payload + `startGroupCallScreenSharing`);
    /// stopping pairs `endGroupCallScreenSharing` with the engine's stop.
    ///
    /// Where Quill captures the screen itself, starting opens the chooser
    /// first (tdesktop `chooseShareScreenSource`); the menu's Stop Sharing
    /// stops at once.
    pub(super) fn toggle_group_call_screen_share(&mut self, cx: &mut Context<Self>) {
        let sharing = self
            .session()
            .and_then(|session| session.calls.active_group_call.as_ref())
            .is_some_and(|call| call.screen_share.is_on());
        if !sharing && self.open_screen_chooser(super::screen_share_state::ScreenFor::Group, cx) {
            return;
        }
        self.share_group_call_screen(cx);
    }

    /// Start or stop sharing the screen in the voice chat (the driver
    /// toggles).
    pub(super) fn share_group_call_screen(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.toggle_group_call_screen_share() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_TOGGLING_SCREEN_SHARING)),
                    Err(_) => {
                        if live.driver.group_call_screen_source_available() {
                            StatusNote::error(tr(keys::Q_AV_COULDNT_TOGGLE_SCREEN_SHARING))
                        } else {
                            StatusNote::silent(tr(keys::Q_AV_NO_SCREEN_SOURCE_AVAILABLE))
                        }
                    }
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_SCREEN_SHARING_NEEDS_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C3a: mute/unmute a participant for all users (admin).
    pub(super) fn toggle_group_call_participant_muted(
        &mut self,
        sender: MessageSender,
        mute: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .toggle_group_call_participant_muted(sender, mute)
                {
                    Ok(_) => {
                        if mute {
                            StatusNote::silent(tr(keys::Q_AV_MUTING_PARTICIPANT))
                        } else {
                            StatusNote::silent(tr(keys::Q_AV_UNMUTING_PARTICIPANT))
                        }
                    }
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_CHANGE_THE_PARTICIPANT_MUTE)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_PARTICIPANT_MUTE_NEEDS_A_LIVE,
            )));
        }
        cx.notify();
    }

    /// Phase C3a: lower a participant's raised hand (admin).
    pub(super) fn toggle_group_call_participant_hand(
        &mut self,
        sender: MessageSender,
        raise: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .toggle_group_call_participant_hand(sender, raise)
                {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_HAND_STATE_SENT)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_CHANGE_THE_HAND_STATE)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_HAND_CONTROLS_NEED_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C2f: open the invite picker; fetch contacts first when
    /// the cache is empty.
    pub(super) fn open_group_call_invite(&mut self, cx: &mut Context<Self>) {
        if self.group_call_needs_unlock(cx) {
            return;
        }
        // Without a tracked call there is nothing to invite to.
        if !self.open_call_box(CallBox::Invite) {
            return;
        }
        if let Some(live) = self.live.as_mut()
            && live.driver.session.users_state.contacts.data().is_none()
        {
            let _ = live.driver.fetch_contacts();
        }
        cx.notify();
    }

    /// Retry on the invite picker's failed contacts line.
    pub(super) fn retry_group_call_contacts(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.fetch_contacts();
        }
        cx.notify();
    }

    /// Phase C2f: `inviteGroupCallParticipant` for a picked contact.
    /// The `InviteGroupCallParticipantResult` answer lands in
    /// `group_call_error` (shown on the overlay) when it is not a
    /// success.
    pub(super) fn invite_group_call_participant(&mut self, user_id: i64, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.invite_group_call_participant(user_id) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_INVITATION_SENT)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_INVITE_TO_THE_VOICE)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_AV_SCREENSHOT_DEMO_INVITATION_SENT_INJECTED,
            )));
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_INVITES_NEED_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// Phase C2f: `banGroupCallParticipants` for one participant
    /// (owner-gated by the driver on `groupCall.is_owned`).
    pub(super) fn ban_group_call_participant(&mut self, user_id: i64, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.ban_group_call_participant(user_id) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_BANNING_PARTICIPANT)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_BAN_THE_PARTICIPANT)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_AV_SCREENSHOT_DEMO_PARTICIPANT_BANNED_INJECTED,
            )));
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_BAN_NEEDS_A_LIVE_CONNECTION)));
        }
        cx.notify();
    }

    /// Phase C2f: `setGroupCallParticipantVolumeLevel`, stepped by
    /// `delta` (hundreds of percents) from the participant's current
    /// level.
    pub(super) fn adjust_group_call_participant_volume(
        &mut self,
        sender: MessageSender,
        delta: i32,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .and_then(|call| {
                call.participants
                    .iter()
                    .find(|p| p.participant_id == sender)
            })
            .map(|p| p.volume_level)
            .unwrap_or(10000);
        let level = current.saturating_add(delta).clamp(1, 20000);
        self.set_group_call_participant_volume(sender, level, cx);
    }

    /// `setGroupCallParticipantVolumeLevel` to `level` (1 to 20000,
    /// 10000 being 100 %): the stage's slider and the menu's steps.
    pub(super) fn set_group_call_participant_volume(
        &mut self,
        sender: MessageSender,
        level: i32,
        cx: &mut Context<Self>,
    ) -> Option<quill::ids::RequestId> {
        let level = level.clamp(1, 20000);
        let mut sent = None;
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.set_group_call_participant_volume(sender, level) {
                    Ok(request) => {
                        sent = Some(request);
                        StatusNote::silent(tr_with(
                            keys::Q_AV_VOLUME,
                            &[("level_100", &(level / 100).to_string())],
                        ))
                    }
                    Err(_) => {
                        StatusNote::error(tr(keys::Q_AV_COULDNT_CHANGE_THE_PARTICIPANT_VOLUME))
                    }
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr_with(
                keys::Q_AV_SCREENSHOT_DEMO_VOLUME_INJECTED_NO,
                &[("level_100", &(level / 100).to_string())],
            )));
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_VOLUME_NEEDS_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
        sent
    }

    /// Phase C2f: accept a `messageGroupCall` invitation via
    /// `joinGroupCall` (schema 1.8.67, line 5288).
    pub(super) fn accept_group_call_invitation(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        // A join already on its way: the press is a repeat, not a new ask.
        if self
            .session()
            .is_some_and(|s| s.calls.pending_conference.is_some())
        {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .accept_group_call_invitation(chat_id.0, message_id.0)
                {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_JOINING_VOICE_CHAT)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_JOIN_THE_VOICE_CHAT)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_AV_SCREENSHOT_DEMO_INVITATION_ACCEPTED_INJECTED,
            )));
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_VOICE_CHATS_NEED_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C2f: decline a `messageGroupCall` invitation via
    /// `declineGroupCallInvitation`.
    pub(super) fn decline_group_call_invitation(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .decline_group_call_invitation(chat_id.0, message_id.0)
                {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_INVITATION_DECLINED)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_DECLINE_THE_INVITATION)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_AV_SCREENSHOT_DEMO_INVITATION_DECLINED_INJECTED,
            )));
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_VOICE_CHATS_NEED_A_LIVE)));
        }
        cx.notify();
    }

    /// Slice G1: dismiss the member-action error line on the
    /// member-management dialog.
    pub(super) fn dismiss_member_action_error(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver
                .session
                .groups
                .dismiss_member_action_error(chat_id.0);
        } else if let Some(session) = self.demo_session.as_mut() {
            session.groups.dismiss_member_action_error(chat_id.0);
        }
        cx.notify();
    }

    /// Phase C2f: dismiss the group-call error line on the overlay.
    pub(super) fn dismiss_group_call_error(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.session.calls.group_call_error = None;
        } else if let Some(session) = self.demo_session.as_mut() {
            session.calls.group_call_error = None;
        }
        cx.notify();
    }

    /// Phase C3a: `endGroupCall` (admin).
    pub(super) fn end_active_group_call(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.end_group_call() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_ENDING_VOICE_CHAT)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_END_THE_VOICE_CHAT)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            session.leave_group_call_local();
            self.set_note(StatusNote::silent(tr(keys::Q_AV_ENDING_VOICE_CHAT)));
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_ENDING_NEEDS_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// Leave button in the group call window: managers get the leave/end
    /// confirmation box (`LeaveBox` with `discardChecked = false`); other
    /// participants leave directly.
    pub(super) fn group_call_leave_clicked(&mut self, cx: &mut Context<Self>) {
        let Some((joined, can_end)) = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .map(|c| {
                (
                    c.is_joined,
                    c.can_be_managed || (c.is_conference() && c.is_owned),
                )
            })
        else {
            return;
        };
        if !joined {
            self.close_group_call_window(cx);
        } else if can_end {
            self.open_call_box(super::group_call_state::CallBox::Leave { end: false });
            cx.notify();
        } else {
            self.leave_active_group_call(cx);
        }
    }

    /// Open the leave/end confirmation box with "End video chat" pre-checked.
    pub(super) fn open_group_call_end_dialog(&mut self, cx: &mut Context<Self>) {
        let can_end = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .is_some_and(|c| c.can_be_managed || (c.is_conference() && c.is_owned));
        if !can_end {
            return;
        }
        self.open_call_box(super::group_call_state::CallBox::Leave { end: true });
        cx.notify();
    }

    /// Phase C3a: `toggleVideoChatMuteNewParticipants`.
    pub(super) fn toggle_video_chat_mute_new(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.toggle_video_chat_mute_new() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_TOGGLING_MUTE_NEW)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_TOGGLE_MUTE_NEW)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_MUTE_NEW_NEEDS_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C3a: `loadGroupCallParticipants` — page more participants.
    pub(super) fn load_more_group_call_participants(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.load_more_group_call_participants();
        }
        cx.notify();
    }

    /// Phase C3a: open the voice-chat rename dialog (`setVideoChatTitle`).
    pub(super) fn open_group_call_title_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A box over the call window waits for no one under the lock
        // (`calls::lock_layers`).
        if self.refused_while_locked() {
            return;
        }
        let current = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .map(|c| c.title.clone())
            .unwrap_or_default();
        let dialog = GroupCallTitleDialog::new(window, cx, &current);
        self.open_call_box(CallBox::Rename(dialog));
        cx.notify();
    }

    pub(super) fn close_group_call_title_dialog(&mut self, cx: &mut Context<Self>) {
        if self.title_dialog().is_some() {
            self.close_call_box();
        }
        cx.notify();
    }

    pub(super) fn save_group_call_title(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.take_title_dialog() else {
            return;
        };
        let title = dialog.title_input.read(cx).value().to_string();
        if let Some(live) = self.live.as_mut() {
            let note = match live.driver.set_video_chat_title(title) {
                Ok(_) => StatusNote::silent(tr(keys::Q_AV_RENAMING_VOICE_CHAT)),
                Err(_) => {
                    // Not sent: the box stays with the typed title.
                    self.open_call_box(CallBox::Rename(dialog));
                    StatusNote::error(tr(keys::Q_AV_COULDNT_RENAME_THE_VOICE_CHAT))
                }
            };
            self.screen
                .connection
                .set_note_for(&self.screen.windows, note);
        } else {
            self.open_call_box(CallBox::Rename(dialog));
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_RENAMING_NEEDS_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// Phase C2h: revoke the video-chat invite link
    /// (`revokeGroupCallInviteLink`); the cached link clears on `ok`.
    pub(super) fn revoke_group_call_invite_link(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.revoke_video_chat_invite_link() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_REVOKING_INVITE_LINK)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_REVOKE_THE_INVITE_LINK)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_INVITE_LINKS_NEED_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C2h: toggle group-call recording
    /// (`startGroupCallRecording` / `endGroupCallRecording`); the
    /// `record_duration` indicator refreshes via `updateGroupCall`.
    pub(super) fn toggle_group_call_recording(&mut self, cx: &mut Context<Self>) {
        let recording = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .is_some_and(|c| c.record_duration > 0);
        let title = self
            .session()
            .and_then(|s| s.calls.active_group_call.as_ref())
            .map(|c| c.title.clone())
            .unwrap_or_default();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                if recording {
                    match live.driver.stop_group_call_recording() {
                        Ok(_) => StatusNote::silent(tr(keys::Q_AV_STOPPING_THE_RECORDING)),
                        Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_STOP_THE_RECORDING)),
                    }
                } else {
                    match live.driver.start_group_call_recording(title, true) {
                        Ok(_) => StatusNote::silent(tr(keys::Q_AV_STARTING_THE_RECORDING)),
                        Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_START_THE_RECORDING)),
                    }
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_RECORDING_NEEDS_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// Phase C2h: `startScheduledVideoChat` — start the tracked
    /// scheduled video chat now (admins only; driver-gated on
    /// `can_be_managed`). Failures surface via the group-call error
    /// line on the card.
    pub(super) fn start_scheduled_video_chat(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.start_scheduled_video_chat() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_STARTING_THE_VIDEO_CHAT)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_START_THE_VIDEO_CHAT)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_START_NOW_NEEDS_A_LIVE)));
        }
        cx.notify();
    }

    /// `toggleVideoChatEnabledStartNotification` (:14282) — "notify me
    /// when this scheduled video chat starts". The driver flips the
    /// tracked `enabled_start_notification` flag; the honest value
    /// arrives back as `updateGroupCall`.
    pub(super) fn toggle_video_chat_start_notification(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.toggle_video_chat_start_notification() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_UPDATING_YOUR_START_NOTIFICATION)),
                    Err(_) => {
                        StatusNote::error(tr(keys::Q_AV_COULDNT_UPDATE_THE_START_NOTIFICATION))
                    }
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_NOTIFY_ME_NEEDS_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C2h: `getVideoChatRtmpUrl` — fetch the RTMP URL + key.
    pub(super) fn fetch_video_chat_rtmp_url(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.fetch_video_chat_rtmp_url() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_FETCHING_THE_STREAM_KEY)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_FETCH_THE_STREAM_KEY)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_STREAM_KEYS_NEED_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C2h: `replaceVideoChatRtmpUrl` — regenerate URL + key
    /// (owner only).
    pub(super) fn replace_video_chat_rtmp_url(&mut self, cx: &mut Context<Self>) {
        // A box over the call window waits for no one under the lock
        // (`calls::lock_layers`).
        if self.refused_while_locked() {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.replace_video_chat_rtmp_url() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_REGENERATING_THE_STREAM_KEY)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_REGENERATE_THE_STREAM_KEY)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_STREAM_KEYS_NEED_A_LIVE)));
        }
        cx.notify();
    }

    /// Phase C2h: copy the RTMP URL or stream key.
    pub(super) fn copy_rtmp_value(
        &mut self,
        copied: quill::lang::Key,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        // A box over the call window waits for no one under the lock
        // (`calls::lock_layers`).
        if self.refused_while_locked() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
        self.set_note(StatusNote::info(tr(copied)));
        cx.notify();
    }

    /// Make the tracked call's composer when its view has none. The view is
    /// the call's (`sync_group_call_boxes` replaces it whole), so the unsent
    /// text of one call is never sent to the next.
    pub(super) fn sync_group_call_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let submit_on_enter = self.chat_prefs.send_key_mode == quill::composer::SendKeyMode::Enter;
        let Some(view) = self.call_view_mut() else {
            return;
        };
        if view.composer.is_some() {
            return;
        }
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::Q_AV_MESSAGE_THE_VOICE_CHAT))
                .auto_grow(1, 3)
                .submit_on_enter(submit_on_enter)
        });
        // The composer outlives the window it was made in (a reopened call
        // window shows it again), so Enter finds the call window at hand.
        cx.subscribe(&composer, |this, state, event: &InputEvent, cx| {
            let InputEvent::PressEnter { secondary, shift } = event else {
                return;
            };
            let (secondary, shift) = (*secondary, *shift);
            let Some(handle) = this.group_call.window.handle() else {
                return;
            };
            let state = state.clone();
            let app = cx.weak_entity();
            // screen-scope: the composer is the on-screen account's tracked call's;
            // the closure sends only while it is still that call's composer.
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |this, cx| {
                        if this.call_view().and_then(|view| view.composer.as_ref()) != Some(&state)
                        {
                            return;
                        }
                        let marked =
                            state.update(cx, |input, cx| input.marked_text_range(window, cx));
                        if quill::composer::should_send_on_enter(
                            quill::composer::enter_event_from_kit(shift, secondary, marked),
                            this.chat_prefs.send_key_mode,
                        ) {
                            this.send_group_call_message(window, cx);
                        }
                    });
                });
            });
        })
        .detach();
        if let Some(view) = self.call_view_mut() {
            view.composer = Some(composer);
        }
    }

    /// Phase C2h: send the in-call chat composer
    /// (`sendGroupCallMessage`); the echo arrives as
    /// `updateNewGroupCallMessage`. Clears on send — a send failure
    /// surfaces via `group_call_error`.
    pub(super) fn send_group_call_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = self.call_view().and_then(|view| view.composer.clone()) else {
            return;
        };
        let text = quill::composer::send_text_on_enter(
            composer.read(cx).value().to_string(),
            self.chat_prefs.send_key_mode,
        );
        if text.trim().is_empty() {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            match live.driver.send_group_call_message(text) {
                Ok(_) => {
                    composer.update(cx, |input, cx| {
                        input.set_value("", window, cx);
                    });
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(keys::Q_AV_COULDNT_SEND_THE_MESSAGE)));
                }
            }
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_AV_MESSAGES_NEED_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// Phase C2h: `toggleGroupCallAreMessagesAllowed`.
    pub(super) fn toggle_group_call_chat(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.toggle_group_call_are_messages_allowed() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_AV_TOGGLING_IN_CALL_CHAT)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULDNT_TOGGLE_IN_CALL_CHAT)),
                },
            );
        } else {
            self.set_note(StatusNote::info(tr(keys::Q_AV_IN_CALL_CHAT_NEEDS_A)));
        }
        cx.notify();
    }
}
