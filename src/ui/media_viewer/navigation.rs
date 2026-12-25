//! Opening, closing and stepping through the viewer, and resolving the
//! files it shows.

use super::*;
use crate::ui::viewer_parts::{Pointer, SwipeTimer};
use quill::clock::Instant;

impl QuillApp {
    /// Phase 4.5: open the fullscreen media viewer on the clicked message.
    /// Items are the chat's photo/video messages (oldest first); the clicked
    /// message becomes the current item. When nothing viewable is local yet
    /// the viewer shows a loading state and `downloadFile` is triggered —
    /// the poll loop re-renders when `updateFile` lands.
    pub(in crate::ui) fn open_media_viewer(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        self.open_media_viewer_at(chat_id, message_id, 0, cx);
    }

    /// Like [`Self::open_media_viewer`], on the `offset`-th item of a
    /// message that holds several (a bought paid-media album).
    pub(in crate::ui) fn open_media_viewer_at(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        offset: usize,
        cx: &mut Context<Self>,
    ) {
        // A photo or video with a self-destruct timer opens alone and
        // starts its timer (tdesktop `markTimedMediaRead`).
        let timed = self
            .session()
            .and_then(|session| session.loaded_message(chat_id, message_id))
            .and_then(quill::media_viewer::timed_viewer_item);
        if let Some(item) = timed {
            self.viewer.state = MediaViewer::open(vec![item], 0);
            self.mark_timed_media_read(chat_id, message_id);
            self.viewer_note_activity(cx);
            self.reset_viewer_item_state(cx);
            cx.notify();
            return;
        }
        let items = self
            .history_holding(chat_id, message_id)
            .map(|messages| collect_media_items(&messages.values().cloned().collect::<Vec<_>>()))
            .unwrap_or_default();
        if items.is_empty() {
            return;
        }
        let index = items
            .iter()
            .position(|item| item.message_id == message_id)
            .map(|first| {
                // `first` came from `position`, so the tail is never empty
                // and `run` is at least 1 (the 1 fallback is unreachable).
                let run = items.get(first..).map_or(1, |tail| {
                    tail.iter()
                        .take_while(|item| item.message_id == message_id)
                        .count()
                });
                first + offset.min(run.saturating_sub(1))
            });
        // The clicked message may not be viewer-openable (e.g. an album
        // tile for a non-photo/video part) — then stay closed instead of
        // opening on an unrelated item.
        let Some(index) = index else {
            return;
        };
        self.viewer.state = MediaViewer::open(items, index);
        self.viewer_note_activity(cx);
        self.reset_viewer_item_state(cx);
        cx.notify();
    }

    /// Open the viewer on the picture or clip of a poll option. The item is
    /// not a message of its own, so the message actions stay out of it.
    pub(in crate::ui) fn open_poll_option_viewer(
        &mut self,
        item: MediaViewerItem,
        cx: &mut Context<Self>,
    ) {
        self.viewer.state = MediaViewer::open_poll(item);
        self.viewer_note_activity(cx);
        self.reset_viewer_item_state(cx);
        cx.notify();
    }

