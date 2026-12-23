//! Which messages the info panel's media is about: the open topic's
//! (tdesktop `Info::Key` with a topic or sublist, whose shared media asks
//! with `topicRootId` / `monoforumPeerId`,
//! `info/profile/info_profile_inner_widget.cpp`), or the whole chat's.
use super::*;
use crate::ids::TopicId;

/// What the info panel is about while a topic is open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PanelScope {
    /// Follows the view: the open topic, or the chat when none is.
    #[default]
    OpenTopic,
    /// The person asked for the whole chat from a topic's panel.
    WholeChat,
}

impl Session {
    /// The topic `chat_id` shows in the view in place: a forum or bot topic,
    /// or a Saved Messages topic. `TopicId::None` for anything else.
    pub fn open_topic_scope(&self, chat_id: ChatId) -> TopicId {
        if self.open_chat_id() != Some(chat_id) {
            return TopicId::None;
        }
        if let Some(topic) = self.open_forum_topic() {
            return TopicId::forum(topic);
        }
        match self.threads.saved.sublist.as_ref() {
            Some(sublist) if self.is_saved_messages(chat_id) => TopicId::SavedMessages {
                saved_messages_topic_id: sublist.topic_id,
            },
            _ => TopicId::None,
        }
    }

    /// Which media the panel of `chat_id` counts and lists.
    pub fn media_scope(&self, chat_id: ChatId) -> TopicId {
        match self.users_state.panel_scope {
            PanelScope::OpenTopic => self.open_topic_scope(chat_id),
            PanelScope::WholeChat => TopicId::None,
        }
    }

    /// A full profile over the view is the whole chat's. Unlike
    /// [`Self::set_panel_scope`] a gallery behind it stays as it was.
    pub fn show_full_profile_media(&mut self) {
        self.users_state.panel_scope = PanelScope::WholeChat;
    }

    /// Turn the panel between the open topic and the whole chat. The
    /// gallery over it was the other one's list and closes.
    pub fn set_panel_scope(&mut self, scope: PanelScope) {
        if self.users_state.panel_scope != scope {
            self.users_state.panel_scope = scope;
            self.media.shared_media.close();
        }
    }

    /// The view moved to another topic or left one: the gallery closes (its
    /// late pages drop with its requests), the panel follows the view again,
    /// and topic counts are asked afresh on the next visit.
    pub(crate) fn leave_topic_media(&mut self) {
        self.media.shared_media.close();
        self.users_state.panel_scope = PanelScope::OpenTopic;
        self.media
            .chat_media_counts
            .retain(|(_, topic), _| *topic == TopicId::None);
    }
}
