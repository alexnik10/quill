//! secret-chat lifecycle: peer layer, TTL, close confirm, key verification.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::state::{Session, unix_ms_now};
use quill::telegram::envelope::{ChatKind, SecretChatState, format_ttl_setting};

impl QuillApp {
    /// Phase S1: the open secret chat's peer name + `secretChat.layer`
    /// (`secretChat`, schema 1.8.67 line 2816), if the open chat is a
    /// secret chat with a known record. Used for the TGX
    /// `SecretChatFeatureUnsupported` gate (round videos need layer ≥ 66).
    pub(super) fn open_secret_chat_peer_layer(&self) -> Option<(String, i32)> {
        let session = self.session()?;
        let open = self.viewed_chat()?;
        let chat = session.chats.get(&open.0)?;
        let secret_chat_id = chat.secret_chat_id()?;
        let record = session
            .users_state
            .secret_chat_states
            .get(&secret_chat_id)?;
        let name =
            Self::secret_peer_name(Some(session), record.user_id, tr(keys::Q_OPS_YOUR_CONTACT));
        Some((name, record.layer))
    }

    /// Phase S2: the open chat is a secret chat (TGX's
    /// `ChatId.isSecret` check in the alert trigger).
    pub(super) fn open_chat_is_secret(&self) -> bool {
        let session = self.session();
        session
            .as_ref()
            .and_then(|s| s.open_chat_id())
            .and_then(|id| session.as_ref()?.chats.get(&id.0))
            .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }))
    }

    /// Phase B1: open the "Close secret chat" confirm box for the
    /// given secret chat.
    pub(in crate::ui) fn open_close_secret_chat_confirm(
        &mut self,
        chat_id: ChatId,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.pending_close_secret_chat = Some(chat_id);
        self.open_box(crate::ui::shell::DialogKind::CloseSecretChat);
        cx.notify();
    }

    /// Phase B1: cancel the "Close secret chat" confirm.
    pub(super) fn cancel_close_secret_chat(&mut self, cx: &mut Context<Self>) {
        self.chat_list.pending_close_secret_chat = None;
        cx.notify();
    }

    /// Phase B1: confirm `closeSecretChat` (schema 1.8.67 line 15242).
    /// The state change to `secretChatStateClosed` arrives as
    /// `updateSecretChat`; the composer hides then.
    pub(super) fn confirm_close_secret_chat(&mut self, cx: &mut Context<Self>) {
        let Some(chat_id) = self.chat_list.pending_close_secret_chat.take() else {
            return;
        };
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.close_secret_chat(chat_id);
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_OPS_CLOSING_SECRET_CHAT)),
                Err(_) => StatusNote::error(tr(keys::Q_OPS_COULD_NOT_CLOSE_SECRET_CHAT)),
            });
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_OPS_DEMO_SECRET_CHAT_CLOSE_NO,
            )));
        }
        cx.notify();
    }

    /// Phase S1: eligibility for a new secret chat — non-bot user, not
    /// yourself. Shared by the profile button and the "New secret chat"
    /// contact picker.
    pub(super) fn can_start_secret_chat_with(session: &Session, user_id: i64) -> bool {
        session.user(user_id).is_some_and(|u| !u.is_bot)
            && session.my_user_id.is_none_or(|me| me != user_id)
    }

    /// Phase B1: `createNewSecretChat` from a user profile. The new chat
    /// opens when its `updateNewChat` arrives; the state (Pending →
    /// Ready) arrives as `updateSecretChat`.
    pub(super) fn start_secret_chat_for_user(&mut self, user_id: i64, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.start_secret_chat(user_id);
            self.set_note(match result {
                Ok(_) => StatusNote::silent(tr(keys::Q_OPS_CREATING_SECRET_CHAT)),
                Err(_) => StatusNote::error(tr(keys::Q_OPS_COULD_NOT_START_SECRET_CHAT)),
            });
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_OPS_DEMO_SECRET_CHAT_CREATE_NO,
            )));
        }
        cx.notify();
    }

    /// Phase B3: keep the self-destruct countdown badges re-rendering
    /// while the open chat has a live `self_destruct_in` timer. The frame
    /// clock carries it (one tick a second, app-gated): there is no task of
    /// our own, so nothing wakes while the window is hidden, minimized or
    /// behind another app, and a locked Quill asks for nothing. Called from
    /// `render`; the next render asks again while a timer is live.
    pub(super) fn ensure_self_destruct_tick(&mut self, cx: &mut Context<Self>) {
        if self.refused_while_locked() {
            return;
        }
        let now_ms = unix_ms_now();
        if self
            .session()
            .is_some_and(|session| session.open_chat_has_live_self_destruct(now_ms))
        {
            // Only the slice that draws the badges, not the whole app.
            self.request_animation_tick_for(self.conversation_view_id(), 1, cx);
        }
    }

    /// Phase B4: apply a chat TTL choice (`setChatMessageAutoDeleteTime`,
    /// schema 1.8.67 line 13454). Live: the driver validates the value
    /// rule and sends; the new value arrives as
    /// `updateChatMessageAutoDeleteTime` (no optimistic state change).
    /// Demo: apply the same update through the reducer so the screenshot
    /// fixture shows the new timer immediately.
    pub(super) fn apply_chat_ttl(&mut self, chat_id: ChatId, secs: i32, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let result = live.driver.set_chat_message_auto_delete_time(chat_id, secs);
            // A refused send keeps the picker, so the pick can be retried
            // (as the sound and mute pickers do).
            if result.is_ok() {
                self.close_ttl_picker();
            }
            self.set_note(match result {
                Ok(_) if secs == 0 => StatusNote::silent(tr(keys::Q_OPS_TURNING_OFF_TIMER)),
                Ok(_) => StatusNote::silent(tr(keys::Q_OPS_SETTING_TIMER)),
                Err(_) => StatusNote::error(tr(keys::Q_OPS_COULD_NOT_CHANGE_TIMER)),
            });
            cx.notify();
            return;
        }
        self.close_ttl_picker();
        if let Some(session) = self.demo_session.as_mut() {
            if let Some(chat) = session.chats.get_mut(&chat_id.0) {
                chat.message_auto_delete_time = secs;
            }
            self.set_note(if secs == 0 {
                StatusNote::silent(tr(keys::Q_OPS_TIMER_OFF))
            } else {
                StatusNote::silent(tr_with(
                    keys::Q_LEFTOVERS_TIMER_SET,
                    &[("time", &format_ttl_setting(secs))],
                ))
            });
            cx.notify();
        }
    }

    /// Phase S1: "Custom notification settings for the secret chat with
    /// {name}." (TGX `NotificationChannelSecretChat`) — `Some` only when
    /// the open chat is a secret chat with a known peer.
    pub(super) fn secret_notif_label(session: Option<&Session>) -> Option<String> {
        let session = session?;
        let open = session.open_chat_id()?;
        let chat = session.chats.get(&open.0)?;
        let ChatKind::Secret { user_id, .. } = &chat.kind else {
            return None;
        };
        let name = Self::secret_peer_name(Some(session), user_id.0, tr(keys::Q_OPS_YOUR_CONTACT_2));
        Some(tr_with(
            keys::Q_OPS_CUSTOM_NOTIFICATION_SETTINGS_FOR_THE,
            &[("name", &name.to_string())],
        ))
    }

    /// Phase S1: close-confirm copy keyed on the secret chat's state, with
    /// the peer's display name (TGX `DeleteSecretChat{Pending,Closed,}`
    /// `Confirm` strings, verbatim).
    pub(super) fn secret_close_copy(&self) -> (String, String, &'static str) {
        let session = self.session();
        let user_id = self
            .chat_list
            .pending_close_secret_chat
            .and_then(|id| session.as_ref()?.chats.get(&id.0))
            .and_then(|chat| match &chat.kind {
                ChatKind::Secret { user_id, .. } => Some(user_id.0),
                _ => None,
            });
        let name = user_id.map_or_else(
            || tr(keys::Q_OPS_YOUR_CONTACT_2).to_string(),
            |id| Self::secret_peer_name(session, id, tr(keys::Q_OPS_YOUR_CONTACT_2)),
        );
        let state = self
            .chat_list
            .pending_close_secret_chat
            .and_then(|id| session.as_ref()?.chats.get(&id.0))
            .and_then(|chat| chat.secret_state.clone());
        match state {
            Some(SecretChatState::Pending) => (
                tr(keys::Q_OPS_CANCEL_THIS_SECRET_CHAT).to_string(),
                tr_with(
                    keys::Q_OPS_ARE_YOU_SURE_YOU_WANT,
                    &[("name", &name.to_string())],
                ),
                tr(keys::Q_OPS_CANCEL_CHAT),
            ),
            Some(SecretChatState::Closed) => (
                tr(keys::Q_OPS_DELETE_THIS_SECRET_CHAT).to_string(),
                tr_with(
                    keys::Q_OPS_ARE_YOU_SURE_YOU_WANT_2,
                    &[("name", &name.to_string())],
                ),
                tr(keys::BOX_DELETE),
            ),
            _ => (
                tr(keys::Q_OPS_CLOSE_THIS_SECRET_CHAT).to_string(),
                tr_with(
                    keys::Q_OPS_ARE_YOU_SURE_YOU_WANT_3,
                    &[("name", &name.to_string())],
                ),
                tr(keys::Q_OPS_CLOSE_CHAT),
            ),
        }
    }

    /// Phase S1: peer display name for a secret chat — the user's
    /// `display_name()`, empty-filtered, with a caller-chosen fallback
    /// (the fallback wording varies by context, so it stays a parameter).
    pub(super) fn secret_peer_name(
        session: Option<&Session>,
        user_id: i64,
        fallback: &str,
    ) -> String {
        session
            .and_then(|s| s.user(user_id))
            .map(|u| u.display_name())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| fallback.to_string())
    }

    /// Phase S1: header subtitle for a Pending ("Waiting for {name} to get
    /// online…", accent) or Closed ("Secret chat closed", muted) secret chat.
    /// `None` for anything else.
    pub(super) fn secret_status_subtitle(&self, chat_id: ChatId) -> Option<(String, bool)> {
        let session = self.session()?;
        let chat = session.chats.get(&chat_id.0)?;
        let ChatKind::Secret { user_id, .. } = &chat.kind else {
            return None;
        };
        match chat.secret_state {
            Some(SecretChatState::Pending) => {
                let name = Self::secret_peer_name(
                    Some(session),
                    user_id.0,
                    tr(keys::Q_OPS_YOUR_CONTACT_2),
                );
                Some((
                    tr_with(
                        keys::Q_OPS_WAITING_FOR_TO_GET_ONLINE,
                        &[("name", &name.to_string())],
                    ),
                    true,
                ))
            }
            Some(SecretChatState::Closed) => {
                Some((tr(keys::Q_OPS_SECRET_CHAT_CLOSED).to_string(), false))
            }
            _ => None,
        }
    }

    /// The open chat's id when it is a closed secret chat that can be deleted
    /// from the chat list (used to show a "Delete chat" button in the footer).
    pub(super) fn open_closed_secret_chat_to_delete(&self) -> Option<ChatId> {
        let session = self.session()?;
        let open = session.open_chat_id()?;
        let chat = session.chats.get(&open.0)?;
        let is_closed_secret = matches!(chat.kind, ChatKind::Secret { .. })
            && chat.secret_state == Some(SecretChatState::Closed);
        let can_delete = chat.can_be_deleted_only_for_self || chat.can_be_deleted_for_all_users;
        (is_closed_secret && can_delete).then_some(open)
    }

    /// Phase B1: the composer note for a secret chat that can't send —
    /// Pending ("Waiting for X to come online…", schema 1.8.67 line 2797:
    /// "waiting for the other user to get online"), Closed ("Secret chat
    /// closed"), or still resolving ("Loading secret chat…"). `None`
    /// when the open chat is not a secret chat or is Ready (the composer
    /// shows then).
    pub(super) fn secret_composer_note(&self) -> Option<String> {
        let session = self.session()?;
        let open = session.open_chat_id()?;
        let chat = session.chats.get(&open.0)?;
        let ChatKind::Secret { user_id, .. } = &chat.kind else {
            return None;
        };
        match &chat.secret_state {
            Some(SecretChatState::Ready) => None,
            Some(SecretChatState::Pending) => {
                let name = Self::secret_peer_name(
                    Some(session),
                    user_id.0,
                    tr(keys::Q_OPS_YOUR_CONTACT_2),
                );
                Some(tr_with(
                    keys::Q_OPS_WAITING_FOR_TO_COME_ONLINE,
                    &[("name", &name.to_string())],
                ))
            }
            Some(SecretChatState::Closed) => Some(tr(keys::Q_OPS_SECRET_CHAT_CLOSED).to_string()),
            Some(SecretChatState::Unknown(_)) | None => {
                Some(tr(keys::Q_OPS_LOADING_SECRET_CHAT).to_string())
            }
        }
    }

    /// Phase S1: empty-secret-chat end-to-end encryption explainer (TGX
    /// `MessagesHolder` TYPE_SECRET_CHAT_INFO: "Secret Chats" header plus
    /// the four `EncryptedDescription` bullets).
    pub(super) fn secret_empty_explainer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bullets = [
            tr(keys::Q_OPS_USE_END_TO_END_ENCRYPTION),
            tr(keys::Q_OPS_LEAVE_NO_TRACE_ON_OUR),
            tr(keys::Q_OPS_HAVE_A_SELF_DESTRUCT_TIMER),
            tr(keys::Q_OPS_DO_NOT_ALLOW_FORWARDING),
        ];
        let mut list = div().flex().flex_col().gap_1();
        for bullet in bullets {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("• {bullet}")),
            );
        }
        div()
            .id("secret-e2e-explainer")
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(tr(keys::Q_OPS_SECRET_CHATS)),
            )
            .child(list)
    }
}
