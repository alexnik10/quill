//! Screenshot demos for Repost to Story, on the demo channel's long post.
//!
//! - `ready-story-repost-box`: the share box of the post, its "Repost to
//!   Story" row on top.
//! - `ready-story-repost`: the story editor on the post's card (the row
//!   pressed).
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::composer::ForwardDraft;
use quill::ids::{ChatId, MessageId, TopicId};

register_demos![
    DemoSpec::chats(
        "ready-story-repost-box",
        "screenshot demo — the share box of a channel post with Repost to Story"
    )
    .setup(QuillApp::demo_story_repost_box),
    DemoSpec::chats(
        "ready-story-repost",
        "screenshot demo — a channel post reposted into the story editor"
    )
    .setup(QuillApp::demo_story_repost),
];

impl QuillApp {
    fn demo_story_repost_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_post_summary(window, cx);
        if let Some(draft) =
            ForwardDraft::from_message(ChatId(13), TopicId::None, MessageId(260), false)
        {
            self.share.forward = crate::ui::forward_stage::ForwardStage::Selecting(draft);
        }
        self.open_forward_picker(window, cx);
    }

    fn demo_story_repost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_story_repost_box(window, cx);
        self.repost_to_story(window, cx);
    }
}
