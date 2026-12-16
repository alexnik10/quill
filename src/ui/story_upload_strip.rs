//! Stories on their way out, in the stories strip (tdesktop
//! `Dialogs::Stories::List` upload ring and `FillSourceMenu`): the
//! poster's avatar shows the upload turning and growing, a hover offers to
//! stop it, a failed one turns red with Try Again and Remove in its menu,
//! and a finished one folds into the poster's ring.
//!
//! The posts are the session's (`StoryUploads`); this keeps their rings
//! (`quill::story_upload_ring`) and moves each post on once its stage
//! settled: a lost request fails, a finished post deletes its draft and
//! is forgotten once its ring folded.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::status_note::StatusNote;
use super::story_posting::PostingBox;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::stories_strip as metrics;

use quill::clock::Instant;
use quill::state::{Session, StoryUpload, UploadId, UploadStage};
use quill::story_ring::StoryRing;
use quill::story_upload_ring::{RingFrame, RingInk, UploadRing, UploadShown};
use quill::telegram::envelope::StoryContentView;
use std::collections::HashMap;

/// The rings of the posts the strip has seen.
#[derive(Default)]
pub(crate) struct UploadRings {
    rings: HashMap<UploadId, UploadRing>,
    /// Milliseconds count from here.
    epoch: Option<Instant>,
}

impl UploadRings {
    fn millis(&mut self, now: Instant) -> f32 {
        let epoch = *self.epoch.get_or_insert(now);
        now.saturating_duration_since(epoch).as_secs_f32() * 1000.
    }
}

/// How far the temporary story's media is uploaded, 0 to 1.
fn upload_progress(session: &Session, poster: ChatId, story_id: i32) -> f32 {
    let Some(story) = session.stories.stories.get(&(poster.0, story_id)) else {
        return 0.;
    };
    let file = match &story.content {
        StoryContentView::Photo { sizes } => sizes
            .iter()
            .max_by_key(|size| i64::from(size.width) * i64::from(size.height))
            .map(|size| size.file_id),
        StoryContentView::Video { file_id, .. } => *file_id,
        _ => None,
    };
    file.and_then(|file| session.file(file))
        .and_then(|file| file.upload_progress())
        .unwrap_or(0.)
}

/// The post as its ring shows it.
fn shown(session: &Session, upload: &StoryUpload) -> UploadShown {
    match upload.stage {
        UploadStage::Sending { .. } => UploadShown::Growing { progress: 0. },
        UploadStage::Uploading { story_id, .. } | UploadStage::Stopping { story_id, .. } => {
            UploadShown::Growing {
                progress: upload_progress(session, upload.poster, story_id),
            }
        }
        UploadStage::Posted { .. } => UploadShown::Posted {
            ring: session
                .stories
                .tray
                .get(&upload.poster.0)
                .and_then(StoryRing::from_active),
        },
        UploadStage::Failed { .. } => UploadShown::Failed,
    }
}

