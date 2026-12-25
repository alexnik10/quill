//! Moving between Saved Messages views and "View as Chats / Messages",
//! each asked about first while a message records (`recording_leave`).
#![deny(clippy::indexing_slicing)]

use gpui_kit::Context;
use quill::ids::{ChatId, TopicId};
use quill::lang::{keys, tr};

use super::app::QuillApp;
use super::recording_leave::MoveTo;
use super::saved_sublists::restart_saved_topics;
use super::status_note::StatusNote;

impl QuillApp {
    pub(super) fn saved_back(&mut self, cx: &mut Context<Self>) {
        let tag_filter = self
            .session()
            .is_some_and(|s| s.threads.saved.tag_search.is_some());
        if !tag_filter && self.hold_move(MoveTo::Elsewhere, cx, |this, _, cx| this.saved_back(cx)) {
            return;
        }
        let tag = self
            .session()
            .is_some_and(|s| s.threads.saved.tag_search.is_some());
        if let Some(live) = self.live.as_mut() {
            if tag {
                live.driver.clear_saved_tag_filter();
            } else {
                live.driver.close_saved_sublist();
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            if tag {
                session.clear_saved_tag_search();
            } else {
                session.close_saved_sublist();
            }
        }
        cx.notify();
    }

    /// "View as Chats" / "View as Messages" for the open chat.
    pub(super) fn set_chat_view_as_topics_ui(
        &mut self,
        chat_id: ChatId,
        view_as_topics: bool,
        cx: &mut Context<Self>,
    ) {
        // With a topic or sublist open the other view leaves it.
        let in_topic = self
            .open_conversation()
            .is_some_and(|open| open.chat_id == chat_id && open.topic != TopicId::None);
        if in_topic
            && self.hold_move(MoveTo::Elsewhere, cx, move |this, _, cx| {
                this.set_chat_view_as_topics_ui(chat_id, view_as_topics, cx)
            })
        {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            if live
                .driver
                .toggle_view_as_topics(chat_id, view_as_topics)
                .is_err()
            {
                self.set_note(StatusNote::error(tr(
                    keys::Q_PEOPLE_COULD_NOT_CHANGE_THE_VIEW,
                )));
            } else if view_as_topics && live.driver.session.is_saved_messages(chat_id) {
                restart_saved_topics(&mut live.driver, &self.screen.dialogs.saved_asked);
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.set_chat_view_as_topics(chat_id.0, view_as_topics);
        }
        cx.notify();
    }

    pub(super) fn open_saved_sublist_ui(&mut self, topic_id: i64, cx: &mut Context<Self>) {
        if self.hold_move(MoveTo::Elsewhere, cx, move |this, _, cx| {
            this.open_saved_sublist_ui(topic_id, cx)
        }) {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            if live.driver.open_saved_sublist(topic_id).is_err() {
                self.set_note(StatusNote::error(tr(
                    keys::Q_PEOPLE_COULD_NOT_OPEN_THE_SAVED,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.open_saved_sublist(topic_id);
        }
        cx.notify();
    }
}
