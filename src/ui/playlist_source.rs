//! Which list a voice note or song was started from. Previous, Next and the
//! advance after a track ends stay in it, wherever the view goes meanwhile.
use super::app::QuillApp;
use quill::ids::{ChatId, MessageId};
use quill::state::HistoryMessages;

/// The list of the active track.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PlaylistSource {
    /// The chat's own history.
    #[default]
    Chat,
    /// A forum or bot topic.
    Topic(i32),
    /// A reply thread, by its thread id.
    Thread(i64),
    /// A Saved Messages topic.
    SavedTopic(i64),
}

impl QuillApp {
    /// The list a press on `id` in the view in place starts from.
    pub(super) fn playlist_source_in_view(&self, chat: ChatId, id: MessageId) -> PlaylistSource {
        let Some(session) = self.session() else {
            return PlaylistSource::Chat;
        };
        let holds = |messages: &HistoryMessages| messages.get(&id.0).is_some();
        if session.is_saved_messages(chat)
            && let Some(view) = session.threads.saved.sublist.as_ref()
            && holds(&view.history.messages)
        {
            return PlaylistSource::SavedTopic(view.topic_id);
        }
        if session.open_chat_id() != Some(chat) {
            return PlaylistSource::Chat;
        }
        if let Some(thread) = session.thread_for_chat(chat)
            && holds(&thread.history.messages)
        {
            return PlaylistSource::Thread(thread.thread_id);
        }
        session
            .open_forum_topic()
            .filter(|topic| {
                session
                    .threads
                    .topic_histories
                    .get(&(chat.0, *topic))
                    .is_some_and(|history| holds(&history.messages))
            })
            .map_or(PlaylistSource::Chat, PlaylistSource::Topic)
    }

    /// The rows the playlist steps through: the list the playing track was
    /// started from, while it is loaded; else the chat's history, or the
    /// topic holding the track when the history does not.
    pub(super) fn playlist_messages(&self, chat: ChatId) -> Option<&HistoryMessages> {
        let session = self.session()?;
        let main = || session.histories.get(&chat.0).map(|h| &h.messages);
        let Some(track) = self
            .playback
            .active
            .track()
            .filter(|track| track.chat == Some(chat))
        else {
            return main();
        };
        let started_from = match track.source {
            PlaylistSource::Chat => None,
            PlaylistSource::Topic(topic) => session
                .threads
                .topic_histories
                .get(&(chat.0, topic))
                .map(|history| &history.messages),
            PlaylistSource::Thread(thread_id) => session
                .views_shown()
                .filter_map(|view| view.thread)
                .find(|thread| thread.chat_id == chat && thread.thread_id == thread_id)
                .map(|thread| &thread.history.messages),
            PlaylistSource::SavedTopic(topic) => session
                .views_shown()
                .filter_map(|view| view.saved_sublist)
                .find(|view| view.topic_id == topic && session.is_saved_messages(chat))
                .map(|view| &view.history.messages),
        };
        started_from
            .filter(|messages| messages.get(&track.id.0).is_some())
            .or_else(|| session.loaded_history_holding(chat, track.id))
            .or_else(main)
    }
}
