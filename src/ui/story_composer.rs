//! story composer overlay.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::dismiss_layer::DismissLayer;
use super::pressable::PressableDiv;
use super::status_note::StatusNote;
use super::*;
use gpui_kit::TestSupportExt;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::state::StoryPostState;
use quill::story_composer::{
    ComposerStage, StoryComposer, StoryExpiry, StoryMedia, StoryMediaKind, StoryPrivacy,
};
use quill::telegram::envelope::CanPostStoryResult;
use quill::telegram::requests::input_story_content;

impl QuillApp {
    /// Phase 9.3: open the story composer (tray "+" tile). Resets the
    /// server-side round-trip state so a reopened composer doesn't show
    /// the previous post's outcome. Phase 9.5: also fetches
    /// `getChatsToPostStories` for the "post as" picker.
    pub(super) fn open_story_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.story_composer_still_out(cx) {
            return;
        }
        *self.stories.composer = StoryComposer::open();
        self.stories
            .composer_caption
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.stories
            .composer_user_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        // Phase 9.4: reset the area inputs too.
        self.stories
            .composer_link
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.stories
            .composer_reaction
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(live) = self.live.as_mut() {
            live.driver.session.stories.post = StoryPostState::default();
            // Phase 9.5: eligible "post as" chats (channels/supergroups).
            let _ = live.driver.get_chats_to_post_stories();
        }
        if let Some(session) = self.demo_session.as_mut() {
            session.stories.post = StoryPostState::default();
        }
        self.note_story_composer_opened(None, cx);
        cx.notify();
    }

    /// Phase 9.5: open the composer in edit mode for a posted story.
    /// Caption + area inputs are prefilled from the cached story; the
    /// media path stays empty (keep current content unless replaced).
    pub(super) fn open_story_edit(
        &mut self,
        poster_chat_id: i64,
        story_id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.story_composer_still_out(cx) {
            return;
        }
        *self.stories.composer = StoryComposer::open_edit(poster_chat_id, story_id);
        let (caption, link_url, reactions) = self
            .session()
            .and_then(|s| s.stories.stories.get(&(poster_chat_id, story_id)))
            .map(|story| {
                (
                    story.caption.clone(),
                    story.area_link_url.clone().unwrap_or_default(),
                    story.area_reaction_emojis.join(" "),
                )
            })
            .unwrap_or_default();
        self.stories
            .composer_caption
            .update(cx, |input, cx| input.set_value(&caption, window, cx));
        self.stories
            .composer_link
            .update(cx, |input, cx| input.set_value(&link_url, window, cx));
        self.stories
            .composer_reaction
            .update(cx, |input, cx| input.set_value(&reactions, window, cx));
        self.note_story_composer_opened(None, cx);
        cx.notify();
    }

    /// Phase 9.5: open the composer in repost mode for a source story.
    /// The new post carries `postStory.from_story_full_id`.
    pub(super) fn open_story_repost(
        &mut self,
        poster_chat_id: i64,
        story_id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.story_composer_still_out(cx) {
            return;
        }
        *self.stories.composer = StoryComposer::open_repost(poster_chat_id, story_id);
        self.stories
            .composer_caption
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.stories
            .composer_user_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.stories
            .composer_link
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.stories
            .composer_reaction
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(live) = self.live.as_mut() {
            live.driver.session.stories.post = StoryPostState::default();
            let _ = live.driver.get_chats_to_post_stories();
        }
        if let Some(session) = self.demo_session.as_mut() {
            session.stories.post = StoryPostState::default();
        }
        self.note_story_composer_opened(None, cx);
        cx.notify();
    }

    /// A press of Post or Save is still out: another composer opening now
    /// would replace the one whose request reports it, so it waits and says
    /// why (the same line as Close).
    fn story_composer_still_out(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.stories.composer.stage.in_flight() {
            return false;
        }
        self.set_note(StatusNote::info(tr(keys::Q_MEDIA_STILL_POSTING_STORY)));
        cx.notify();
        true
    }

    /// Phase 9.3: close the story composer (Escape / backdrop / Close). A
    /// press that is out keeps it open: closing would drop the request that
    /// reports a failed edit or check (`story_composer_upkeep`). A composer
    /// with changes asks first (`story_posting.rs`).
    pub(super) fn close_story_composer(&mut self, cx: &mut Context<Self>) {
        // Not silent: the status line says what it waits on, and the press
        // says why the box stays.
        if self.story_composer_still_out(cx) {
            return;
        }
        // Over the story editor, the send box goes back to the edit.
        if self.stories.editor.is_some() {
            self.story_editor_back(cx);
            return;
        }
        if self.story_composer_asks_to_close(cx) {
            return;
        }
        self.end_story_composer(cx);
    }

    /// The composer is done (a saved edit) or its screen goes: closes it
    /// whatever stage it was in.
    pub(super) fn end_story_composer(&mut self, cx: &mut Context<Self>) {
        self.stories.editor = None;
        self.stories.composer.close();
        self.forget_story_composer_opening();
        cx.notify();
    }

    /// Phase 9.3: Post pressed — validate the path, then run the
    /// `canPostStory` eligibility check. The render tick converts the
    /// answer into a `postStory` or an ineligible reason
    /// (`story_composer_after_check`). Phase 9.5: in edit mode the
    /// media path is optional (empty = keep content) and the save goes
    /// straight to `editStory` — no eligibility check.
    pub(super) fn story_composer_post(&mut self, cx: &mut Context<Self>) {
        // A press is already being answered (or the story is posted): the
        // button is disabled meanwhile; this guards a stale-snapshot race
        // from re-running canPostStory→postStory, or posting the media twice.
        if self.stories.composer.stage.busy() {
            return;
        }
        let media = self.stories.composer.media.clone();
        // Phase 9.4: the link URL check runs up front so a typo surfaces
        // locally instead of failing the post.
        let (link_url, _) = self.story_area_text(cx);
        let is_edit = self.stories.composer.is_edit();
        let error = if !is_edit && media.is_none() {
            Some(tr(keys::Q_MEDIA_CHOOSE_A_PHOTO_OR_VIDEO))
        } else if media
            .as_ref()
            .is_some_and(|media| !std::path::Path::new(&media.path).is_file())
        {
            Some(tr(keys::Q_MEDIA_FILE_MOVED_CHOOSE_AGAIN))
        } else if !is_edit && self.stories.composer.needs_users() {
            Some(tr(keys::Q_MEDIA_PICK_AT_LEAST_ONE_USER))
        } else {
            StoryComposer::link_url_error(&link_url)
        };
        if let Some(error) = error {
            self.stories.composer.set_error(error);
            cx.notify();
            return;
        }
        if is_edit {
            self.story_composer_save_edit(cx, media.as_ref());
            return;
        }
        // Phase 9.5: the check runs on the "post as" chat — own stories
        // when `as_chat_id` is `None`. Computed before the mutable
        // `live` borrow below.
        let target = self.story_composer_target_chat();
        if let Some(live) = self.live.as_mut() {
            self.screen.stories.composer.clear_error();
            live.driver.session.stories.post.check.clear();
            // The stage is entered only once the check went out, with its
            // request: a failed send leaves the composer as it was.
            match live.driver.check_can_post_story(target) {
                Ok(request) => {
                    self.screen.stories.composer.stage =
                        ComposerStage::Checking { request, target };
                }
                Err(_) => {
                    self.stories
                        .composer
                        .set_error(tr(keys::Q_MEDIA_COULD_NOT_CHECK_POSTING_ELIGIBILITY));
                }
            }
        } else if self.demo_session.is_some() {
            self.stories
                .composer
                .set_error(tr(keys::Q_MEDIA_DEMO_POSTING_RUNS_WITH_LIVE));
        }
        cx.notify();
    }

    /// The link area URL and the suggested-reaction emoji as typed; none
    /// when the editor placed the areas.
    pub(super) fn story_area_text(&self, cx: &App) -> (String, String) {
        if self.stories.composer.areas_from_editor() {
            return (String::new(), String::new());
        }
        (
            self.stories
                .composer_link
                .read(cx)
                .value()
                .trim()
                .to_string(),
            self.stories
                .composer_reaction
                .read(cx)
                .value()
                .trim()
                .to_string(),
        )
    }

    /// Phase 9.5: the chat the current composer post targets — the
    /// "post as" channel/supergroup, or the user's own story chat.
    pub(super) fn story_composer_target_chat(&self) -> ChatId {
        let me = self.session().and_then(|s| s.my_user_id).unwrap_or(0);
        self.stories
            .composer
            .post_as()
            .map(ChatId)
            .unwrap_or(ChatId(me))
    }

    /// Phase 9.5: Save pressed in edit mode — send `editStory` with
    /// `null` for every unchanged field (no new media = keep; areas
    /// only change together with new media, per `td_api.tl:13732`).
    pub(super) fn story_composer_save_edit(
        &mut self,
        cx: &mut Context<Self>,
        media: Option<&StoryMedia>,
    ) {
        let Some((poster_chat_id, story_id)) = self.stories.composer.edit_target() else {
            return;
        };
        let caption = self.stories.composer_caption.read(cx).value().to_string();
        let content = media.map(|media| input_story_content(media.kind, &media.path));
        // Areas can't be edited unless the content changes — keep them
        // untouched when the media is kept.
        let (link_url, reactions) = self.story_area_text(cx);
        let areas = media.map(|media| {
            media
                .areas
                .clone()
                .unwrap_or_else(|| StoryComposer::areas_json(&link_url, &reactions))
        });
        let Some(live) = self.live.as_mut() else {
            self.stories
                .composer
                .set_error(tr(keys::Q_MEDIA_DEMO_EDITING_RUNS_WITH_LIVE));
            cx.notify();
            return;
        };
        self.screen.stories.composer.clear_error();
        match live.driver.edit_story(
            ChatId(poster_chat_id),
            story_id,
            content,
            areas,
            Some(&caption),
        ) {
            Ok(request) => self.stories.composer.stage = ComposerStage::Saving { request },
            Err(_) => {
                self.stories
                    .composer
                    .set_error(tr(keys::Q_MEDIA_COULD_NOT_SEND_THE_EDIT));
            }
        }
        cx.notify();
    }

    /// Phase 9.3: the `canPostStory` answer landed (render tick) — post
    /// when eligible, otherwise surface the reason in the composer.
    /// Phase 9.5: posts to the "post as" target chat and carries the
    /// repost source (`from_story_full_id`).
    pub(super) fn story_composer_after_check(
        &mut self,
        target: ChatId,
        answer: Result<CanPostStoryResult, String>,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Err(error) => self.stories.composer.set_error(error),
            Ok(result) => {
                // The inputs stay live while the check runs: what they hold
                // now is what is checked and posted.
                let (link_url, _) = self.story_area_text(cx);
                if !result.can_post() {
                    self.stories.composer.set_error(result.user_message());
                    if let Some(kind) = result.premium_limit() {
                        self.show_premium_limit(kind, 0, cx);
                    }
                } else if let Some(error) = StoryComposer::link_url_error(&link_url) {
                    // The inputs stay live while the check runs, and the
                    // areas are read from them below: a link edited since
                    // the press is checked again, as at the press, so a
                    // typo shows here instead of failing the post.
                    self.stories.composer.set_error(error);
                } else {
                    // Phase 9.5: `target` is the chat the check was asked for,
                    // so the post goes where the eligibility was computed.
                    self.post_story_after_check(target, cx);
                }
            }
        }
        cx.notify();
    }

    /// "Choose a file": the native file dialog for the story's photo or
    /// video.
    pub(super) fn choose_story_media(&mut self, cx: &mut Context<Self>) {
        // The pick belongs to the composer that asked: another one opened
        // meanwhile (or none) does not take it.
        let asked = self.stories.composer.id;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(keys::ATTACH_PHOTO_OR_VIDEO).into()),
        });
        self.spawn_screen(cx, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    this.take_story_media_asked_by(asked, &[path], cx);
                });
            }
        })
        .detach();
    }

    /// A pick the composer `asked` (its id) opened the dialog for: dropped
    /// when that composer is gone.
    pub(super) fn take_story_media_asked_by(
        &mut self,
        asked: u64,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        if self.stories.composer.id == asked {
            self.take_story_media(paths, cx);
        }
    }

    /// A pick or a drop: the first photo or video among `paths` becomes
    /// the story's media.
    pub(super) fn take_story_media(
        &mut self,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        // A photo for a new story or a repost opens the editor on it
        // (tdesktop opens every picked story photo in its editor).
        if !self.stories.composer.is_edit()
            && self.stories.composer.repost_source().is_none()
            && self.stories.editor.is_none()
            && paths
                .iter()
                .any(|path| self.open_story_editor(path.clone(), cx))
        {
            return;
        }
        let composer = &mut self.stories.composer;
        if !paths.iter().any(|path| composer.pick_media(path)) {
            composer.set_error(tr(keys::Q_MEDIA_ONLY_PHOTOS_AND_VIDEOS_STORIES));
        }
        cx.notify();
    }

    /// Phase 9.3: one status line for the composer — local validation
    /// errors first, then the server-side pending / succeeded / failed
    /// outcome, then the eligibility check state.
    pub(super) fn story_composer_status(&self) -> Option<String> {
        let composer = &self.stories.composer;
        if let Some(error) = composer.error() {
            return Some(format!("✗ {error}"));
        }
        // Phase 9.5: edit-mode save state — the tick closes the
        // composer on success or moves the failure into the composer's error line.
        match &composer.stage {
            ComposerStage::Saving { .. } => Some(tr(keys::Q_MEDIA_SAVING).into()),
            ComposerStage::Checking { .. } => Some(tr(keys::Q_MEDIA_CHECKING_ELIGIBILITY).into()),
            ComposerStage::Mixing { .. } => Some(tr(keys::STORY_PREPARING_VIDEO).into()),
            // A "Post as" list that failed to load says so under the
            // picker (`post_as`), not here.
            ComposerStage::Closed | ComposerStage::Editing | ComposerStage::Failed(_) => None,
        }
    }

    /// Phase 9.3: toggle a contact in the composer's "Selected users" set.
    pub(super) fn toggle_story_composer_user(&mut self, user_id: i64, cx: &mut Context<Self>) {
        self.stories.composer.toggle_user(user_id);
        cx.notify();
    }

    /// Phase 9.3: the story composer overlay — the media drop area (click
    /// for the native file dialog), caption, the 4-way privacy selector
    /// with a contact picker for "Selected users", and the Post button.
    /// `canPostStory` is checked on every Post press; the status line
    /// shows the honest pending / succeeded / failed states.
    pub(super) fn story_composer_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let media = self.stories.composer.media.clone();
        // Phase 9.5: edit / repost modes reshape the composer — edit
        // hides privacy + expiry + toggles (`editStory` has no such
        // fields); the areas are only editable when the media is being
        // replaced (schema: areas can't change unless content does).
        let is_edit = self.stories.composer.is_edit();
        let is_repost = self.stories.composer.repost_source().is_some();
        let show_privacy = !is_edit && self.stories.composer.post_as().is_none();
        let areas_editable =
            (!is_edit || media.is_some()) && !self.stories.composer.areas_from_editor();
        let title = if is_edit {
            tr(keys::Q_MEDIA_EDIT_STORY)
        } else if is_repost {
            tr(keys::Q_MEDIA_REPOST_STORY)
        } else {
            tr(keys::STORY_POST_TITLE)
        };

        let hint = |text: &'static str, color: Rgba| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .p_3()
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_sm()
                        .text_color(color)
                        .child(text),
                )
                .into_any_element()
        };
        let preview_body = match &media {
            Some(media) if media.kind == StoryMediaKind::Photo => {
                img(std::path::Path::new(&media.path))
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(move || hint(tr(keys::Q_MEDIA_COULD_NOT_RENDER), text_bright()))
                    .into_any_element()
            }
            Some(_) => hint(tr(keys::Q_MEDIA_VIDEO_UPLOADS_THE_FULL_FILE), text_bright()),
            None if is_edit => hint(tr(keys::Q_MEDIA_STORY_KEEPS_CURRENT_MEDIA), text_muted()),
            None => hint(tr(keys::Q_MEDIA_DROP_OR_CLICK_STORY_MEDIA), text_muted()),
        };
        // Click for the file dialog, or drop a file from the desktop.
        let preview = div()
            .id("story-composer-preview")
            .role(gpui_kit::Role::Button)
            .aria_label(tr(keys::ATTACH_PHOTO_OR_VIDEO))
            .tab_index(0)
            .cursor_pointer()
            .w(px(180.))
            .h(px(240.))
            .rounded_md()
            .overflow_hidden()
            .border_1()
            .border_color(transparent_black())
            .bg(bg_deep())
            .drag_over::<ExternalPaths>(|style, _, _, _| style.border_color(accent()))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.take_story_media(paths.paths(), cx);
            }))
            .on_click(cx.listener(|this, _, _, cx| this.choose_story_media(cx)))
            .child(preview_body);
        let file_name = media.as_ref().and_then(|media| {
            std::path::Path::new(&media.path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        });
        let media_row = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(text_muted())
                    .when_some(file_name, |this, name| this.child(name)),
            )
            .when(is_edit && media.is_some(), |this| {
                this.child(
                    Button::new("story-composer-keep-media")
                        .ghost()
                        .small()
                        .label(tr(keys::Q_MEDIA_KEEP_CURRENT_MEDIA))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stories.composer.media = None;
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("story-composer-choose-media")
                    .small()
                    .label(if media.is_some() || is_edit {
                        tr(keys::Q_MEDIA_REPLACE)
                    } else {
                        tr(keys::CHOOSE_FILE)
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.choose_story_media(cx))),
            );

        // Phase 6: kit RadioGroup (was: buttons with a ☑/☐ prefix).
        // Controlled: the chosen index writes the value.
        let composer_privacy_selected = StoryPrivacy::ALL
            .iter()
            .position(|option| self.stories.composer.privacy == *option);
        let privacy = div().flex().flex_col().gap_1().child(
            RadioGroup::vertical("story-composer-privacy")
                .selected_index(composer_privacy_selected)
                .children(StoryPrivacy::ALL.iter().map(|option| {
                    Radio::new(format!("story-composer-privacy-{}", option.label()))
                        .label(option.label())
                }))
                .on_click(cx.listener(move |this, &ix, _, cx| {
                    if let Some(&privacy) = StoryPrivacy::ALL.get(ix) {
                        this.stories.composer.privacy = privacy;
                    }
                    this.stories.composer.clear_error();
                    cx.notify();
                })),
        );

        let users_picker: Option<AnyElement> =
            (self.stories.composer.privacy == StoryPrivacy::SelectedUsers).then(|| {
                let query = self.stories.composer_user_search.read(cx).value();
                let rows = self.g1_contact_rows(&query, cx);
                let selected = self.stories.composer.selected_user_ids.clone();
                let mut list = div()
                    .id("story-composer-users")
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(160.))
                    .overflow_y_scroll();
                if rows.is_empty() {
                    list = list.child(
                        div()
                            .text_sm()
                            .text_color(text_muted())
                            .child(tr(keys::Q_MEDIA_NO_CONTACTS_FOUND)),
                    );
                }
                for row in rows.iter().take(50) {
                    list = list.child(self.g1_contact_checkbox(
                        "story-composer".to_string(),
                        row,
                        selected.contains(&row.user_id),
                        row.user_id,
                        cx,
                    ));
                }
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        Textarea::new(&self.stories.composer_user_search)
                            .aria_label(tr(keys::Q_MEDIA_SEARCH_STORY_RECIPIENTS))
                            .h(px(32.)),
                    )
                    .child(list)
                    .into_any_element()
            });

        // Phase 6: kit RadioGroup (was: buttons with a ☑/☐ prefix).
        // Controlled: the chosen index writes the value.
        let composer_expiry_selected = StoryExpiry::ALL
            .iter()
            .position(|option| self.stories.composer.expiry == *option);
        let expiry = div().flex().flex_col().gap_1().child(
            RadioGroup::horizontal("story-composer-expiry")
                .selected_index(composer_expiry_selected)
                .children(StoryExpiry::ALL.iter().map(|option| {
                    Radio::new(format!("story-composer-expiry-{}", option.label()))
                        .label(option.label())
                }))
                .on_click(cx.listener(move |this, &ix, _, cx| {
                    if let Some(&expiry) = StoryExpiry::ALL.get(ix) {
                        this.stories.composer.expiry = expiry;
                    }
                    this.stories.composer.clear_error();
                    cx.notify();
                })),
        );

        let toggles = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                // Phase 6: kit Checkboxes (were: ghost buttons with ☑/☐
                // labels). Controlled: write the requested value, keep
                // clearing the error line on change.
                Checkbox::new("story-composer-post-to-chat-page")
                    .label(tr(keys::Q_MEDIA_POST_TO_CHAT_PAGE_KEEP))
                    .checked(self.stories.composer.post_to_chat_page)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.stories.composer.post_to_chat_page = on;
                        this.stories.composer.clear_error();
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("story-composer-protect-content")
                    .label(tr(keys::Q_MEDIA_PROTECT_CONTENT_NO_FORWARDING))
                    .checked(self.stories.composer.protect_content)
                    .on_click(cx.listener(|this, &on, _, cx| {
                        this.stories.composer.protect_content = on;
                        this.stories.composer.clear_error();
                        cx.notify();
                    })),
            );

        let status = self.story_composer_status();
        let busy = self.stories.composer.stage.busy();

        // Phase 9.5: "Post as" picker — the user's own stories plus the
        // channels/supergroups from `getChatsToPostStories`. Disabled
        // while a check/post is in flight so the eligibility answer
        // always matches the target chat.
        let post_as: Option<AnyElement> = (!is_edit).then(|| {
            let post_as_error: Option<String> = self
                .session()
                .and_then(|session| session.stories.post_as.error().map(str::to_owned));
            let as_chats: Vec<(i64, String)> = self
                .session()
                .map(|session| {
                    session
                        .stories
                        .post_as
                        .data()
                        .into_iter()
                        .flatten()
                        .map(|id| {
                            let title = session
                                .chats
                                .get(id)
                                .map(|chat| chat.title.clone())
                                .unwrap_or_else(|| {
                                    tr_with(keys::Q_MEDIA_CHAT, &[("id", &id.to_string())])
                                });
                            (*id, title)
                        })
                        .collect()
                })
                .unwrap_or_default();
            // Phase 6: kit RadioGroup (was: buttons with a ☑/☐ prefix).
            // Controlled: the chosen index writes the value. Index 0 is
            // "Myself", the rest are the eligible chats.
            let as_selected: Option<usize> = match self.stories.composer.post_as() {
                None => Some(0),
                Some(chat_id) => as_chats
                    .iter()
                    .position(|(id, _)| *id == chat_id)
                    .map(|ix| ix + 1),
            };
            let picker = RadioGroup::vertical("story-composer-as")
                .selected_index(as_selected)
                .disabled(busy)
                .children(
                    std::iter::once(
                        Radio::new("story-composer-as-self").label(tr(keys::Q_MEDIA_MYSELF)),
                    )
                    .chain(as_chats.iter().map(|(chat_id, title)| {
                        Radio::new(format!("story-composer-as-{chat_id}")).label(title.clone())
                    })),
                )
                .on_click(cx.listener(move |this, &ix: &usize, _, cx| {
                    let chosen = if ix == 0 {
                        Some(None)
                    } else {
                        ix.checked_sub(1)
                            .and_then(|at| as_chats.get(at))
                            .map(|chat| Some(chat.0))
                    };
                    if let Some(chosen) = chosen {
                        this.stories.composer.set_post_as(chosen);
                    }
                    this.stories.composer.clear_error();
                    cx.notify();
                }));
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(text_muted())
                        .child(tr(keys::Q_MEDIA_POST_AS)),
                )
                .child(picker)
                .children(
                    post_as_error.map(|error| div().text_xs().text_color(danger()).child(error)),
                )
                .into_any_element()
        });

        DismissLayer::new(
            "story-composer-overlay",
            cx.listener(|this, _, _, cx| this.close_story_composer(cx)),
        )
        .layer(|layer| layer.flex().items_center().justify_center().bg(scrim()))
        .content(
            div()
                .id("story-composer-panel")
                .test_support()
                .flex()
                .flex_col()
                .gap_2()
                .p_4()
                .max_w(px(480.))
                .max_h_full()
                // Phase 9.4: the options section outgrew the window —
                // scroll instead of clipping the Post button.
                .overflow_y_scroll()
                .rounded_lg()
                .bg(bg_canvas())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().font_semibold().text_color(text_bright()).child(title))
                        .child(
                            div()
                                .id("story-composer-close")
                                .role(gpui_kit::Role::Button)
                                .aria_label(tr(keys::Q_MEDIA_CLOSE_STORY_COMPOSER))
                                .tab_index(0)
                                .cursor_pointer()
                                .pressable(cx.theme())
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .text_color(text_bright())
                                .child(tr(keys::CLOSE))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_story_composer(cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(preview)
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(media_row)
                                .children(self.story_music_row(cx))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(text_muted())
                                        .child(tr(keys::Q_MEDIA_CAPTION)),
                                )
                                .child(
                                    Textarea::new(&self.stories.composer_caption)
                                        .aria_label(tr(keys::Q_MEDIA_STORY_CAPTION))
                                        .h(px(64.)),
                                ),
                        ),
                )
                // Phase 9.5: the "post as" picker (new posts and
                // reposts only); privacy is hidden in edit mode and
                // for channel/supergroup posts (server-ignored there
                // — `postStory`, td_api.tl:13715).
                .when_some(post_as, |this, picker| this.child(picker))
                .when(show_privacy, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(text_muted())
                            .child(tr(keys::Q_MEDIA_WHO_CAN_SEE_IT)),
                    )
                    .child(privacy)
                })
                .when_some(users_picker.filter(|_| show_privacy), |this, picker| {
                    this.child(picker)
                })
                // Phase 9.4: expiry, areas (link + suggested-reaction
                // stickers), and the post-to-chat-page /
                // protect-content toggles. Phase 9.5: expiry and the
                // toggles have no `editStory` fields — hidden in edit
                // mode; areas only apply when the media is replaced.
                .when(!is_edit, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(text_muted())
                            .child(tr(keys::Q_MEDIA_EXPIRES_AFTER)),
                    )
                    .child(expiry)
                })
                .when(areas_editable, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(text_muted())
                            .child(tr(keys::Q_MEDIA_STORY_STICKERS)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(text_muted())
                            .child(tr(keys::Q_MEDIA_LINK_STICKER_URL)),
                    )
                    .child(
                        Textarea::new(&self.stories.composer_link)
                            .aria_label(tr(keys::Q_MEDIA_STORY_LINK))
                            .h(px(32.)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(text_muted())
                            .child(tr(keys::Q_MEDIA_REACTION_STICKERS_EMOJI_SPACE_SEPARATED)),
                    )
                    .child(
                        Textarea::new(&self.stories.composer_reaction)
                            .aria_label(tr(keys::Q_MEDIA_STORY_REACTION_EMOJI))
                            .h(px(32.)),
                    )
                })
                .when(!is_edit, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(text_muted())
                            .child(tr(keys::Q_MEDIA_OPTIONS)),
                    )
                    .child(toggles)
                })
                .when_some(status, |this, status| {
                    this.child(div().text_sm().text_color(text_bright()).child(status))
                })
                .child(
                    Button::new("story-composer-post")
                        // Phase 9.5: the button follows the composer mode.
                        .label(if busy {
                            tr(keys::Q_MEDIA_WORKING)
                        } else if is_edit {
                            tr(keys::Q_MEDIA_SAVE_STORY)
                        } else if is_repost {
                            tr(keys::Q_MEDIA_REPOST_STORY)
                        } else {
                            tr(keys::STORY_POST_BUTTON)
                        })
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.story_composer_post(cx);
                        })),
                ),
        )
    }
}
