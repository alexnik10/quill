//! Connect driver: the message send pipeline.
use super::*;
use crate::composer::{
    AttachmentKind, ComposerEdit, ComposerEditKind, ComposerScheduling, ComposerSnapshot,
    DeleteConfirm, EditMediaKind, ForwardDraft, LinkPreviewChoice, SendOptions,
};
use crate::ids::{ChatId, ChatMessage, MessageId, RequestId};
use crate::rich::RichBlock;
use crate::state::MessagesPurpose;
use crate::state::{ForwardFlight, RequestPurpose, WindowEdge};
use crate::telegram::envelope::ChatKind;
use crate::telegram::requests::{
    AnimationSend, SendReply, StickerSend, VideoNoteSend, VideoNoteThumbnailSend, VideoSend,
    VoiceNoteSend, compose_rich_message_with_ai, compose_text_with_ai, create_rich_message_with_ai,
    delete_messages, edit_media_content, edit_message_caption, edit_message_media,
    edit_message_scheduling_state, edit_message_text, fix_rich_message_with_ai, fix_text_with_ai,
    forward_messages_to_topic, get_chat_scheduled_messages, get_full_rich_message,
    input_message_document, input_message_photo, input_message_video, open_message_content,
    recognize_speech, resend_messages, send_animation, send_document, send_local_animation,
    send_message_album, send_photo, send_rich_message, send_sticker, send_text, send_video,
    send_video_note, send_voice_note,
};
use crate::voice::VoiceDraft;

mod ai;
mod ai_compose;
mod deferred_caption;
mod delete_forward;
mod edit;
mod export;
mod export_files;
mod media_options;
mod media_send;
mod rich_html;
mod send_place;

pub use send_place::SendPlace;

impl<S: JsonSender> ConnectDriver<S> {
    /// Load another page of history for the open chat (`from_message_id` = oldest, or 0).
    pub fn fetch_history(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        self.fetch_history_for(chat_id)
    }

