//! story albums page, privacy/cover editors.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use crate::ui::stories_state::{ManageCall, ManageKind, PanelKind, ViewerPanel};
use crate::ui::story_page::{AlbumDelete, AlbumView, PageWait};
use crate::ui::user_error::{user_error_doing, user_error_for};
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::connect::LiveConnect;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with, trn_with};
use quill::story_album_picker::AlbumPickerTarget;
use quill::story_composer::StoryPrivacy;
use quill::story_page::StoryPageOpState;
use quill::telegram::envelope::StoryAreaKind;
/// Phase 9.5: the viewer privacy editor's state — the story plus the
/// picked level/users. Prefilled from the story's `privacy_settings`.
#[derive(Debug, Clone)]
pub(super) struct StoryPrivacyEdit {
    pub(super) chat_id: i64,
    pub(super) story_id: i32,
    pub(super) privacy: StoryPrivacy,
    pub(super) selected_user_ids: Vec<i64>,
}

/// What a page mutation sent.
pub(super) enum PageSend {
    /// Nothing went out.
    Nothing,
    /// Every call went out.
    Whole(Vec<quill::ids::RequestId>),
    /// The first calls went out and a later one failed to send.
    Partly(Vec<quill::ids::RequestId>),
}

impl QuillApp {
    /// Phase 9.7: open the chat story page — story albums, chat-page
    /// stories (pin/unpin), and the archive list. The three loads fire
    /// through TDLib; in demo mode the live-TDLib-required notice shows
    /// instead of a silent no-op.
    pub(super) fn open_story_page(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stories.page = Some(StoryPage::new(chat_id, window, cx));
        if let Some(session) = self.demo_session.as_deref_mut() {
            session.settle_story_page_op();
        }
        if let Some(live) = self.live.as_mut() {
            // Another chat's finished op does not show on this page.
            live.driver.session.settle_story_page_op();
            if let Err(err) = live.driver.get_chat_story_albums(chat_id) {
                self.screen.connection.set_note_for(
                    &self.screen.windows,
                    StatusNote::error(user_error_for(keys::Q_NOTES_FAILED_STORY_ALBUMS, &err)),
                );
            }
            if let Err(err) = live
                .driver
                .get_chat_posted_to_chat_page_stories(chat_id, 0, 50)
            {
                self.screen.connection.set_note_for(
                    &self.screen.windows,
                    StatusNote::error(user_error_for(keys::Q_NOTES_FAILED_CHAT_PAGE_STORIES, &err)),
                );
            }
            if let Err(err) = live.driver.get_chat_archived_stories(chat_id, 0, 50) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_ARCHIVED_STORIES,
                    &err,
                )));
            }
        } else {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_STORY_ALBUMS_CHAT_PAGE,
            )));
        }
        cx.notify();
    }

    /// Open the story viewer for a story clicked inside the story page
    /// (album, chat page, or archive), keeping the list's items in order so
    /// Prev/Next steps through that section.
    pub(super) fn open_story_from_page(
        &mut self,
        chat_id: ChatId,
        story_ids: &[i32],
        story_id: i32,
        cx: &mut Context<Self>,
    ) {
        let keys: Vec<(i64, i32)> = story_ids.iter().map(|id| (chat_id.0, *id)).collect();
        let items = self
            .session()
            .map(|session| {
                quill::story_viewer::collect_found_story_items(&keys, &session.stories.stories)
            })
            .unwrap_or_default();
        if let Some(index) = items.iter().position(|item| item.story_id == story_id) {
            self.begin_story_viewer(items, index, cx);
        } else {
            self.open_story_viewer(
                chat_id,
                story_id,
                quill::story_viewer::StoryOpenScope::Single,
                cx,
            );
        }
        cx.notify();
    }

    /// Phase 9.7: close the chat story page.
    pub(super) fn close_story_page(&mut self, cx: &mut Context<Self>) {
        let chat_id = self.stories.page.take().map(|page| page.chat_id.0);
        // A finished op's line was about this page, and what it still
        // waits on is no longer tracked.
        let session = match self.live.as_mut() {
            Some(live) => Some(&mut live.driver.session),
            None => self.demo_session.as_deref_mut(),
        };
        if let Some(session) = session {
            session.settle_story_page_op();
            if let Some(chat_id) = chat_id {
                session.leave_story_page(ChatId(chat_id));
            }
        }
        cx.notify();
    }

    /// Phase 9.7: open one album — the story grid loads via
    /// `getStoryAlbumStories` (offset = already-cached ids so reopening
    /// after a mutation refetches).
    pub(super) fn open_story_album(
        &mut self,
        album_id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat_id = match self.stories.page.as_mut() {
            Some(page) => {
                page.view = AlbumView::album(album_id);
                page.chat_id
            }
            None => return,
        };
        let name = self
            .session()
            .and_then(|s| s.stories.albums.get(&chat_id.0))
            .and_then(|albums| albums.iter().find(|a| a.id == album_id))
            .map(|a| a.name.clone())
            .unwrap_or_default();
        if let Some(page) = self.stories.page.as_mut() {
            page.rename_input.update(cx, |input, cx| {
                input.set_value(&name, window, cx);
            });
        }
        let offset = self
            .session()
            .and_then(|s| s.stories.album_stories.get(&(chat_id.0, album_id)))
            .map(|ids| ids.len() as i32)
            .unwrap_or(0);
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live
                .driver
                .get_story_album_stories(chat_id, album_id, offset, 50)
            {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_ALBUM_STORIES,
                    &err,
                )));
            }
        } else {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_ALBUM_STORIES_LOAD_WITH,
            )));
        }
        cx.notify();
    }

    /// Phase 9.7: back from the opened album to the album list.
    pub(super) fn back_to_story_albums(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.stories.page.as_mut() {
            page.view = AlbumView::List;
        }
        cx.notify();
    }

    /// Phase 9.7: run a story-page mutation against the driver; demo mode
    /// shows the live-TDLib-required notice, driver rejections surface in
    /// `status_note`. The honest Sending/Succeeded/Failed states ride on
    /// `Session::story_page_ops`. `f` pushes the id of each call it sends.
    /// Returns the sent ids once every call went out; nothing goes while
    /// another mutation of the page is still in flight (a second Create
    /// would make a second album, a second pin would overwrite the first).
    pub(super) fn story_page_mutate(
        &mut self,
        what: &str,
        f: impl FnOnce(
            &mut LiveConnect,
            &mut Vec<quill::ids::RequestId>,
        ) -> Result<(), quill::connect::ConnectSendError>,
        cx: &mut Context<Self>,
    ) -> Option<Vec<quill::ids::RequestId>> {
        match self.story_page_send(what, f, cx) {
            PageSend::Whole(sent) => Some(sent),
            PageSend::Partly(_) | PageSend::Nothing => None,
        }
    }

    /// [`Self::story_page_mutate`], saying also when only some of the calls
    /// went out (the later one failed to send): those are in flight.
    pub(super) fn story_page_send(
        &mut self,
        what: &str,
        f: impl FnOnce(
            &mut LiveConnect,
            &mut Vec<quill::ids::RequestId>,
        ) -> Result<(), quill::connect::ConnectSendError>,
        cx: &mut Context<Self>,
    ) -> PageSend {
        let chat = self.stories.page.as_ref().map(|page| page.chat_id);
        let busy = chat
            .zip(self.session())
            .is_some_and(|(chat, session)| session.stories.page_ops.mutating(chat));
        if busy {
            return PageSend::Nothing;
        }
        let Some(live) = self.live.as_mut() else {
            self.set_note(StatusNote::silent(tr_with(
                keys::Q_MEDIA_DEMO_RUNS_WITH_LIVE_TDLIB,
                &[("what", what)],
            )));
            cx.notify();
            return PageSend::Nothing;
        };
        let mut sent = Vec::new();
        let result = f(live, &mut sent);
        cx.notify();
        match result {
            Ok(()) => PageSend::Whole(sent),
            Err(err) => {
                self.set_note(StatusNote::error(user_error_doing(what, &err)));
                if sent.is_empty() {
                    PageSend::Nothing
                } else {
                    PageSend::Partly(sent)
                }
            }
        }
    }

    /// A story-page read (paging the archive or the posted list): it only
    /// shows as loading, so it may go while a mutation is in flight.
    pub(super) fn story_page_read(
        &mut self,
        what: &str,
        f: impl FnOnce(&mut LiveConnect) -> Result<(), quill::connect::ConnectSendError>,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = self.live.as_mut() else {
            self.set_note(StatusNote::silent(tr_with(
                keys::Q_MEDIA_DEMO_RUNS_WITH_LIVE_TDLIB,
                &[("what", what)],
            )));
            cx.notify();
            return;
        };
        if let Err(err) = f(live) {
            self.set_note(StatusNote::error(user_error_doing(what, &err)));
        }
        cx.notify();
    }

    /// Phase 9.7: create an album from the page's name input and the
    /// stories ticked in the picker (`createStoryAlbum`). Ids the server
    /// marks as not addable to albums (`story.can_be_added_to_album`,
    /// `schema/td_api.tl:6724`) are skipped up front instead of being sent
    /// to fail.
    pub(super) fn create_story_album(&mut self, cx: &mut Context<Self>) {
        let (chat_id, name, story_ids) = match self.stories.page.as_ref() {
            Some(page) => {
                let name = page.new_album_name.read(cx).value().trim().to_string();
                let story_ids = match page.picker.as_ref() {
                    Some(picker) if picker.target == AlbumPickerTarget::NewAlbum => {
                        picker.selected_ids()
                    }
                    _ => Vec::new(),
                };
                (page.chat_id, name, story_ids)
            }
            None => return,
        };
        let (story_ids, skipped) = self.partition_addable_stories(chat_id, &story_ids);
        let sent = self.story_page_mutate(
            tr(keys::Q_MEDIA_CREATE_STORY_ALBUM),
            |live, sent| {
                sent.push(live.driver.create_story_album(chat_id, &name, &story_ids)?);
                Ok(())
            },
            cx,
        );
        // The picker and the typed name stay until the album is made, so a
        // refused or failed create loses neither (`page_wait.rs`).
        let Some(request) = sent.and_then(|ids| ids.first().copied()) else {
            return;
        };
        if let Some(page) = self.stories.page.as_mut() {
            page.wait = PageWait::Creating(request);
        }
        if !skipped.is_empty() {
            self.set_note(StatusNote::info(trn_with(
                keys::Q_NOTES_STORIES_SKIPPED,
                skipped.len(),
                &[("count", &skipped.len().to_string())],
            )));
        }
    }

    /// Phase 9.7: rename the opened album (`setStoryAlbumName`).
    pub(super) fn rename_story_album(&mut self, cx: &mut Context<Self>) {
        let (chat_id, album_id, name) = match self.stories.page.as_ref() {
            Some(page) => match page.view.open_album() {
                Some(album_id) => (
                    page.chat_id,
                    album_id,
                    page.rename_input.read(cx).value().trim().to_string(),
                ),
                None => return,
            },
            None => return,
        };
        self.story_page_mutate(
            tr(keys::Q_MEDIA_RENAME_STORY_ALBUM),
            |live, sent| {
                sent.push(live.driver.set_story_album_name(chat_id, album_id, &name)?);
                Ok(())
            },
            cx,
        );
    }

    /// Phase 9.7: two-click album delete — first click arms the confirm,
    /// second click sends `deleteStoryAlbum`.
    pub(super) fn delete_story_album(&mut self, album_id: i32, cx: &mut Context<Self>) {
        let chat_id = match self.stories.page.as_mut() {
            Some(page) if page.view.deleting().is_some() => return,
            Some(page) if page.view.delete_armed(album_id) => page.chat_id,
            Some(page) => {
                if let AlbumView::Album { id, delete } = &mut page.view
                    && *id == album_id
                {
                    *delete = AlbumDelete::Armed;
                }
                cx.notify();
                return;
            }
            None => return,
        };
        let sent = self.story_page_mutate(
            tr(keys::Q_MEDIA_DELETE_STORY_ALBUM),
            |live, sent| {
                sent.push(live.driver.delete_story_album(chat_id, album_id)?);
                Ok(())
            },
            cx,
        );
        // The album view stays until the server says it is deleted.
        if let Some(page) = self.stories.page.as_mut() {
            page.view.disarm();
            if let Some(request) = sent.and_then(|ids| ids.first().copied()) {
                page.view.delete_sent(request);
            }
        }
    }

    /// Phase 9.7: move an album up/down in the list
    /// (`reorderStoryAlbums` with the full new order).
    pub(super) fn move_story_album(&mut self, album_id: i32, up: bool, cx: &mut Context<Self>) {
        let (chat_id, order) = match self.session().zip(self.stories.page.as_ref()) {
            Some((session, page)) => {
                let mut ids: Vec<i32> = session
                    .stories
                    .albums
                    .get(&page.chat_id.0)
                    .map(|albums| albums.iter().map(|a| a.id).collect())
                    .unwrap_or_default();
                let pos = ids.iter().position(|id| *id == album_id);
                let Some(pos) = pos else { return };
                let swap = if up {
                    pos.checked_sub(1)
                } else {
                    Some(pos + 1)
                };
                let Some(swap) = swap else { return };
                if swap >= ids.len() {
                    return;
                }
                ids.swap(pos, swap);
                (page.chat_id, ids)
            }
            None => return,
        };
        self.story_page_mutate(
            tr(keys::Q_MEDIA_REORDER_STORY_ALBUMS),
            |live, sent| {
                sent.push(live.driver.reorder_story_albums(chat_id, &order)?);
                Ok(())
            },
            cx,
        );
    }

    /// Phase 9.7: split story ids into (addable, skipped) using the parsed
    /// `story.can_be_added_to_album` (`schema/td_api.tl:6724`). Ids not in
    /// the local story cache are treated as addable — the server still
    /// validates them.
    pub(super) fn partition_addable_stories(
        &self,
        chat_id: ChatId,
        story_ids: &[i32],
    ) -> (Vec<i32>, Vec<i32>) {
        let stories = self
            .live
            .as_ref()
            .map(|live| &live.driver.session.stories.stories);
        story_ids.iter().copied().partition(|id| {
            stories
                .and_then(|cached| cached.get(&(chat_id.0, *id)))
                .map(|story| story.can_be_added_to_album)
                .unwrap_or(true)
        })
    }

    /// tdesktop `EditAlbumBox` save: send the picker's changes to the
    /// opened album, adds then removes (`addStoryAlbumStories`,
    /// `removeStoryAlbumStories`). Ids the server marks as not addable to
    /// albums are skipped up front (see `partition_addable_stories`).
    pub(super) fn save_album_picker(&mut self, cx: &mut Context<Self>) {
        let (chat_id, album_id, added, removed) = match self.stories.page.as_ref() {
            Some(page) => match page.picker.as_ref() {
                Some(picker) => match picker.target {
                    AlbumPickerTarget::Album(album_id) => {
                        (page.chat_id, album_id, picker.added(), picker.removed())
                    }
                    AlbumPickerTarget::NewAlbum => return,
                },
                None => return,
            },
            None => return,
        };
        if added.is_empty() && removed.is_empty() {
            self.close_album_picker(cx);
            return;
        }
        let (added, skipped) = self.partition_addable_stories(chat_id, &added);
        if !skipped.is_empty() {
            self.set_note(StatusNote::info(trn_with(
                keys::Q_NOTES_STORIES_SKIPPED,
                skipped.len(),
                &[("count", &skipped.len().to_string())],
            )));
        }
        if added.is_empty() && removed.is_empty() {
            self.set_note(StatusNote::error(tr(keys::Q_NOTES_NO_STORY_CAN_BE_ADDED)));
            cx.notify();
            return;
        }
        let sent = self.story_page_send(
            tr(keys::Q_MEDIA_ADD_STORIES_TO_ALBUM),
            |live, sent| {
                if !added.is_empty() {
                    sent.push(
                        live.driver
                            .add_story_album_stories(chat_id, album_id, &added)?,
                    );
                }
                if !removed.is_empty() {
                    sent.push(
                        live.driver
                            .remove_story_album_stories(chat_id, album_id, &removed)?,
                    );
                }
                Ok(())
            },
            cx,
        );
        // The picker stays, with its ticks, until the changes are saved.
        let Some(page) = self.stories.page.as_mut() else {
            return;
        };
        match sent {
            PageSend::Whole(requests) => page.wait = PageWait::SavingPicker { album_id, requests },
            // The adds are in flight and the removes never left: the picker
            // stays, and a retry does not send the adds again.
            PageSend::Partly(requests) => {
                page.wait = PageWait::SavingPickerPartly {
                    album_id,
                    requests,
                    added,
                }
            }
            PageSend::Nothing => {}
        }
    }

    /// Phase 9.7: remove one story from the opened album
    /// (`removeStoryAlbumStories`).
    pub(super) fn remove_story_from_album(
        &mut self,
        album_id: i32,
        story_id: i32,
        cx: &mut Context<Self>,
    ) {
        let chat_id = match self.stories.page.as_ref() {
            Some(page) => page.chat_id,
            None => return,
        };
        self.story_page_mutate(
            tr(keys::Q_MEDIA_REMOVE_STORY_FROM_ALBUM),
            |live, sent| {
                sent.push(live.driver.remove_story_album_stories(
                    chat_id,
                    album_id,
                    &[story_id],
                )?);
                Ok(())
            },
            cx,
        );
    }

    /// Phase 9.7: move one story to the beginning of the opened album
    /// (`reorderStoryAlbumStories` — the listed ids move to the front).
    pub(super) fn move_story_to_album_top(
        &mut self,
        album_id: i32,
        story_id: i32,
        cx: &mut Context<Self>,
    ) {
        let chat_id = match self.stories.page.as_ref() {
            Some(page) => page.chat_id,
            None => return,
        };
        self.story_page_mutate(
            tr(keys::Q_MEDIA_REORDER_ALBUM_STORIES),
            |live, sent| {
                sent.push(live.driver.reorder_story_album_stories(
                    chat_id,
                    album_id,
                    &[story_id],
                )?);
                Ok(())
            },
            cx,
        );
    }

    /// Phase 9.7: next archive page (`getChatArchivedStories` from the
    /// smallest loaded id).
    pub(super) fn load_more_archived_stories(&mut self, cx: &mut Context<Self>) {
        let (chat_id, from_story_id) = match self.stories.page.as_ref().zip(self.session()) {
            Some((page, session)) => match session.stories.archived_stories.get(&page.chat_id.0) {
                Some(archived) => (page.chat_id, archived.next_from()),
                None => (page.chat_id, 0),
            },
            None => return,
        };
        self.story_page_read(
            tr(keys::Q_MEDIA_LOAD_ARCHIVED_STORIES),
            |live| {
                live.driver
                    .get_chat_archived_stories(chat_id, from_story_id, 50)
                    .map(|_| ())
            },
            cx,
        );
    }

    /// Phase 9.7: next chat-page-stories page (from the smallest loaded
    /// id).
    pub(super) fn load_more_chat_page_stories(&mut self, cx: &mut Context<Self>) {
        let (chat_id, from_story_id) = match self.stories.page.as_ref().zip(self.session()) {
            Some((page, session)) => match session.stories.chat_page_stories.get(&page.chat_id.0) {
                Some(chat_page) => (
                    page.chat_id,
                    chat_page.story_ids.iter().copied().min().unwrap_or(0),
                ),
                None => (page.chat_id, 0),
            },
            None => return,
        };
        self.story_page_read(
            tr(keys::Q_MEDIA_LOAD_CHAT_PAGE_STORIES),
            |live| {
                live.driver
                    .get_chat_posted_to_chat_page_stories(chat_id, from_story_id, 50)
                    .map(|_| ())
            },
            cx,
        );
    }

    /// Phase 9.7: pin/unpin one story — `setChatPinnedStories` takes the
    /// full new list, so the current pinned ids are adjusted locally and
    /// the `ok` answer applies them (correlated via the pending request).
    pub(super) fn toggle_story_pin(&mut self, story_id: i32, cx: &mut Context<Self>) {
        let (chat_id, pinned) = match self.stories.page.as_ref().zip(self.session()) {
            Some((page, session)) => {
                let mut pinned: Vec<i32> = session
                    .stories
                    .chat_page_stories
                    .get(&page.chat_id.0)
                    .map(|state| state.pinned_story_ids.clone())
                    .unwrap_or_default();
                if pinned.contains(&story_id) {
                    pinned.retain(|id| *id != story_id);
                } else {
                    pinned.push(story_id);
                }
                (page.chat_id, pinned)
            }
            None => return,
        };
        self.story_page_mutate(
            tr(keys::Q_MEDIA_PIN_STORIES),
            |live, sent| {
                sent.push(live.driver.set_chat_pinned_stories(chat_id, &pinned)?);
                Ok(())
            },
            cx,
        );
    }

    /// Phase 9.5: one-line status for posted-story management —
    /// pending spinner or the sanitized failure, of the story on screen
    /// only. `None` when idle.
    pub(super) fn story_manage_status(&self) -> Option<String> {
        let (chat_id, story_id) = self.stories.viewer.current()?.key();
        let manage = &self.session()?.stories.manage;
        if manage.pending_for(chat_id.0, story_id) {
            Some(tr(keys::Q_MEDIA_SAVING).into())
        } else {
            manage.error_for(chat_id.0, story_id).map(str::to_string)
        }
    }

    /// Phase 9.5: toggle the privacy editor, prefilled from the story's
    /// current `privacy_settings` when the schema type is known.
    pub(super) fn toggle_story_privacy_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stories.viewer_ui().privacy_edit().is_some() {
            if let Some(open) = self.stories.viewer_ui_mut() {
                open.close(PanelKind::Privacy);
            }
            return;
        }
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        let (privacy, selected_user_ids) = self
            .session()
            .and_then(|s| s.stories.stories.get(&(item.chat_id.0, item.story_id)))
            .and_then(|story| story.privacy_settings.as_ref())
            .and_then(StoryPrivacy::from_settings_json)
            .unwrap_or((StoryPrivacy::Everyone, Vec::new()));
        let value = StoryPrivacyEdit {
            chat_id: item.chat_id.0,
            story_id: item.story_id,
            privacy,
            selected_user_ids,
        };
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.show(ViewerPanel::Privacy(value));
        }
        self.stories
            .privacy_user_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// Phase 9.5: toggle a contact in the privacy editor's
    /// "Selected users" picker.
    pub(super) fn toggle_story_privacy_user(&mut self, user_id: i64, cx: &mut Context<Self>) {
        if let Some(edit) = self
            .stories
            .viewer_ui_mut()
            .and_then(|open| open.privacy_edit_mut())
        {
            if edit.selected_user_ids.contains(&user_id) {
                edit.selected_user_ids.retain(|id| *id != user_id);
            } else {
                edit.selected_user_ids.push(user_id);
            }
        }
        cx.notify();
    }

    /// Phase 9.5: the privacy editor panel — the 4-way selector plus
    /// the contact picker for "Selected users".
    pub(super) fn story_privacy_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let edit = match self.stories.viewer_ui().privacy_edit() {
            Some(edit) => edit,
            None => return div().into_any_element(),
        };
        let mut panel = div().flex().flex_col().gap_1().w(px(360.)).child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(text_bright())
                .child(tr(keys::Q_MEDIA_WHO_CAN_SEE_THIS_STORY)),
        );
        // Phase 6: kit RadioGroup (was: buttons with a ☑/☐ prefix).
        // Controlled: the chosen index writes the value.
        let privacy_selected = StoryPrivacy::ALL
            .iter()
            .position(|option| edit.privacy == *option);
        panel = panel.child(
            RadioGroup::vertical("story-privacy")
                .selected_index(privacy_selected)
                .children(StoryPrivacy::ALL.iter().map(|option| {
                    Radio::new(format!("story-privacy-{}", option.label())).label(option.label())
                }))
                .on_click(cx.listener(move |this, &ix, _, cx| {
                    if let Some(edit) = this
                        .stories
                        .viewer_ui_mut()
                        .and_then(|open| open.privacy_edit_mut())
                        && let Some(&privacy) = StoryPrivacy::ALL.get(ix)
                    {
                        edit.privacy = privacy;
                    }
                    cx.notify();
                })),
        );
        if edit.privacy == StoryPrivacy::CloseFriends {
            // B14: the list behind "Close friends" is edited here too.
            panel = panel.child(
                Button::new("story-privacy-edit-close-friends")
                    .label(tr(keys::Q_MEDIA_EDIT_CLOSE_FRIENDS))
                    .ghost()
                    .text_color(text_bright())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_close_friends_editor(window, cx);
                    })),
            );
        }
        if edit.privacy == StoryPrivacy::SelectedUsers {
            let query = self.stories.privacy_user_search.read(cx).value();
            let rows = self.g1_contact_rows(&query, cx);
            let selected = edit.selected_user_ids.clone();
            let mut list = div()
                .id("story-privacy-users")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(140.))
                .overflow_y_scroll()
                .with_scrollbar();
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
                    "story-privacy".to_string(),
                    row,
                    selected.contains(&row.user_id),
                    row.user_id,
                    cx,
                ));
            }
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        Textarea::new(&self.stories.privacy_user_search)
                            .aria_label(tr(keys::Q_MEDIA_SEARCH_STORY_PRIVACY_EXCEPTIONS))
                            .h(px(32.)),
                    )
                    .child(list),
            );
        }
        let busy = self.privacy_call_busy();
        // No second call for this story while one is in flight.
        let manage_busy = self
            .stories
            .viewer_ui()
            .privacy_edit()
            .as_ref()
            .is_some_and(|edit| {
                self.session()
                    .is_some_and(|s| s.stories.manage.pending_for(edit.chat_id, edit.story_id))
            });
        panel = panel.child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("story-privacy-save")
                        .label(if busy {
                            tr(keys::Q_MEDIA_SAVING)
                        } else {
                            tr(keys::SETTINGS_SAVE)
                        })
                        .disabled(manage_busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.story_privacy_save(cx);
                        })),
                )
                .child(
                    Button::new("story-privacy-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .text_color(text_bright())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(open) = this.stories.viewer_ui_mut() {
                                open.close(PanelKind::Privacy);
                            }
                            cx.notify();
                        })),
                ),
        );
        panel.into_any_element()
    }

    /// A privacy call for the story the open editor is for is on its way.
    fn privacy_call_busy(&self) -> bool {
        self.stories.viewer_ui().privacy_edit().is_some_and(|edit| {
            self.stories
                .manage_call_busy(ManageKind::Privacy, (edit.chat_id, edit.story_id))
        })
    }

    /// Phase 9.5: send `setStoryPrivacySettings` (`td_api.tl:13743`)
    /// for the edited story. The driver gates on
    /// `can_set_privacy_settings`; the tick closes the panel on
    /// success.
    pub(super) fn story_privacy_save(&mut self, cx: &mut Context<Self>) {
        if self.privacy_call_busy() {
            return;
        }
        let Some(edit) = self.stories.viewer_ui().privacy_edit().cloned() else {
            return;
        };
        // Demo mode: surface the same notice as `story_composer_save_edit`
        // — management calls need live TDLib.
        if self.live.is_none() {
            if let Some(demo) = self.demo_session.as_mut() {
                demo.stories.manage.fail_locally(
                    edit.chat_id,
                    edit.story_id,
                    tr(keys::Q_MEDIA_DEMO_EDITING_RUNS_WITH_LIVE).into(),
                );
            }
            cx.notify();
            return;
        }
        if edit.privacy == StoryPrivacy::SelectedUsers && edit.selected_user_ids.is_empty() {
            if let Some(live) = self.live.as_mut() {
                live.driver.session.stories.manage.fail_locally(
                    edit.chat_id,
                    edit.story_id,
                    tr(keys::Q_MEDIA_PICK_AT_LEAST_ONE_USER).into(),
                );
            }
            cx.notify();
            return;
        }
        let settings = edit.privacy.settings_json(&edit.selected_user_ids);
        if let Some(live) = self.live.as_mut() {
            match live.driver.set_story_privacy_settings(
                ChatId(edit.chat_id),
                edit.story_id,
                settings,
            ) {
                Ok(request) => {
                    self.stories.manage_calls.push(ManageCall {
                        kind: ManageKind::Privacy,
                        story: (edit.chat_id, edit.story_id),
                        request,
                    });
                }
                Err(_) => {
                    live.driver.session.stories.manage.fail_locally(
                        edit.chat_id,
                        edit.story_id,
                        tr(keys::Q_MEDIA_COULD_NOT_SEND_THE_PRIVACY).into(),
                    );
                }
            }
        }
        cx.notify();
    }

    /// Phase 9.8: shared map-pin label for location/venue areas — "📍"
    /// plus the first non-empty of the given parts (bare "📍" when all
    /// are empty). Used by both the chip labels and the tap status
    /// notes.
    pub(super) fn story_area_pin_label(parts: &[&str]) -> String {
        let detail = parts
            .iter()
            .copied()
            .find(|part| !part.is_empty())
            .unwrap_or("");
        if detail.is_empty() {
            "📍".to_string()
        } else {
            format!("📍 {detail}")
        }
    }

    /// Phase 9.8: the chip label for a story area kind — what the official
    /// clients paint on the area (glyph + one-line summary).
    pub(super) fn story_area_label(kind: &StoryAreaKind) -> String {
        match kind {
            StoryAreaKind::Location {
                address, location, ..
            } => Self::story_area_pin_label(&[address, &location.coords_label()]),
            StoryAreaKind::Venue { title, .. } => Self::story_area_pin_label(&[title]),
            StoryAreaKind::SuggestedReaction { emoji, total_count } => {
                if *total_count > 0 {
                    format!("{emoji} {total_count}")
                } else {
                    emoji.clone()
                }
            }
            StoryAreaKind::Message { .. } => "💬".to_string(),
            StoryAreaKind::Link { .. } => "🔗".to_string(),
            StoryAreaKind::Weather { temperature, emoji } => {
                format!("{emoji} {temperature:.0}°")
            }
            StoryAreaKind::Gift { gift_name } => format!("🎁 {gift_name}"),
            StoryAreaKind::Unsupported { .. } => "·".to_string(),
        }
    }
}

mod cover_strip;
#[cfg(feature = "demo-capture")]
mod demo;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod picker_tests;
pub(in crate::ui) use cover_strip::CoverPicker;
mod page_wait;
mod paging;
mod picker;
mod story_page_overlay;
