//! The end of a topic list: it asks for the next page as it nears the view,
//! and shows the page in flight or its Retry. Every list of a forum's topics
//! ends with it.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::scroll_load::{NEAR_END_PX, loading_row};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{Axis, canvas};
use quill::lang::{keys, tr};
use quill::state::MoreTopics;

impl QuillApp {
    /// What follows the topics of `chat_id` in a list running along `axis`;
    /// `None` once every topic is held.
    pub(in crate::ui) fn forum_topics_tail(
        &self,
        chat_id: ChatId,
        axis: Axis,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let more = self.session()?.threads.forum_topics.more(chat_id.0);
        let tail = match more {
            MoreTopics::End => return None,
            MoreTopics::Ready { .. } => self.near_end_mark(chat_id, axis, cx),
            MoreTopics::Loading { .. } if axis == Axis::Horizontal => div()
                .flex()
                .flex_none()
                .px_3()
                .child(Spinner::new().small())
                .into_any_element(),
            MoreTopics::Loading { .. } => {
                loading_row("forum-topics-more-loading", cx).into_any_element()
            }
            MoreTopics::Failed { .. } => div()
                .flex()
                .flex_none()
                .justify_center()
                .py_1()
                .debug_selector(|| "forum-topics-more-retry".into())
                .child(
                    Button::new("forum-topics-more-retry")
                        .label(tr(keys::Q_MEDIA_RETRY))
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.load_more_forum_topics(chat_id, cx)
                        })),
                )
                .into_any_element(),
        };
        Some(tail)
    }

    fn load_more_forum_topics(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            // A send that never left marks the page failed, which also
            // changes what is drawn.
            if !matches!(live.driver.load_more_forum_topics(chat_id), Ok(None)) {
                cx.notify();
            }
        }
    }

    /// An empty mark after the last row. Once it is laid out within
    /// [`NEAR_END_PX`] of what the list's clip shows, the next page is asked
    /// for: after a scroll, and also when a page leaves the list short of its
    /// view. A failed page is not asked again from here.
    fn near_end_mark(&self, chat_id: ChatId, axis: Axis, cx: &mut Context<Self>) -> AnyElement {
        let app = cx.entity().downgrade();
        let screen = self.screen_epoch();
        canvas(
            move |bounds, window, cx| {
                let shown = window.content_mask().bounds;
                let near = match axis {
                    Axis::Vertical => bounds.top() <= shown.bottom() + px(NEAR_END_PX),
                    Axis::Horizontal => bounds.left() <= shown.right() + px(NEAR_END_PX),
                };
                if near {
                    // window-scope: the request names its own forum
                    // screen-scope: in_screen_scope below, for this screen
                    cx.defer(move |cx| {
                        let _ = app.update(cx, |this, cx| {
                            this.in_screen_scope(screen, cx, |this, cx| {
                                this.load_more_forum_topics(chat_id, cx)
                            })
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .flex_none()
        .w(px(1.))
        .h(px(1.))
        .into_any_element()
    }
}
