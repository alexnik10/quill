//! Music on a new story in the composer (tdesktop's story editor "Choose
//! an audio file" / "Remove Audio", `media_stories_post.cpp`): the music
//! row, reading the picked file, and the post that mixes the track into
//! the story's sound first (`quill::story_music`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_theme::{text_bright, text_muted};
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::story_composer::{ComposerStage, StoryComposer, StoryMedia};
use quill::story_music::{
    MixedStory, StoryMusicPick, StoryMusicSlot, mix_dir, mix_story_music, probe_story_music,
};
use quill::task_hold::TaskHold;
use quill::telegram::requests::StoryMusicInput;

impl QuillApp {
    /// "Choose an audio file": the file dialog, then the file is read
    /// off the UI thread; the slot holds that work until it lands.
    pub(super) fn choose_story_music(&mut self, cx: &mut Context<Self>) {
        let asked = self.stories.composer.id;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(keys::CHOOSE_AUDIO).into()),
        });
        self.spawn_screen(cx, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.read_story_music(asked, path, cx));
            }
        })
        .detach();
    }

    /// Read the picked file's length and tags for composer `asked`.
    pub(super) fn read_story_music(
        &mut self,
        asked: u64,
        path: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.stories.composer.id != asked || !self.stories.composer.is_new_story() {
            return;
        }
        let probe = cx.background_executor().spawn({
            let path = path.clone();
            async move { probe_story_music(&path) }
        });
        let reading = path.clone();
        let task = self.spawn_screen(cx, async move |this, cx| {
            let read = probe.await;
            let _ = this.update(cx, |this, cx| {
                this.story_music_read(asked, &reading, read, cx)
            });
        });
        self.stories.composer.music = StoryMusicSlot::Reading {
            path,
            _probe: TaskHold::new(task),
        };
        self.stories.composer.clear_error();
        cx.notify();
    }

    /// The read of `path` landed; only the slot still reading it takes it.
    fn story_music_read(
        &mut self,
        asked: u64,
        path: &std::path::Path,
        read: Result<StoryMusicPick, String>,
        cx: &mut Context<Self>,
    ) {
        let composer = &mut self.stories.composer;
        let current = matches!(&composer.music, StoryMusicSlot::Reading { path: reading, .. } if reading == path);
        if composer.id != asked || !current {
            return;
        }
        match read {
            Ok(pick) => composer.music = StoryMusicSlot::Picked(pick),
            Err(error) => {
                composer.music = StoryMusicSlot::Empty;
                composer.set_error(error);
            }
        }
        cx.notify();
    }

    /// The eligibility check passed: post now, or mix the music in first.
    pub(super) fn post_story_after_check(&mut self, target: ChatId, cx: &mut Context<Self>) {
        let Some(media) = self.stories.composer.media.clone() else {
            return;
        };
        let music = self
            .stories
            .composer
            .takes_music()
            .then(|| self.stories.composer.music.picked().cloned())
            .flatten();
        let (Some(music), true) = (music, self.live.is_some()) else {
            self.post_story_with(target, &media, None, cx);
            return;
        };
        let asked = self.stories.composer.id;
        let mix = cx.background_executor().spawn({
            let media = media.clone();
            async move { mix_story_music(&media, &music, &mix_dir()) }
        });
        let task = self.spawn_screen(cx, async move |this, cx| {
            let mixed = mix.await;
            let _ = this.update(cx, |this, cx| this.story_music_mixed(asked, mixed, cx));
        });
        self.stories.composer.stage = ComposerStage::Mixing {
            target,
            _job: TaskHold::new(task),
        };
        cx.notify();
    }

    /// The mix for composer `asked` is done: post the mixed story.
    fn story_music_mixed(
        &mut self,
        asked: u64,
        mixed: Result<MixedStory, String>,
        cx: &mut Context<Self>,
    ) {
        let composer = &mut self.stories.composer;
        let ComposerStage::Mixing { target, .. } = composer.stage else {
            return;
        };
        if composer.id != asked {
            return;
        }
        composer.stage = ComposerStage::Editing;
        match mixed {
            Ok(mixed) => self.post_story_with(target, &mixed.media, Some(&mixed.music), cx),
            Err(error) => composer.set_error(error),
        }
        cx.notify();
    }

    /// `postStory` with what the composer's inputs hold now.
    fn post_story_with(
        &mut self,
        target: ChatId,
        media: &StoryMedia,
        music: Option<&StoryMusicInput>,
        cx: &mut Context<Self>,
    ) {
        if self.live.is_none() {
            self.stories
                .composer
                .set_error(tr(keys::Q_MEDIA_DEMO_POSTING_RUNS_WITH_LIVE));
            return;
        }
        let (link_url, reactions) = self.story_area_text(cx);
        let from_story = self.stories.composer.repost_source();
        let caption = self
            .screen
            .stories
            .composer_caption
            .read(cx)
            .value()
            .to_string();
        let composer = &self.screen.stories.composer;
        let privacy = composer.privacy;
        let user_ids = composer.selected_user_ids.clone();
        // Phase 9.4: areas are read from the inputs as typed, so what lands
        // in the `postStory` JSON is what the UI shows.
        let areas = media
            .areas
            .clone()
            .unwrap_or_else(|| StoryComposer::areas_json(&link_url, &reactions));
        let active_period = composer.expiry.seconds();
        let is_posted_to_chat_page = composer.post_to_chat_page;
        let protect_content = composer.protect_content;
        let Some(live) = self.live.as_mut() else {
            return;
        };
        match live.driver.post_story(
            target,
            media.kind,
            &media.path,
            &caption,
            privacy,
            &user_ids,
            areas,
            active_period,
            from_story,
            is_posted_to_chat_page,
            protect_content,
            music,
        ) {
            Ok(request) => {
                // Fresh eligibility for the next post.
                live.driver.session.stories.post.check.clear();
                // The composer closes; the upload goes on in the stories
                // strip.
                self.story_post_sent(request, cx);
            }
            Err(_) => {
                self.stories
                    .composer
                    .set_error(tr(keys::Q_MEDIA_COULD_NOT_SEND_THE_POST));
            }
        }
    }

    /// The composer's music row: what is picked (or being read), with
    /// "Choose an audio file" and "Remove Audio".
    pub(super) fn story_music_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let composer = &self.stories.composer;
        if !composer.takes_music() {
            return None;
        }
        let busy = composer.stage.busy();
        let (name, about) = match &composer.music {
            StoryMusicSlot::Empty => (None, tr(keys::Q_STORY_MUSIC_ABOUT)),
            StoryMusicSlot::Reading { .. } => (None, tr(keys::Q_STORY_MUSIC_READING)),
            StoryMusicSlot::Picked(pick) => (Some(pick.name()), tr(keys::Q_STORY_MUSIC_ABOUT)),
        };
        let has_music = !matches!(composer.music, StoryMusicSlot::Empty);
        Some(
            div()
                .debug_selector(|| "story-composer-music".into())
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(gpui_kit::assets::IconName::Music)
                        .size(px(16.))
                        .text_color(text_muted())
                        .flex_none(),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .text_color(text_bright())
                                .child(name.unwrap_or_else(|| tr(keys::RIGHTS_CHAT_MUSIC).into())),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(text_muted())
                                .child(about),
                        ),
                )
                .when(has_music, |row| {
                    let remove = tr(keys::PHOTO_EDITOR_AUDIO_REMOVE);
                    row.child(
                        Button::new("story-composer-remove-music")
                            .ghost()
                            .small()
                            .icon(gpui_kit::assets::IconName::Close)
                            .disabled(busy)
                            .tooltip(remove)
                            .accessibility_label(remove)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.stories.composer.music = StoryMusicSlot::Empty;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new("story-composer-choose-music")
                        .small()
                        .disabled(busy)
                        .label(if has_music {
                            tr(keys::Q_MEDIA_REPLACE)
                        } else {
                            tr(keys::CHOOSE_AUDIO)
                        })
                        .accessibility_label(tr(keys::CHOOSE_AUDIO))
                        .on_click(cx.listener(|this, _, _, cx| this.choose_story_music(cx))),
                )
                .into_any_element(),
        )
    }
}
