//! The info panel while a topic is open: that topic's media, and a way to
//! the whole chat's (tdesktop's topic profile: its media rows and a button
//! with the group's name, `_forumButton` in
//! `info/profile/info_profile_top_bar.cpp`; no members or manage rows,
//! `info/profile/info_profile_inner_widget.cpp`).

use super::*;
use quill::ids::TopicId;
use quill::state::PanelScope;

impl QuillApp {
    /// The chat whose open topic `target`'s panel is about, if it is: the
    /// right column's panel of the open chat while it shows a topic.
    fn panel_topic_chat(&self, target: InfoPanelTarget) -> Option<(ChatId, TopicId)> {
        if self.profile_modal_active() {
            return None;
        }
        let session = self.session()?;
        let chat_id = session.panel_chat()?;
        let own = session.chat_info_target(chat_id) == Some(target)
            || session.info_panel_target_for_chat(chat_id) == Some(target);
        let topic = session.panel_topic(chat_id);
        (own && topic != TopicId::None).then_some((chat_id, topic))
    }

    fn panel_topic_name(&self, chat_id: ChatId, topic: TopicId) -> String {
        let Some(session) = self.session() else {
            return String::new();
        };
        match topic {
            TopicId::SavedMessages {
                saved_messages_topic_id,
            } => session
                .threads
                .saved
                .topics
                .get(&saved_messages_topic_id)
                .map(|topic| session.saved_topic_title(topic)),
            TopicId::Forum { forum_topic_id } => i32::try_from(forum_topic_id)
                .ok()
                .and_then(|id| session.threads.forum_topics.topic(chat_id.0, id))
                .map(|topic| topic.name.clone()),
            _ => None,
        }
        .unwrap_or_default()
    }

    fn panel_scope_button(
        &self,
        id: &'static str,
        label: String,
        scope: PanelScope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        action_row(id, Some(IconName::ChevronRight), label, false, cx)
            .debug_selector(move || id.to_string())
            .on_click(cx.listener(move |this, _, _, cx| this.set_panel_scope_ui(scope, cx)))
            .into_any_element()
    }

    fn set_panel_scope_ui(&mut self, scope: PanelScope, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.set_panel_scope(scope);
        } else if let Some(session) = self.demo_session.as_mut() {
            session.set_panel_scope(scope);
        }
        cx.notify();
    }

    /// The panel's content for the open topic, or `None` when the panel is
    /// the chat's (no topic, someone else's profile, or "whole chat").
    pub(super) fn topic_info_panel(
        &self,
        target: InfoPanelTarget,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (chat_id, topic) = self.panel_topic_chat(target)?;
        let session = self.session()?;
        if session.media_scope(chat_id) == TopicId::None {
            return None;
        }
        let chat_title = session.chats.get(&chat_id.0)?.title.clone();
        let name = self.panel_topic_name(chat_id, topic);
        Some(
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap_2()
                .p_3()
                .child(div().font_semibold().child(name))
                .child(self.panel_scope_button(
                    "info-topic-whole-chat",
                    chat_title,
                    PanelScope::WholeChat,
                    cx,
                ))
                .children(self.media_counts_section(0, cx))
                .into_any_element(),
        )
    }

    /// Over the whole chat's panel while a topic is open: the way back to
    /// the topic's.
    pub(super) fn back_to_topic_row(
        &self,
        target: InfoPanelTarget,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (chat_id, topic) = self.panel_topic_chat(target)?;
        let name = self.panel_topic_name(chat_id, topic);
        Some(self.panel_scope_button("info-back-to-topic", name, PanelScope::OpenTopic, cx))
    }
}
