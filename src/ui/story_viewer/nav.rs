//! Moving through stories: within the current poster's list and, for a
//! viewer opened from the story tray, across poster boundaries the way
//! tdesktop's `subjumpFor` / `jumpFor` do (`media_stories_controller.cpp:1375-1464`).
//! Past the last story the next poster opens; back from the first, the
//! previous poster opens, or the story restarts when there is none.
#![deny(clippy::indexing_slicing)]

use super::*;
use quill::state::StoryCardView;
use quill::story_tray_walk::{StoryStep, shown_story};
use quill::story_viewer::collect_found_story_items;

impl QuillApp {
    /// The story the neighbour poster in direction `delta` (-1 or 1) opens
    /// on, whether or not it is cached yet. A poster whose story is known
    /// to be gone, waits out a failed fetch, or cannot be shown, is passed
    /// over for the next one in the walk.
    pub(in crate::ui) fn story_sibling_key(&self, delta: i32) -> Option<(ChatId, i32)> {
        let walk = self.stories.viewer.tray_walk()?;
        let session = self.session()?;
        let now = self.stories.clock.now();
        walk.neighbours(delta)
            .into_iter()
            .filter_map(|(chat_id, shown)| {
                let tray = session.stories.tray.get(&chat_id)?;
                Some((ChatId(chat_id), shown_story(tray, shown)?))
            })
            .find(|(chat, id)| match session.story_card_state(chat.0, *id) {
                StoryCardView::Loading => !session.stories.story_fetch_waiting((chat.0, *id), now),
                StoryCardView::Ready => {
                    !collect_found_story_items(&[(chat.0, *id)], &session.stories.stories)
                        .is_empty()
                }
                StoryCardView::Expired => false,
            })
    }

    /// The neighbour poster's story when it can be shown now, so a jump
    /// shows it at once (tdesktop closes the viewer on a jump to a story it
    /// does not have, `OverlayWidget::storiesJumpTo`). The one test of
    /// whether Prev / Next can cross to that poster.
    pub(in crate::ui) fn story_sibling_item(&self, delta: i32) -> Option<StoryViewerItem> {
        let (chat_id, story_id) = self.story_sibling_key(delta)?;
        let stories = &self.session()?.stories.stories;
        collect_found_story_items(&[(chat_id.0, story_id)], stories)
            .into_iter()
            .next()
    }

    fn plan_story_step(&self, delta: i32) -> StoryStep {
        self.stories.viewer.plan_step(
            delta,
            self.story_sibling_item(-1).is_some(),
            self.story_sibling_item(1).is_some(),
        )
    }

    /// Whether Prev / Next lead anywhere (tdesktop `subjumpAvailable`).
    pub(in crate::ui) fn story_step_available(&self, delta: i32) -> bool {
        matches!(
            self.plan_story_step(delta),
            StoryStep::Within(_) | StoryStep::Poster(_)
        )
    }

    /// Prev / Next, the arrow keys and auto-advance. A step past the last
    /// story with no poster after it closes the viewer, like tdesktop's
    /// Right key and `updatePlayback`.
    pub(in crate::ui) fn step_story_viewer(&mut self, delta: i32, cx: &mut Context<Self>) {
        let prev = self.stories.viewer.current().map(StoryViewerItem::key);
        match self.plan_story_step(delta) {
            StoryStep::Within(index) => self.stories.viewer.step_to(index),
            StoryStep::Restart => {}
            StoryStep::Poster(delta) => return self.jump_story_poster(delta, cx),
            StoryStep::End => return self.close_story_viewer(cx),
        }
        self.story_changed(prev, cx);
    }

    /// Open the neighbour poster's story (tdesktop `jumpFor`; also a click
    /// on a sibling preview). The list and the walk switch together, or
    /// not at all.
    pub(in crate::ui) fn jump_story_poster(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(target) = self.story_sibling_item(delta) else {
            return;
        };
        let (chat_id, story_id) = target.key();
        let Some(session) = self.session() else {
            return;
        };
        let Some(mut walk) = self.stories.viewer.tray_walk().cloned() else {
            return;
        };
        let sources = session.story_walk_sources(walk.list());
        if !walk.show(&sources, chat_id.0, story_id) {
            return;
        }
        let items = session
            .stories
            .tray
            .get(&chat_id.0)
            .map(|tray| collect_story_items(chat_id, tray, &session.stories.stories))
            .unwrap_or_default();
        let Some(index) = items.iter().position(|item| item.key() == target.key()) else {
            return;
        };
        let prev = self.stories.viewer.current().map(StoryViewerItem::key);
        self.stories.viewer.switch_poster(walk, items, index);
        self.story_changed(prev, cx);
    }