    /// Open the viewer on a photo, video or GIF of the Shared Media panel,
    /// paging over that tab's list (tdesktop `SharedMediaWithLastSlice`).
    /// The list loads older pages as the user pages toward its start.
    /// `false` when the message is not viewer-openable (a secret photo):
    /// the caller then jumps to it in the chat.
    pub(in crate::ui) fn open_shared_media_viewer(
        &mut self,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        let state = &session.media.shared_media;
        let Some(chat_id) = state.chat_id() else {
            return false;
        };
        let tab = state.active_tab;
        let Some(tab_state) = state.tabs.get(tab.index()) else {
            return false;
        };
        // The panel lists newest first; the viewer pages oldest first.
        let messages: Vec<HistoryMessage> = tab_state
            .items
            .iter()
            .rev()
            .filter_map(|item| item.message.as_deref().cloned())
            .collect();
        let loaded = tab_state.items.len();
        let total = tab_state.total_count.max(0) as usize;
        let items = shared_tab_items(tab, &messages);
        let Some(index) = items.iter().position(|item| item.message_id == message_id) else {
            return false;
        };
        // In Files, only a picture opens the viewer (tdesktop
        // `ResolveDocument`); other files keep jumping to their message.
        if tab == SharedMediaTab::Files
            && items.get(index).map(|item| item.kind) != Some(MediaViewerKind::ImageFile)
        {
            return false;
        }
        debug_assert!(items.iter().all(|item| item.chat_id == chat_id));
        self.viewer.state = MediaViewer::open_shared(items, index, total);
        self.viewer.extra.shared_tab = tab;
        self.viewer.extra.shared_seen = loaded;
        self.viewer_note_activity(cx);
        self.reset_viewer_item_state(cx);
        self.sync_shared_media_viewer(cx);
        cx.notify();
        true
    }

    /// Keep a Shared Media viewer in step with its tab: merge older pages
    /// that landed, and ask for the next one when the viewer nears the
    /// start of the loaded list.
    pub(in crate::ui) fn sync_shared_media_viewer(&mut self, cx: &mut Context<Self>) {
        if self.viewer.state.source() != ViewerSource::SharedMedia {
            return;
        }
        let tab = self.viewer.extra.shared_tab;
        let seen = self.viewer.extra.shared_seen;
        // The panel may now list another chat's media; its pages are not
        // this viewer's.
        let viewer_chat = self.viewer.state.current().map(|item| item.chat_id);
        let same_chat = self
            .session()
            .is_some_and(|session| session.media.shared_media.chat_id() == viewer_chat);
        if !same_chat {
            return;
        }
        let grown = self.session().and_then(|session| {
            let state = session.media.shared_media.tabs.get(tab.index())?;
            (state.items.len() != seen).then(|| {
                let messages: Vec<HistoryMessage> = state
                    .items
                    .iter()
                    .rev()
                    .filter_map(|item| item.message.as_deref().cloned())
                    .collect();
                (
                    shared_tab_items(tab, &messages),
                    state.total_count.max(0) as usize,
                    state.items.len(),
                )
            })
        });
        if let Some((items, total, loaded)) = grown {
            self.viewer.extra.shared_seen = loaded;
            if self.viewer.state.merge_older(items, total) > 0 {
                cx.notify();
            }
        }
        let askable = self.session().is_some_and(|session| {
            session
                .media
                .shared_media
                .tabs
                .get(tab.index())
                .is_some_and(|state| state.can_load_more())
        });
        if askable
            && self.viewer.state.wants_older()
            && let Some(live) = self.live.as_mut()
        {
            let _ = live.driver.fetch_more_shared_media(tab);
        }
    }

    /// Per-item viewer state: zoom, orientation, playback error, video
    /// and the download / delete-permission lookups for the new current
    /// item. Shared by open, step, and "the current item was deleted".
    pub(in crate::ui) fn reset_viewer_item_state(&mut self, cx: &mut Context<Self>) {
        self.viewer_leave_video_fullscreen();
        // MED1: orientation and playback error are per-item state.
        let mut orientation = ViewerOrientation::default();
        if let Some(owner) = self.viewer.state.source().profile_owner()
            && let Some(live) = self.live.as_mut()
        {
            live.driver.retry_photo_page(owner);
        }
        if let Some(item) = self.viewer.state.current()
            && let Some(turns) = self
                .viewer
                .extra
                .rotations
                .get(&(item.chat_id.0, item.message_id.0))
        {
            orientation.turns = *turns;
        }
        self.viewer.new_item(orientation);
        self.apply_viewer_quality_pref();
        self.stop_viewer_video();
        self.ensure_viewer_download(cx);
        self.download_viewer_strip_thumbs();
        self.maybe_autoplay_viewer_video(cx);
        // A timestamp start belongs to the item it was set for (the open or
        // the quality change that called this): stepping to another item
        // drops it, so coming back later starts from 0.
        let current = self
            .viewer
            .state
            .current()
            .map(|item| quill::ids::ChatMessage::new(item.chat_id, item.message_id));
        let _ = self
            .viewer
            .pending_seek
            .take_if(|(key, _)| Some(*key) != current);
        // What TDLib allows for this message (Delete in the toolbar).
        // Profile photos and poll option media are not messages; an
        // earlier group or channel photo has its service message.
        self.ask_profile_photo_message_actions();
        if !matches!(
            self.viewer.state.source(),
            ViewerSource::Profile(_) | ViewerSource::Poll
        ) && let (Some(item), Some(live)) =
            (self.screen.viewer.state.current(), self.live.as_mut())
        {
            let _ = live
                .driver
                .fetch_message_menu_actions(item.chat_id, item.message_id);
        }
    }