impl QuillApp {
    /// Per frame, and from the strip as it draws: move every post on
    /// (`story_frame_upkeep`). Returns whether a ring is still moving.
    pub(super) fn settle_story_uploads(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(uploads) = self.session().map(|s| s.stories.uploads.list().to_vec()) else {
            return false;
        };
        // A request the session let go of unanswered: the post failed
        // (a stop that was lost leaves the upload going).
        let lost: Vec<UploadId> = uploads
            .iter()
            .filter(|upload| match upload.stage {
                UploadStage::Sending { request } | UploadStage::Stopping { request, .. } => {
                    !self.story_request_pending(request)
                }
                _ => false,
            })
            .map(|upload| upload.id)
            .collect();
        if !lost.is_empty() {
            if let Some(session) = self.session_mut() {
                for id in lost {
                    session
                        .stories
                        .uploads
                        .lost(id, tr(keys::STORY_UPLOAD_FAILED).to_string());
                }
            }
            return self.settle_story_uploads(cx);
        }
        let now = Instant::now();
        let ms = self.stories.posting.rings.millis(now);
        let mut moving = false;
        let mut finished = Vec::new();
        let mut failed_now = false;
        let mut drafts_done = Vec::new();
        for upload in &uploads {
            let Some(session) = self.session() else {
                break;
            };
            let state = shown(session, upload);
            let rings = &mut self.stories.posting.rings.rings;
            match rings.get_mut(&upload.id) {
                Some(ring) => {
                    let was_failed = ring.frame(ms).ink == RingInk::Attention;
                    ring.follow(state, ms);
                    failed_now |= !was_failed && ring.frame(ms).ink == RingInk::Attention;
                }
                None => {
                    rings.insert(upload.id, UploadRing::new(state, ms));
                }
            }
            if let UploadStage::Posted { .. } = upload.stage {
                drafts_done.extend(upload.draft);
            }
            let Some(ring) = rings.get(&upload.id) else {
                continue;
            };
            if ring.finished(ms) {
                finished.push(upload.id);
            }
            moving |= ring.moving(ms);
        }
        for draft in drafts_done {
            // tdesktop: a draft goes once its story is posted.
            let known = self
                .story_drafts()
                .is_some_and(|drafts| drafts.find(draft).is_some());
            if known {
                self.remove_story_draft(draft);
            }
        }
        let rings = &mut self.stories.posting.rings.rings;
        rings.retain(|id, _| uploads.iter().any(|upload| upload.id == *id));
        if !finished.is_empty() {
            for id in &finished {
                rings.remove(id);
            }
            if let Some(session) = self.session_mut() {
                for id in finished {
                    session.stories.uploads.remove(id);
                }
            }
            cx.notify();
        }
        if failed_now {
            self.set_note(StatusNote::error(tr(keys::STORY_UPLOAD_FAILED)));
        }
        moving
    }

    /// The ring to paint around `poster`'s avatar instead of its story
    /// ring: its newest post that has not folded in yet.
    pub(super) fn upload_ring_of(&mut self, poster: ChatId) -> Option<RingFrame> {
        let id = self.session()?.stories.uploads.latest_for(poster)?.id;
        let ms = self.stories.posting.rings.millis(Instant::now());
        self.stories
            .posting
            .rings
            .rings
            .get(&id)
            .filter(|ring| !ring.finished(ms))
            .map(|ring| ring.frame(ms))
    }

