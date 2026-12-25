//! Newsfeed event reporting (`sendNewsfeedEvent`), message interest feedback,
//! read-position reporting (`readNewsfeed`), and `ViewMetricsTracker` wiring
//! with `MessageSource::Newsfeed` and `MessageSource::Story`.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chat_window::ChatOpen;
use super::super::newsfeed_state::HiddenChannelEntry;
use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::telegram::envelope::{
    MessageContent, NewsfeedPosition, NewsfeedRecommendation, ParsedMessage,
};
use quill::telegram::requests::{MessageSource, NewsfeedAction, NewsfeedEvent, NewsfeedMediaType};
use quill::view_metrics::VisibleMessage;

impl QuillApp {
    /// Records user interaction in the view-metrics tracker so active view time
    /// is counted within TDLib's 15-second activity window.
    pub(super) fn record_newsfeed_activity(&mut self) {
        let now_ms = self.newsfeed.now_ms();
        if let Some(live) = self.live.as_mut() {
            live.driver.record_view_activity(now_ms);
        }
    }

    /// Updates visible Newsfeed messages in `ViewMetricsTracker` with
    /// `MessageSource::Newsfeed` and any recommendation rank.
    pub(super) fn record_newsfeed_visible(&mut self, messages: &[&ParsedMessage]) {
        let now_ms = self.newsfeed.now_ms();
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let visible: Vec<VisibleMessage> = messages
            .iter()
            .map(|msg| VisibleMessage {
                chat_id: msg.chat_id,
                message_id: msg.id,
                height_to_viewport_ratio_per_mille: 350,
                seen_top_per_mille: 0,
                seen_bottom_per_mille: 1000,
                source: Some(MessageSource::Newsfeed),
                recommendation: live
                    .driver
                    .session
                    .newsfeed
                    .recommendation_of(msg.chat_id.0, msg.id.0),
            })
            .collect();
        let _ = live.driver.update_visible_messages(now_ms, &visible);
    }