    /// A click on the black around the media. In video full screen it is
    /// part of the picture (tdesktop forces `Over::Video` there), so it
    /// toggles play instead of closing.
    pub(in crate::ui) fn viewer_backdrop_click(&mut self, cx: &mut Context<Self>) {
        if self.viewer.extra.video_fullscreen.is_on() {
            self.toggle_viewer_video(cx);
        } else {
            self.close_media_viewer(cx);
        }
    }

    pub(in crate::ui) fn close_media_viewer(&mut self, cx: &mut Context<Self>) {
        // Burn/expire incoming view-once media or expired timed media on close
        // so expired content is never retained (tdesktop `checkSingleViewMediaBurn`).
        if let Some(item) = self.viewer.state.current().cloned()
            && !self.viewer.state.source().is_profile()
        {
            let now_ms = quill::state::unix_ms_now();
            let should_expire = self
                .session()
                .and_then(|s| s.loaded_message(item.chat_id, item.message_id))
                .is_some_and(|m| {
                    !m.is_outgoing
                        && m.self_destruct.is_some_and(|sd| {
                            matches!(
                                sd.kind,
                                quill::telegram::envelope::SelfDestructKind::Immediately
                            ) || quill::media_viewer::viewer_ttl(&sd, now_ms)
                                .is_some_and(|ttl| ttl.left_ms == Some(0))
                        })
                });
            if should_expire {
                let expired_kind = match item.kind {
                    quill::media_viewer::MediaViewerKind::Video => {
                        quill::telegram::envelope::ExpiredKind::Video
                    }
                    _ => quill::telegram::envelope::ExpiredKind::Photo,
                };
                let expire = |session: &mut quill::state::Session| {
                    // Every loaded copy: a topic keeps its own rows.
                    let chat = item.chat_id.0;
                    let topics = session
                        .threads
                        .topic_histories
                        .iter_mut()
                        .filter(|((topic_chat, _), _)| *topic_chat == chat)
                        .map(|(_, topic)| &mut topic.messages);
                    let main = session.histories.get_mut(&chat).map(|h| &mut h.messages);
                    let mut expired = false;
                    for rows in main.into_iter().chain(topics) {
                        if let Some(msg) = rows.get_mut(&item.message_id.0) {
                            msg.content =
                                quill::telegram::envelope::MessageContent::Action(Box::new(
                                    quill::telegram::envelope::ServiceAction::Expired(expired_kind),
                                ));
                            msg.self_destruct = None;
                            expired = true;
                        }
                    }
                    if expired {
                        session.revision = session.revision.saturating_add(1);
                    }
                };
                if let Some(live) = self.live.as_mut() {
                    expire(&mut live.driver.session);
                } else if let Some(session) = self.demo_session.as_mut() {
                    expire(session);
                }
            }
        }
        self.viewer_leave_video_fullscreen();
        self.stop_viewer_video();
        self.viewer.closed();
        cx.notify();
    }