    /// A strip avatar with what posting adds over it: the "+" badge on the
    /// user's own when nothing is on its way (it posts a story), and over
    /// a post that can be stopped, the cancel a hover shows.
    pub(super) fn story_tile_avatar(
        &self,
        chat_id: i64,
        own: bool,
        avatar: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let poster = ChatId(chat_id);
        let group: SharedString = format!("story-tile-{chat_id}").into();
        let stoppable = self.stoppable_upload_of(poster);
        let uploading = self
            .session()
            .is_some_and(|s| s.stories.uploads.active_for(poster).is_some());
        let size = metrics::FULL_PHOTO;
        let mut wrap = div()
            .group(group.clone())
            .relative()
            .flex_none()
            .size(px(size))
            .child(avatar);
        if let Some(id) = stoppable {
            wrap = wrap.child(
                // click-through-ok: the hover cancel button over the avatar.
                div()
                    .id(("story-upload-cancel", chat_id as u64))
                    .role(gpui_kit::Role::Button)
                    .aria_label(tr(keys::STORY_SURE_STOP_TITLE))
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui_kit::black().opacity(0.45))
                    .opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
                    .child(
                        Icon::new(IconName::X)
                            .size(px(18.))
                            .text_color(gpui_kit::white()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.ask_stop_story_upload(id, cx);
                    })),
            );
        } else if own && !uploading {
            // tdesktop: the badge sits a third of the photo out from its
            // centre, ringed in the strip's background.
            let badge = metrics::ADD_BADGE;
            let at = size / 2. + size / 3. - badge / 2.;
            wrap = wrap.child(
                div()
                    .id("story-add-badge")
                    .role(gpui_kit::Role::Button)
                    .aria_label(tr(keys::STORY_ADD_BUTTON))
                    .absolute()
                    .left(px(at))
                    .top(px(at))
                    .size(px(badge))
                    .rounded_full()
                    .border_2()
                    .border_color(cx.theme().sidebar)
                    .bg(cx.theme().primary)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Plus)
                            .size(px(badge - 8.))
                            .text_color(cx.theme().primary_foreground),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.start_new_story(poster, None, window, cx);
                    })),
            );
        }
        wrap.into_any_element()
    }

    /// The Add Story button beside the search field while the strip is
    /// empty (tdesktop `Widget::setupAddStory`): a click or a drop posts a
    /// story; its menu hides it until the own story menu brings it back.
    pub(super) fn add_story_search_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let me = self.session()?.my_user_id?;
        let shown = !self.story_strip_available()
            && self.chat_list.view.filter() != super::app::ChatListFilter::Archived
            && !self.chat_prefs.add_story_button_hidden;
        if !shown {
            return None;
        }
        let owner = cx.entity().downgrade();
        let accent = cx.theme().accent;
        Some(
            div()
                .id("add-story-search-drop")
                .flex_none()
                .rounded_md()
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(accent))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                    let paths = paths.paths().to_vec();
                    this.start_new_story(ChatId(me), Some(paths), window, cx);
                }))
                .child(
                    Button::new("add-story-search")
                        .icon(IconName::CirclePlus)
                        .ghost()
                        .small()
                        .tooltip(tr(keys::STORY_ADD_BUTTON))
                        .accessibility_label(tr(keys::STORY_ADD_BUTTON))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_new_story(ChatId(me), None, window, cx);
                        }))
                        .context_menu(move |menu, _, _| {
                            let owner = owner.clone();
                            menu.item(
                                PopupMenuItem::new(tr(keys::TRANSLATE_MENU_HIDE))
                                    .icon(IconName::EyeOff)
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.set_chat_prefs(cx, |prefs| {
                                                prefs.add_story_button_hidden = true;
                                            });
                                        });
                                    }),
                            )
                        })
                        .occlude(true),
                )
                .into_any_element(),
        )
    }

    /// The post to `poster` a hover can stop.
    pub(super) fn stoppable_upload_of(&self, poster: ChatId) -> Option<UploadId> {
        self.session()?
            .stories
            .uploads
            .active_for(poster)
            .filter(|upload| upload.can_stop())
            .map(|upload| upload.id)
    }

    /// The menu facts of the posts to `poster`.
    pub(super) fn story_menu_posting(&self, poster: ChatId) -> quill::stories_menu::PostingFacts {
        let Some(uploads) = self.session().map(|s| &s.stories.uploads) else {
            return Default::default();
        };
        quill::stories_menu::PostingFacts {
            uploading: uploads
                .active_for(poster)
                .filter(|upload| upload.can_stop())
                .map(|upload| upload.id),
            failed: uploads
                .list()
                .iter()
                .filter(|upload| {
                    upload.poster == poster && matches!(upload.stage, UploadStage::Failed { .. })
                })
                .map(|upload| upload.id)
                .collect(),
            ..Default::default()
        }
    }

    /// Stop uploading: ask first (`ConfirmCancelUpload`).
    pub(super) fn ask_stop_story_upload(&mut self, id: UploadId, cx: &mut Context<Self>) {
        self.set_posting_box(PostingBox::StopUpload(id));
        cx.notify();
    }

    /// Stop confirmed: `deleteStory` cancels the upload.
    pub(super) fn confirm_stop_story_upload(&mut self, cx: &mut Context<Self>) {
        let PostingBox::StopUpload(id) = self.stories.posting.boxed else {
            return;
        };
        self.shut_posting_box();
        if let Some(live) = self.live.as_mut()
            && live.driver.stop_story_upload(id).is_err()
        {
            self.set_note(StatusNote::error(tr(keys::STORY_UPLOAD_FAILED)));
        }
        cx.notify();
    }

    /// Try Again on a failed post.
    pub(super) fn retry_story_upload(&mut self, id: UploadId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && live.driver.retry_story_upload(id).is_err()
        {
            self.set_note(StatusNote::error(tr(keys::STORY_UPLOAD_FAILED)));
        }
        cx.notify();
    }

    /// Remove a failed post.
    pub(super) fn remove_story_upload(&mut self, id: UploadId, cx: &mut Context<Self>) {
        if let Some(session) = self.session_mut() {
            session.stories.uploads.remove(id);
        }
        self.stories.posting.rings.rings.remove(&id);
        cx.notify();
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "story_upload_strip_tests.rs"]
mod tests;