    /// [`Self::fetch_history`] for a chat that is on screen: the open chat
    /// or one shown in its own window (`Session::chat_is_shown`).
    pub fn fetch_history_for(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || !self.session.chat_is_shown(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if self
            .session
            .histories
            .get(&chat_id.0)
            .is_some_and(|h| h.loaded_complete())
        {
            return Ok(None);
        }
        // A failed page (the first, or an older one on a window that holds
        // messages) waits for the explicit Retry row (`retry_history`) or a
        // scroll away from the edge, instead of re-sending on every render.
        if self
            .session
            .histories
            .get(&chat_id.0)
            .is_some_and(|h| h.load_failed())
        {
            return Ok(None);
        }
        let empty = self
            .session
            .histories
            .get(&chat_id.0)
            .is_none_or(|h| h.messages.is_empty());
        let edge = match self
            .session
            .histories
            .get(&chat_id.0)
            .and_then(|h| h.oldest_id())
        {
            Some(oldest) if !empty => WindowEdge::Older(oldest.0),
            _ => WindowEdge::First,
        };
        // A first page on the way replaces or extends the window from its
        // newest end, so an older page waits for it.
        if self.session.history_page_in_flight(chat_id, edge)
            || self
                .session
                .history_page_in_flight(chat_id, WindowEdge::First)
        {
            return Ok(None);
        }
        // Opened with unread messages: the first page loads around the read
        // boundary, so the chat starts where the reader left off.
        if let Some(history) = self.session.histories.get(&chat_id.0)
            && history.messages.is_empty()
            && let Some(anchor) = history.unread_anchor()
        {
            let extra = self.session.request_history_around(chat_id, anchor);
            if let Err(err) = self.sender.send_json(&self.main_history_request(
                extra,
                chat_id,
                anchor,
                HISTORY_AROUND_OFFSET,
                HISTORY_AROUND_LIMIT,
            )) {
                self.session.requests.take(extra);
                self.first_page_not_sent(chat_id, &err);
                return Err(err);
            }
            return Ok(Some(extra));
        }
        let from = self
            .session
            .histories
            .get(&chat_id.0)
            .and_then(|h| h.oldest_id())
            .unwrap_or(MessageId(0));
        // The page's `from_message_id` rides on the pending request so the
        // reducer can tell a page that made no progress (end of history)
        // from a merely short one.
        let extra = self
            .session
            .request_for_message(RequestPurpose::GetHistory, chat_id, from);
        if let Err(err) = self.sender.send_json(&self.main_history_request(
            extra,
            chat_id,
            from,
            0,
            HISTORY_PAGE_SIZE,
        )) {
            self.session.requests.take(extra);
            self.first_page_not_sent(chat_id, &err);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// A first page that could not even be sent ends the empty history in
    /// its failed stage (the Retry row), so no render has to ask again.
    fn first_page_not_sent(&mut self, chat_id: ChatId, err: &ConnectSendError) {
        let empty = self
            .session
            .histories
            .get(&chat_id.0)
            .is_none_or(|h| h.messages.is_empty());
        if empty && matches!(err, ConnectSendError::Native) {
            self.session.fail_history_load(chat_id);
        }
    }

    /// Load the page after the window's newest message while the window
    /// stops short of the chat's latest message (`Session::history_has_newer`).
    pub fn fetch_history_newer(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        self.fetch_history_newer_for(chat_id)
    }

    /// [`Self::fetch_history_newer`] for a chat on screen (the open chat or
    /// one in its own window).
    pub fn fetch_history_newer_for(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || !self.session.chat_is_shown(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.history_has_newer(chat_id) {
            return Ok(None);
        }
        let Some(from) = self
            .session
            .histories
            .get(&chat_id.0)
            .filter(|h| !h.newer_failed())
            .and_then(|h| h.newest_id())
        else {
            return Ok(None);
        };
        if self
            .session
            .history_page_in_flight(chat_id, WindowEdge::Newer(from.0))
        {
            return Ok(None);
        }
        let extra =
            self.session
                .request_for_message(RequestPurpose::GetHistoryNewer, chat_id, from);
        // A negative offset returns `-offset` messages newer than `from`
        // plus `from` itself (schema `getChatHistory`).
        if let Err(err) = self.sender.send_json(&self.main_history_request(
            extra,
            chat_id,
            from,
            -(HISTORY_PAGE_SIZE - 1),
            HISTORY_PAGE_SIZE,
        )) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// The Retry strip at the newer end: ask for the failed newer page again.
    pub fn retry_history_newer(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        if let Some(history) = self.session.histories.get_mut(&chat_id.0) {
            history.clear_newer_failed();
        }
        self.fetch_history_newer_for(chat_id)
    }

    /// Jump the open chat to its latest messages: replace a window that
    /// stops short of them (and drop the unread divider) and load the
    /// newest page.
    pub fn jump_to_latest(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        self.session.history_entry(chat_id).end_unread_open();
        if !self.session.history_has_newer(chat_id) {
            return Ok(None);
        }
        self.session.reset_history_window(chat_id);
        self.fetch_history()
    }

    /// The jump-down button: with unread messages left, show the first of
    /// them under the "Unread messages" bar (loading the window around the
    /// read boundary when it is not loaded); otherwise jump to the latest
    /// (tdesktop `CornerButtons::downClick` → `ShowAtUnreadMsgId`).
    pub fn jump_down(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(chat_id) = self.session.open_chat_id() else {
            return Err(ConnectSendError::InvalidRequest);
        };
        // In a topic the button goes by that topic (Telegram Desktop
        // `ChatWidget::cornerButtonsThread`): its first unread, else its
        // latest.
        if let Some(topic) = self.session.corner_topic(chat_id) {
            return match self.session.topic_unread_anchor(chat_id, topic) {
                Some(read) => self.jump_to_message_with(read, crate::state::DateJumpMode::Next),
                None => self.topic_jump_to_latest(),
            };
        }
        match self.session.show_first_unread(chat_id) {
            Some(true) => Ok(None),
            Some(false) => self.fetch_history(),
            None => self.jump_to_latest(),
        }
    }

    /// Parity slice 4: the forum topic a send to `chat_id` is addressed to.
    /// `Some` only when `chat_id` is the open chat and a topic is selected
    /// there; the `sendMessage` request then carries
    /// `topic_id = messageTopicForum{forum_topic_id}` (schema 1.8.67, lines
    /// 12200 and 3004). Story replies keep a null topic — they address the
    /// poster chat, never a topic.
    pub(crate) fn send_topic(&self, chat_id: ChatId) -> Option<crate::ids::TopicId> {
        self.session.send_topic(chat_id)
    }

    /// Parity slice 4: rejects sends into a closed forum topic. The
    /// composer is hidden there; this guards a stale-snapshot race.
    pub(crate) fn topic_send_is_closed(&self, chat_id: ChatId) -> bool {
        self.send_topic(chat_id).is_some_and(|_| {
            self.session
                .open_topic_info(chat_id)
                .is_some_and(|topic| topic.is_closed)
        })
    }

    /// Send `sendMessage` for a snapshot frozen at composer submit.
    /// Caption / path are not logged.
    pub fn send_text_snapshot(
        &mut self,
        snapshot: &ComposerSnapshot,
    ) -> Result<RequestId, ConnectSendError> {
        self.send_snapshot(snapshot)
    }

    /// Send text, photo, document, or local video via `sendMessage` (TDLib 1.8.67).
    /// MED4: caption-length gate against the runtime
    /// `message_caption_length_max` option (TDLib 1.8.67, `schema/td_api.tl:6088`).
    /// Counts Unicode scalar values; TDLib's exact limit unit is not
    /// source-verified (assumption — TDLib remains the final gate, and a
    /// server refusal surfaces in the status note). Plain-text sends use the
    /// separate `message_text_length_max` option (untracked here — out of
    /// this slice).
    fn check_caption_length(&self, caption: &str) -> Result<(), ConnectSendError> {
        let limit = self.session.messages.message_caption_length_max;
        if caption.chars().count() as i64 > i64::from(limit.max(0)) {
            Err(ConnectSendError::CaptionTooLong { limit })
        } else {
            Ok(())
        }
    }

    pub fn send_snapshot(
        &mut self,
        snapshot: &ComposerSnapshot,
    ) -> Result<RequestId, ConnectSendError> {
        let place = self.send_place(snapshot.chat_id());
        self.send_snapshot_to(&place, snapshot)
    }

    /// [`Self::send_snapshot`] to `place`: the topic and thread fixed when
    /// the user pressed Send, not whatever is open when the send runs.
    pub fn send_snapshot_to(
        &mut self,
        place: &SendPlace,
        snapshot: &ComposerSnapshot,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if snapshot.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // The send box's price: photos and videos behind Stars.
        if snapshot.media.paid_stars > 0 {
            return self.send_paid_media_snapshot_to(place, snapshot);
        }
        if snapshot.is_album() {
            return self.send_album_snapshot_to(place, snapshot);
        }
        let chat_id = snapshot.chat_id();
        // Phase 2.3: channel posting is admin-gated (`can_post` derives the
        // right from own membership); the driver rejects non-admin channel
        // sends the same way the hidden composer does.
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post());
        if !can_post {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Parity slice 4: never send into a closed forum topic (the
        // composer is hidden there; this guards a stale-snapshot race).
        if self.place_is_closed(chat_id, place) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let caption = snapshot.caption();
        if snapshot.attachment().is_none() && caption.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // MED4: caption-length gate (runtime option; the counter in the
        // composer shows the same limit). Only the caption-carrying
        // paths are gated — plain text has its own (untracked) limit.
        if snapshot.attachment().is_some() || snapshot.is_album() {
            self.check_caption_length(caption)?;
        }
        // Slice G1: quote-carrying reply (`inputTextQuote`).
        let reply_to = snapshot.send_reply();
        // Validate the picked path before allocating `@extra`.
        let media_path = match snapshot.attachment().as_ref() {
            Some(att) => Some(
                media_options::media_send_path(att, snapshot)
                    .ok_or(ConnectSendError::InvalidRequest)?,
            ),
            None => None,
        };
        let video_probe = match snapshot.attachment().as_ref() {
            Some(att) if att.kind == AttachmentKind::Video && !att.extras.is_gif() => {
                Some(media_options::video_probe(att, snapshot)?)
            }
            _ => None,
        };
        let video_note = match snapshot.attachment().as_ref() {
            Some(att) if att.kind == AttachmentKind::VideoNote => {
                Some(media_options::video_note(att, snapshot)?)
            }
            _ => None,
        };
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        // Parity slice 4: sends from a topic view address the open topic.
        let topic_id = place.topic;
        // Phase B3: TDLib accepts `inputMessagePhoto`/`inputMessageVideo`
        // `self_destruct_type` only in `chatTypePrivate` chats (its runtime
        // check is `dialog_id.get_type() != DialogType::User` → 400, and the
        // schema says "private chats only"). The choice is stripped for
        // every other chat kind here (defense in depth — the composer
        // picker is gated the same way), so a stale snapshot can never
        // turn a secret-chat send into a 400.
        let self_destruct = self
            .session
            .chats
            .get(&chat_id.0)
            .filter(|chat| matches!(chat.kind, ChatKind::Private { .. }))
            .and(snapshot.self_destruct);
        // M1 fix-up: `textEntityTypeBlockQuote` is not supported in secret
        // chats (schema) — strip it from captions here; the text path
        // does the same via `SendOptions::is_secret`.
        let is_secret = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
        let spoiler = snapshot.attachment().as_ref().is_some_and(|att| {
            att.spoiler && matches!(att.kind, AttachmentKind::Photo | AttachmentKind::Video)
        });
        // Contains caption / path — do not log `json`.
        let json = match (snapshot.attachment().as_ref(), media_path.as_deref()) {
            (Some(att), Some(path)) => {
                match att.kind {
                    AttachmentKind::Photo => send_photo(
                        extra,
                        chat_id,
                        topic_id,
                        path,
                        caption,
                        snapshot.caption_above_media,
                        reply_to,
                        self_destruct,
                        is_secret,
                    ),
                    AttachmentKind::Document => {
                        let thumbnail = att.extras.file_thumbnail.as_ref().map(|thumb| {
                            VideoNoteThumbnailSend {
                                path: thumb.path.to_string_lossy().into_owned(),
                                width: thumb.width,
                                height: thumb.height,
                            }
                        });
                        send_document(
                            extra,
                            chat_id,
                            topic_id,
                            path,
                            thumbnail.as_ref(),
                            caption,
                            reply_to,
                            is_secret,
                        )
                    }
                    // A GIF keeps its caption as an animation.
                    AttachmentKind::Video if att.extras.is_gif() => send_local_animation(
                        extra,
                        chat_id,
                        topic_id,
                        path,
                        &media_options::local_animation(att, snapshot),
                        caption,
                        snapshot.caption_above_media,
                        reply_to,
                        is_secret,
                    ),
                    AttachmentKind::Video => {
                        let probe = video_probe.ok_or_else(|| {
                            self.session.requests.take(extra);
                            ConnectSendError::InvalidRequest
                        })?;
                        let json = send_video(
                            extra,
                            chat_id,
                            topic_id,
                            path,
                            &VideoSend {
                                duration: probe.duration,
                                width: probe.width,
                                height: probe.height,
                                supports_streaming: probe.supports_streaming,
                                self_destruct,
                            },
                            caption,
                            snapshot.caption_above_media,
                            reply_to,
                            is_secret,
                        );
                        self.with_video_options_json(chat_id, att, json)
                    }
                    AttachmentKind::VideoNote => {
                        let note = video_note.ok_or_else(|| {
                            self.session.requests.take(extra);
                            ConnectSendError::InvalidRequest
                        })?;
                        send_video_note(extra, chat_id, topic_id, path, &note, reply_to)
                    }
                }
            }
            (None, None) => {
                // Phase S1: secret chats never get link previews (TGX
                // default-off; previews are generated on Telegram servers,
                // which can't see E2E content).
                let is_secret = self
                    .session
                    .chats
                    .get(&chat_id.0)
                    .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
                // M1: the composer send options ride the snapshot; secret
                // chats force the preview toggle off regardless, and mark
                // the send so `textEntityTypeBlockQuote` is stripped
                // (unsupported in secret chats).
                let mut send_options = snapshot.send_options;
                if is_secret {
                    send_options.link_preview_disabled = true;
                    send_options.is_secret = true;
                }
                // A lone dice emoji rolls a die (tdesktop does the same).
                match crate::telegram::requests::dice_emoji_in(
                    caption,
                    &self.session.sync.dice_emojis,
                ) {
                    Some(emoji) => crate::telegram::requests::send_dice(
                        extra,
                        chat_id,
                        topic_id,
                        &emoji,
                        reply_to.as_ref(),
                        &send_options,
                    ),
                    None => send_text(extra, chat_id, topic_id, caption, reply_to, &send_options),
                }
            }
            _ => {
                self.session.requests.take(extra);
                return Err(ConnectSendError::InvalidRequest);
            }
        };
        let json = if spoiler { with_spoiler(json) } else { json };
        // Silent and scheduled sends reach media too (text builds its own).
        let json = if snapshot.attachment().is_some() {
            crate::telegram::requests::with_message_send_options(json, &snapshot.send_options, true)
        } else {
            json
        };
        let json = self.place_routed(chat_id, place, json);
        match self.sender.send_json(&json) {
            Ok(()) => {
                let _ = self.cancel_outgoing_typing();
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// M2: `sendMessage` with `inputMessageRichMessage` (TDLib 1.8.67, line
    /// 6084) — sends the rich editor's blocks. The composer clears only
    /// after a `message` response or a surfaced error; a failed send never
    /// reports success (the error is shown, the draft stays). No optimistic
    /// local row — M1's optimistic send is text-only, so a failed rich send
    /// can't strand a fake row.
    pub fn send_rich_snapshot(
        &mut self,
        chat_id: ChatId,
        blocks: &[RichBlock],
        reply_to: Option<SendReply>,
        options: &SendOptions,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Phase 2.3: channel posting is admin-gated, same as `send_snapshot`.
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post());
        if !can_post {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Parity slice 4: never send into a closed forum topic.
        if self.topic_send_is_closed(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let rich =
            crate::rich::input_rich_message(blocks).ok_or(ConnectSendError::InvalidRequest)?;
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        let topic_id = self.send_topic(chat_id);
        let json = send_rich_message(extra, chat_id, topic_id, &rich, reply_to, options);
        let json = self.thread_routed(chat_id, json);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            return Err(err);
        }
        Ok(extra)
    }
}

/// A built `sendMessage` with its media hidden behind a spoiler.
fn with_spoiler(json: String) -> String {
    match serde_json::from_str::<serde_json::Value>(&json) {
        Ok(mut value) => {
            crate::json_access::set_path(
                &mut value,
                &["input_message_content", "has_spoiler"],
                serde_json::Value::Bool(true),
            );
            value.to_string()
        }
        Err(_) => json,
    }
}