    /// Flushes every tracked view-metrics entry (on Newsfeed close, tab switch,
    /// or account `Farewell`).
    pub(in crate::ui) fn flush_newsfeed_view_metrics(&mut self) {
        let now_ms = self.newsfeed.now_ms();
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.flush_view_metrics(now_ms);
        }
    }

    /// Reports a reposted message viewed inside the Story Viewer using
    /// `MessageSource::Story`.
    pub(in crate::ui) fn record_story_repost_message_view(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) {
        let now_ms = self.newsfeed.now_ms();
        let Some(live) = self.live.as_mut() else {
            return;
        };
        live.driver.record_view_activity(now_ms);
        let sample = VisibleMessage {
            chat_id,
            message_id,
            height_to_viewport_ratio_per_mille: 500,
            seen_top_per_mille: 0,
            seen_bottom_per_mille: 1000,
            source: Some(MessageSource::Story),
            recommendation: None,
        };
        let _ = live.driver.update_visible_messages(now_ms, &[sample]);
    }

    /// Reports chronological read progress for `folder_id` via `readNewsfeed`.
    pub(super) fn mark_newsfeed_read(&mut self, folder_id: i32, message: &ParsedMessage) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let position = NewsfeedPosition::of_message(message);
        let _ = live.driver.read_newsfeed(folder_id, position);
    }

    /// Sends one `sendNewsfeedEvent` with `MessageSource::Newsfeed` and any
    /// matching recommendation metadata.
    pub(super) fn send_newsfeed_action(
        &mut self,
        chat_id: i64,
        message_id: i64,
        action: NewsfeedAction,
        recommendation: Option<NewsfeedRecommendation>,
    ) {
        self.record_newsfeed_activity();
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let rec = recommendation.or_else(|| {
            if message_id != 0 {
                live.driver
                    .session
                    .newsfeed
                    .recommendation_of(chat_id, message_id)
            } else {
                None
            }
        });
        let event = NewsfeedEvent {
            chat_id,
            message_id,
            action,
            duration_ms: 0,
            source: Some(MessageSource::Newsfeed),
            recommendation: rec,
        };
        let _ = live.driver.send_newsfeed_event(&event);
    }

    /// Opens the post's channel and reports `NewsfeedAction::OpenChat`.
    pub(super) fn newsfeed_open_chat(
        &mut self,
        chat_id: ChatId,
        message_id: i64,
        recommendation: Option<NewsfeedRecommendation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hold_move(MoveTo::Chat(chat_id), cx, move |this, window, cx| {
            this.newsfeed_open_chat(chat_id, message_id, recommendation, window, cx)
        }) {
            return;
        }
        self.send_newsfeed_action(
            chat_id.0,
            message_id,
            NewsfeedAction::OpenChat,
            recommendation,
        );
        let ret = self.capture_newsfeed_return_point(cx);
        let open = ChatOpen::new(chat_id).with_newsfeed_return(ret);
        if self.select_chat_request(open, window, cx) {
            self.focus_opened_chat(window, cx);
        }
    }

    /// Jumps to a specific post in its channel and reports
    /// `NewsfeedAction::OpenMessage`.
    pub(in crate::ui) fn newsfeed_open_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        recommendation: Option<NewsfeedRecommendation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hold_move(MoveTo::Chat(chat_id), cx, move |this, window, cx| {
            this.newsfeed_open_message(chat_id, message_id, recommendation, window, cx)
        }) {
            return;
        }
        self.send_newsfeed_action(
            chat_id.0,
            message_id.0,
            NewsfeedAction::OpenMessage,
            recommendation,
        );
        let ret = self.capture_newsfeed_return_point(cx);
        let open = ChatOpen::new(chat_id)
            .at(message_id)
            .with_newsfeed_return(ret);
        if self.select_chat_request(open, window, cx) {
            self.focus_opened_chat(window, cx);
        }
    }

    /// Copies the message link and reports `NewsfeedAction::CopyMessageLink`.
    pub(super) fn newsfeed_copy_link(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        recommendation: Option<NewsfeedRecommendation>,
        cx: &mut Context<Self>,
    ) {
        self.send_newsfeed_action(
            chat_id.0,
            message_id.0,
            NewsfeedAction::CopyMessageLink,
            recommendation,
        );
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.get_message_link(chat_id, message_id);
        } else {
            let link = format!(
                "https://t.me/c/{}/{}",
                chat_id.0.unsigned_abs(),
                message_id.0
            );
            cx.write_to_clipboard(ClipboardItem::new_string(link));
            self.set_note(StatusNote::info(tr(keys::CONTEXT_COPY_LINK)));
        }
        cx.notify();
    }

    /// Opens the share/forward dialog for a Newsfeed post and reports
    /// `NewsfeedAction::ShareMessage`.
    pub(super) fn newsfeed_share_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        recommendation: Option<NewsfeedRecommendation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_newsfeed_action(
            chat_id.0,
            message_id.0,
            NewsfeedAction::ShareMessage,
            recommendation,
        );
        self.begin_forward_one(chat_id, message_id, false, window, cx);
    }

    /// Opens an external/in-app link from a Newsfeed post and reports
    /// `NewsfeedAction::OpenLink`.
    pub(super) fn newsfeed_open_link(
        &mut self,
        chat_id: i64,
        message_id: i64,
        url: &str,
        recommendation: Option<NewsfeedRecommendation>,
        cx: &mut Context<Self>,
    ) {
        self.send_newsfeed_action(
            chat_id,
            message_id,
            NewsfeedAction::OpenLink { is_in_app: false },
            recommendation,
        );
        self.open_link(url, cx);
    }

    /// Opens Instant View for a Newsfeed post's web preview and reports
    /// `NewsfeedAction::OpenInstantView`.
    pub(super) fn newsfeed_open_instant_view(
        &mut self,
        chat_id: i64,
        message_id: i64,
        url: &str,
        recommendation: Option<NewsfeedRecommendation>,
        cx: &mut Context<Self>,
    ) {
        self.send_newsfeed_action(
            chat_id,
            message_id,
            NewsfeedAction::OpenInstantView,
            recommendation,
        );
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.open_instant_view(url);
        } else {
            self.open_link(url, cx);
        }
        cx.notify();
    }

    /// Reports opening media from a Newsfeed post (`NewsfeedAction::OpenMedia`).
    pub(super) fn newsfeed_open_media(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        file_type: NewsfeedMediaType,
        recommendation: Option<NewsfeedRecommendation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hold_move(MoveTo::Chat(chat_id), cx, move |this, window, cx| {
            this.newsfeed_open_media(chat_id, message_id, file_type, recommendation, window, cx)
        }) {
            return;
        }
        self.send_newsfeed_action(
            chat_id.0,
            message_id.0,
            NewsfeedAction::OpenMedia { file_type },
            recommendation,
        );
        let ret = self.capture_newsfeed_return_point(cx);
        let open = ChatOpen::new(chat_id)
            .at(message_id)
            .with_newsfeed_return(ret);
        if self.select_chat_request(open, window, cx) {
            self.focus_opened_chat(window, cx);
        }
    }

    /// Marks a recommended message as interesting or fewer-like-this.
    pub(super) fn newsfeed_set_message_interest(
        &mut self,
        chat_id: i64,
        message_id: i64,
        is_interesting: bool,
        cx: &mut Context<Self>,
    ) {
        self.record_newsfeed_activity();
        self.newsfeed
            .message_feedback
            .insert((chat_id, message_id), is_interesting);
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .set_newsfeed_message_interest(chat_id, message_id, is_interesting);
        }
        self.set_note(StatusNote::info(tr(if is_interesting {
            keys::Q_NEWSFEED_MARKED_INTERESTING
        } else {
            keys::Q_NEWSFEED_MARKED_FEWER
        })));
        cx.notify();
    }

    /// Hides posts from `chat_id`, showing an inline Undo card and firing
    /// `sendNewsfeedEvent(HideChat)`.
    pub(super) fn newsfeed_hide_channel(
        &mut self,
        chat_id: i64,
        title: String,
        message_id: i64,
        recommendation: Option<NewsfeedRecommendation>,
        cx: &mut Context<Self>,
    ) {
        self.newsfeed.hidden_channels.insert(
            chat_id,
            HiddenChannelEntry {
                chat_id,
                title,
                message_id,
                recommendation,
            },
        );
        self.send_newsfeed_action(chat_id, 0, NewsfeedAction::HideChat, recommendation);
        cx.notify();
    }

    /// Restores a hidden channel from its inline Undo card.
    pub(super) fn newsfeed_undo_hide_channel(&mut self, chat_id: i64, cx: &mut Context<Self>) {
        self.newsfeed.hidden_channels.remove(&chat_id);
        cx.notify();
    }
}

/// Maps a `MessageContent` variant to its `NewsfeedMediaType`, if it carries media.
pub(super) fn media_type_of(content: &MessageContent) -> Option<NewsfeedMediaType> {
    match content {
        MessageContent::Photo(_) => Some(NewsfeedMediaType::Photo),
        MessageContent::Video(_) => Some(NewsfeedMediaType::Video),
        MessageContent::Animation(_) => Some(NewsfeedMediaType::Animation),
        MessageContent::Audio(_) => Some(NewsfeedMediaType::Audio),
        MessageContent::Document(_) => Some(NewsfeedMediaType::Document),
        MessageContent::VideoNote(_) => Some(NewsfeedMediaType::VideoNote),
        MessageContent::VoiceNote(_) => Some(NewsfeedMediaType::VoiceNote),
        _ => None,
    }
}