    /// A new current story (or the same one restarted): tell TDLib which
    /// story is open, drop the per-story panels and restart playback.
    fn story_changed(&mut self, prev: Option<(ChatId, i32)>, cx: &mut Context<Self>) {
        let next = self.stories.viewer.current().map(StoryViewerItem::key);
        if prev.is_some() && next.is_some() {
            self.switch_open_story(prev, next);
        }
        // The user moved on: a press still waiting for its story is dropped.
        self.stories.viewer.stop_waiting();
        self.replace_story_item(prev, next, cx);
        self.stories.video.retry();
        let now = self.stories.clock.now();
        self.stories.playback.start(now);
        self.sync_story_video(cx);
        self.ensure_story_tick(cx);
        self.ensure_story_download(cx);
        self.fetch_story_repost_origin();
        if let Some(areas) = self.current_story().map(|story| story.areas) {
            for area in areas {
                if let quill::telegram::envelope::StoryAreaKind::Message {
                    chat_id,
                    message_id,
                } = area.kind
                {
                    self.record_story_repost_message_view(
                        quill::ids::ChatId(chat_id),
                        quill::ids::MessageId(message_id),
                    );
                }
            }
        }
        self.ensure_story_custom_emoji_downloads();
        self.sync_live_story(cx);
        self.notify_story(cx);
        cx.notify();
    }

    /// The story the viewer showed is left: the viewer moved to another
    /// one, opened another over it, or closed. Everything opened over it
    /// goes with it (`StoryUi::leave_item`): its reply and the recording
    /// or panel the reply opened, the reaction picker, the Report and
    /// viewers flows, the statistics, share, cover and privacy editors,
    /// the pause and the result lines. A reply typed or recorded for one
    /// story is never sent to the next, and an editor never saves the
    /// story it was opened on while another is shown.
    /// Empty the reply and live comment fields. They are one field each
    /// for the whole viewer, so a draft is the story's only while that
    /// story shows. Emptying a field needs its window: the viewer draws in
    /// the main window, and this runs right after the current update,
    /// before the next key.
    pub(in crate::ui) fn clear_story_fields(&mut self, cx: &mut Context<Self>) {
        let fields = [
            self.stories.reply_input.clone(),
            self.stories.live.input.clone(),
        ];
        if fields.iter().all(|field| field.read(cx).value().is_empty()) {
            return;
        }
        let Some(main) = self.main_window.handle else {
            return;
        };
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, cx| {
                for field in fields {
                    field.update(cx, |input, cx| input.set_value("", window, cx));
                }
            });
        });
    }

    /// The viewer shows `next` where it showed `prev`: what was opened over
    /// the story goes, and for another story (not the same one restarted)
    /// so do the reply and live comment typed for the last one, which are
    /// not sent to this poster (tdesktop clears the controls on every story
    /// change). The one place a step, a jump and an open over an open
    /// viewer all go through.
    pub(in crate::ui) fn replace_story_item(
        &mut self,
        prev: Option<(ChatId, i32)>,
        next: Option<(ChatId, i32)>,
        cx: &mut Context<Self>,
    ) {
        self.leave_story_item(cx);
        if prev != next {
            self.clear_story_fields(cx);
        }
        // A Save media that finished while another story was showing says
        // so when its story is back.
        let done = self.stories.viewer.current().and_then(|item| {
            match self.stories.media_saves.get(&item.key()) {
                Some(crate::ui::stories_state::MediaSave::Done(notice)) => Some(notice.clone()),
                _ => None,
            }
        });
        if let Some(notice) = done {
            self.stories
                .with_viewer_ui(|open| open.notice = Some(notice));
        }
    }

    pub(in crate::ui) fn leave_story_item(&mut self, cx: &mut Context<Self>) {
        if !self.stories.viewer.is_open() {
            return;
        }
        // The reply row's panel and recording are the media panel's and
        // the recorder's: they read the viewer's state, so before it goes.
        self.end_story_reply(cx);
        // The Report and viewers panels are about the story they opened on:
        // a reason picked after a move would report the next story.
        self.close_story_item_panels();
        self.stories.reaction_fx.leave_story();
        self.stories.leave_item();
    }
}