    /// The pointer moved with a drag-pan anchored: pan while the left
    /// button is held. The release can land off the picture (the backdrop,
    /// the top bar), where the picture's mouse-up never fires, so the
    /// button state ends the drag, not that handler alone.
    pub(in crate::ui) fn viewer_drag_moved(
        &mut self,
        pos: (f32, f32),
        held: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((lx, ly)) = self.viewer.pointer.anchor() else {
            return;
        };
        if !held {
            self.viewer.pointer.end_pan();
            cx.notify();
            return;
        }
        self.viewer_pan_drag(pos.0 - lx, pos.1 - ly, cx);
        self.viewer.pointer = Pointer::Panning(pos);
    }

    /// The message the viewer shows, to tell a step that moved from one that
    /// did not (the first item's Left, the last item's Right).
    pub(in crate::ui) fn viewer_item_key(&self) -> Option<quill::ids::ChatMessage> {
        let item = self.viewer.state.current()?;
        Some(quill::ids::ChatMessage::new(item.chat_id, item.message_id))
    }

    pub(in crate::ui) fn step_media_viewer(&mut self, delta: i32, cx: &mut Context<Self>) {
        let before = self.viewer_item_key();
        if delta < 0 {
            self.viewer.state.prev();
        } else {
            self.viewer.state.next();
        }
        self.viewer_note_activity(cx);
        if self.viewer_item_key() != before {
            self.reset_viewer_item_state(cx);
        }
        cx.notify();
    }

