//! Forum topic header notification button (`setForumTopicNotificationSettings`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::telegram::envelope::ForumTopic;

impl QuillApp {
    /// Trailing bell control in the open forum topic strip: shows the topic's
    /// effective mute state and opens the topic Notifications panel.
    pub(super) fn forum_topic_notify_button(
        &self,
        info: &ForumTopic,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.session()?;
        let chat_id = session.open_chat_id()?;
        let topic_id = info.forum_topic_id;
        let muted = session.effective_forum_topic_muted(chat_id, info);
        let label = tr(keys::CHART_TITLE_MUTE);
        Some(
            div()
                .ml_auto()
                .flex_none()
                .child(
                    Button::new("forum-topic-notify-toggle")
                        .icon(if muted {
                            IconName::BellOff
                        } else {
                            IconName::Bell
                        })
                        .with_size(self.control_size())
                        .ghost()
                        .tooltip(label)
                        .accessibility_label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_mute_menu_for_topic(chat_id, topic_id, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}