    /// A wheel or trackpad scroll over the viewer moves to the next or
    /// previous item, or zooms at the pointer (`WheelNav`). `origin` is
    /// the window position of the visual's top-left.
    pub(in crate::ui) fn viewer_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        origin: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        let (dx, dy, source) = match event.delta {
            ScrollDelta::Pixels(p) => (
                f32::from(p.x),
                f32::from(p.y),
                WheelSource::Trackpad {
                    begins_gesture: event.touch_phase == TouchPhase::Started,
                },
            ),
            ScrollDelta::Lines(l) => (
                l.x * VIEWER_WHEEL_NOTCH_PX,
                l.y * VIEWER_WHEEL_NOTCH_PX,
                WheelSource::Wheel,
            ),
        };
        self.viewer_note_activity(cx);
        let at = cx.background_executor().now();
        if self.viewer_swipe(dx, dy, source, event.touch_phase, at, cx) {
            return;
        }
        let spent = self.screen.viewer.swipe.is_spent();
        let action = self.screen.viewer.wheel.feed(
            WheelInput {
                dx,
                dy,
                primary: event.modifiers.secondary(cx),
                source,
                zoomed: self.screen.viewer.zoom.is_zoomed(),
                at,
            },
            spent,
        );
        // A trackpad gesture moves or zooms at most once.
        if matches!(source, WheelSource::Trackpad { .. }) && action != WheelAction::None {
            self.screen.viewer.swipe.spend(at);
        }
        match action {
            WheelAction::None => {}
            WheelAction::Zoom { delta_y } => {
                self.viewer_zoom_scroll(delta_y, viewer_anchor(event.position, origin), cx);
            }
            WheelAction::Next if self.viewer.state.has_next() => self.step_media_viewer(1, cx),
            WheelAction::Previous if self.viewer.state.has_prev() => {
                self.step_media_viewer(-1, cx);
            }
            WheelAction::Next | WheelAction::Previous => {}
        }
    }

    /// A horizontal trackpad swipe pulls the next or previous arrow in from
    /// the edge, and letting go once it is fully in moves one item
    /// (`SwipeNav`). `true` when the event belongs to the swipe, so
    /// `WheelNav` must not see it (tdesktop `_swipeNavigating`).
    fn viewer_swipe(
        &mut self,
        dx: f32,
        dy: f32,
        source: WheelSource,
        phase: TouchPhase,
        at: Instant,
        cx: &mut Context<Self>,
    ) -> bool {
        let action = self.screen.viewer.swipe.feed(SwipeInput {
            dx,
            dy,
            source,
            at,
            can_next: self.screen.viewer.state.has_next(),
            can_prev: self.screen.viewer.state.has_prev(),
        });
        let mut step = match action {
            SwipeAction::None => None,
            SwipeAction::Capture => {
                cx.notify();
                None
            }
            SwipeAction::Step(dir) => Some(dir),
        };
        match phase {
            TouchPhase::Ended => {
                let released = self.viewer.swipe.end(at);
                step = step.or(released);
            }
            // The system took the touch: it never committed.
            TouchPhase::Cancelled => {
                self.viewer.swipe.end(at);
            }
            TouchPhase::Started | TouchPhase::Moved => {}
        }
        if let Some(dir) = step {
            self.step_viewer_swipe(dir, cx);
        }
        if self.viewer.swipe.timeout_at().is_some() && !self.viewer.swipe_timer.is_armed() {
            self.arm_viewer_swipe_timeout(VIEWER_TRACKPAD_GESTURE_GAP, cx);
        }
        action != SwipeAction::None
    }

    fn step_viewer_swipe(&mut self, dir: SwipeDir, cx: &mut Context<Self>) {
        match dir {
            SwipeDir::Next if self.viewer.state.has_next() => self.step_media_viewer(1, cx),
            SwipeDir::Previous if self.viewer.state.has_prev() => self.step_media_viewer(-1, cx),
            SwipeDir::Next | SwipeDir::Previous => cx.notify(),
        }
    }

    /// A swipe without phases (Wayland, X11, some Windows drivers) ends
    /// after the trackpad pause, since no end phase will come.
    fn arm_viewer_swipe_timeout(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let timer = self.spawn_scoped(cx, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| this.viewer_swipe_timed_out(cx));
        });
        self.viewer.swipe_timer = SwipeTimer::Armed { _task: timer };
    }

    /// The swipe timer woke: end the swipe when its pause is over, else
    /// wait out what is left of it. The timer is the stage's, so a close
    /// drops it.
    fn viewer_swipe_timed_out(&mut self, cx: &mut Context<Self>) {
        self.viewer.swipe_timer = SwipeTimer::Idle;
        let Some(deadline) = self.viewer.swipe.timeout_at() else {
            return;
        };
        let now = cx.background_executor().now();
        if now < deadline {
            self.arm_viewer_swipe_timeout(deadline.saturating_duration_since(now), cx);
            return;
        }
        match self.viewer.swipe.end(now) {
            Some(dir) => self.step_viewer_swipe(dir, cx),
            None => cx.notify(),
        }
    }

    /// A trackpad pinch zooms at the event position (tdesktop
    /// `handleNativeGesture`).
    pub(in crate::ui) fn viewer_pinch(
        &mut self,
        event: &PinchEvent,
        origin: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        self.viewer_note_activity(cx);
        self.screen.viewer.zoom.zoom_at(
            pinch_zoom_factor(event.delta),
            viewer_anchor(event.position, origin),
            self.screen.viewer.frame,
        );
        cx.notify();
    }

    /// Trigger `downloadFile` for the current viewer item when no display
    /// candidate is local yet (photo: largest size; video: thumbnail, else
    /// the clip itself). Reuses `request_media_download`; no live request
    /// happens in demo mode (it only sets a status note).
    pub(in crate::ui) fn ensure_viewer_download(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.viewer.state.current().cloned() else {
            return;
        };
        // A file downloads only when opened as a picture Quill shows (a
        // thumbnail being local is not enough), and only under tdesktop's
        // `kReadBytesLimit`; other files wait for the card's Download.
        if matches!(
            item.kind,
            MediaViewerKind::ImageFile | MediaViewerKind::File
        ) {
            let local = self
                .session()
                .is_some_and(|s| s.has_local_file(item.download_file_id));
            let file = self
                .session()
                .and_then(|s| s.media.files.get(&item.download_file_id.0));
            let wanted = item.kind == MediaViewerKind::ImageFile
                && !local
                && file.is_none_or(|file| {
                    file.usable_path().is_none()
                        && file.display_size() <= crate::ui::image_decode::READ_BYTES_LIMIT
                });
            if wanted {
                self.request_media_download(item.download_file_id, None, cx);
            }
            return;
        }
        let roots = self.media_display_roots();
        // A photo always wants its largest size: the chat bubble already
        // downloaded a smaller one, and the viewer would stay on it.
        let wanted: &[FileId] = match item.kind {
            MediaViewerKind::Photo => std::slice::from_ref(&item.download_file_id),
            _ => &item.display_file_ids,
        };
        let local = self.session().is_some_and(|session| {
            wanted.iter().any(|id| {
                session
                    .media
                    .files
                    .get(&id.0)
                    .and_then(|file| file.usable_path())
                    .and_then(|path| sandboxed_display_path(path, &roots))
                    .is_some()
            })
        });
        if !local {
            self.request_media_download(item.download_file_id, None, cx);
        }
    }

    /// Parity slice 5: in-viewer video playback. The clip's frames are
    /// extracted with ffmpeg, pre-decoded into GPUI image handles, and
    /// rendered in-place in the viewer overlay (no GPUI video element in
    /// this stack — same frame-cycling approach as the row video preview,
    /// but full-clip); the audio engine plays the audio track. The
    /// overlay keeps Play/Pause and elapsed/total; the thumbnail shows
    /// until frames are ready. Closing or stepping the viewer stops
    /// playback and drops the frame cache.
    ///
    /// Sandbox-checked local path of the current item's full video clip.
    pub(in crate::ui) fn viewer_clip_path(&self, item: &MediaViewerItem) -> Option<PathBuf> {
        self.playable_clip_path(item.chat_id, item.message_id, item.play_file_id?)
    }

    /// A message's clip as a local path the player may open: inside the
    /// account's media folders, or for a video you sent, the original file
    /// you picked (TDLib's local copy of an upload, which it won't download
    /// again). Like Telegram Desktop, that original plays while it exists.
    pub(in crate::ui) fn playable_clip_path(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        play_id: FileId,
    ) -> Option<PathBuf> {
        let roots = self.media_display_roots();
        let session = self.session()?;
        let path = session.media.files.get(&play_id.0)?.usable_path()?;
        if let Some(path) = sandboxed_display_path(path, &roots) {
            return Some(path.to_path_buf());
        }
        let outgoing = session
            .loaded_message(chat_id, message_id)
            .is_some_and(|message| message.is_outgoing);
        outgoing
            .then(|| std::fs::canonicalize(path).ok())
            .flatten()
            .filter(|path| path.is_file())
    }
}

/// The viewer items of a Shared Media tab: the files of Files, the photos,
/// videos and GIFs of the others.
fn shared_tab_items(tab: SharedMediaTab, messages: &[HistoryMessage]) -> Vec<MediaViewerItem> {
    if tab == SharedMediaTab::Files {
        quill::media_viewer::collect_file_items(messages)
    } else {
        collect_media_items(messages)
    }
}

/// A window point relative to the visual's top-left (`origin`).
fn viewer_anchor(position: Point<Pixels>, origin: (f32, f32)) -> (f32, f32) {
    (
        f32::from(position.x) - origin.0,
        f32::from(position.y) - origin.1,
    )
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "wheel_ui_tests.rs"]
pub(super) mod wheel_ui_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "zoom_ui_tests.rs"]
mod zoom_ui_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "viewer_download_tests.rs"]
mod viewer_download_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "topic_viewer_tests.rs"]
mod topic_viewer_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "topic_action_tests.rs"]
mod topic_action_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "full_photo_tests.rs"]
mod full_photo_tests;
