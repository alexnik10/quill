//! Video extras of the viewer: rotate the picture, share a post at the
//! playback position, and pick a video quality (tdesktop's
//! `playbackControlsRotate`, `shareAtTime` and `playbackControlsQualities`).

use super::*;
use crate::ui::forward_stage::ShareAt;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr};
use quill::media_viewer::{VideoQualityOption, current_quality};

/// Remember a video's turns for this run (tdesktop keeps them per document);
/// no turns forgets the entry.
pub(super) fn store_turns(map: &mut HashMap<(i64, i64), u8>, key: (i64, i64), turns: u8) {
    if turns.is_multiple_of(4) {
        map.remove(&key);
    } else {
        map.insert(key, turns % 4);
    }
}

/// Seconds shown and linked by "Share at": the whole seconds played.
pub(super) fn share_position_secs(elapsed: f64) -> i32 {
    elapsed.max(0.0) as i32
}

impl QuillApp {
    /// Rotate works on the player's pictures (turned in
    /// `video_player::rotate`).
    pub(in crate::ui) fn viewer_video_rotatable(&self) -> bool {
        self.viewer
            .state
            .current()
            .is_some_and(|item| item.kind.is_playable() && self.viewer.clip.player().is_some())
    }

    /// "Rotate": a quarter turn of the playing video (tdesktop turns by
    /// 90 degrees each time and remembers it per file).
    pub(in crate::ui) fn rotate_viewer_video(&mut self, cx: &mut Context<Self>) {
        if !self.viewer_video_rotatable() {
            self.set_note(StatusNote::error(tr(keys::Q_AV_THIS_VIDEO_CANT_BE_ROTATED)));
            cx.notify();
            return;
        }
        let mut orientation = self.viewer.reorient.orientation();
        orientation.rotate_cw();
        self.viewer.reorient.reset(orientation);
        self.viewer
            .controls
            .seek_preview
            .invalidate_for_rotation(orientation.turns);
        if let Some(item) = self.screen.viewer.state.current() {
            store_turns(
                &mut self.screen.viewer.extra.rotations,
                (item.chat_id.0, item.message_id.0),
                orientation.turns,
            );
        }
        cx.notify();
    }

    /// The frame on screen (already turned to the viewer's orientation),
    /// when it is a decoded image or CPU surface pixels (Windows NV12); a
    /// GPU surface (macOS) can't be read back.
    pub(in crate::ui) fn viewer_oriented_frame(&self) -> Option<Arc<RenderImage>> {
        self.viewer.clip.player()?.current_picture()?.snapshot()
    }

    /// The playback position of the playing video, in whole seconds.
    pub(in crate::ui) fn viewer_share_position(&self) -> i32 {
        share_position_secs(
            self.viewer_transport()
                .map_or(0.0, |transport| transport.position),
        )
    }

    /// "Share at 1:23": tdesktop offers it on a video message that can be
    /// forwarded (not on a link-preview video or a profile photo).
    pub(in crate::ui) fn viewer_can_share_at_time(&self) -> bool {
        self.viewer.state.source() == ViewerSource::Chat
            && self
                .viewer
                .state
                .current()
                .is_some_and(|item| item.kind == MediaViewerKind::Video)
    }

    /// Pause the video, open the forward picker on this message and keep
    /// the position, so the picker's "Copy link" links to that second.
    pub(in crate::ui) fn share_viewer_video_at_time(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.viewer.state.current() else {
            return;
        };
        let (chat_id, message_id) = (item.chat_id, item.message_id);
        let secs = self.viewer_share_position();
        if self.viewer_is_timed() || self.refuse_protected_copy(chat_id, cx) {
            return;
        }
        if self.viewer_video_playing() {
            self.pause_viewer_video(cx);
        }
        self.close_media_viewer(cx);
        self.begin_forward_one(chat_id, message_id, false, window, cx);
        // Only a picker that opened over this very message holds the
        // position (a refused forward, or a toggle that took the message
        // out of the draft, leaves none).
        let picking =
            self.share.forward.picker_open()
                && self.share.forward.draft().is_some_and(|draft| {
                    draft.from_chat_id == chat_id && draft.contains(message_id)
                });
        if picking {
            self.share.forward.set_share_at(ShareAt {
                chat_id,
                message_id,
                secs,
            });
        }
    }

    /// The picker's "Copy link" for the message the viewer was shared at a
    /// position from: the link carries that position. Returns whether it
    /// handled the request (the plain link is used otherwise).
    pub(in crate::ui) fn share_viewer_link_at_time(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(secs) = self.share.forward.take_share_at(chat_id, message_id) else {
            return false;
        };
        self.screen.connection.set_note_for(
            &self.screen.windows,
            match self.live.as_mut() {
                Some(live) => match live.driver.get_message_link_at(chat_id, message_id, secs) {
                    Ok(_) => StatusNote::info(tr(keys::Q_AV_FETCHING_MESSAGE_LINK)),
                    Err(_) => StatusNote::error(tr(keys::Q_AV_COULD_NOT_GET_MESSAGE_LINK)),
                },
                None => StatusNote::silent(tr(keys::Q_AV_NO_LIVE_CONNECTION)),
            },
        );
        cx.notify();
        true
    }

    /// The saved quality, applied to the video that just became current
    /// (tdesktop reads `Core::App().settings().videoQuality()` per video).
    pub(in crate::ui) fn apply_viewer_quality_pref(&mut self) {
        let preferred = self.saved_video_quality();
        self.viewer.state.apply_video_quality(preferred);
    }

    fn saved_video_quality(&self) -> u32 {
        self.session()
            .map_or(0, |session| session.settings.media_prefs.video_quality)
    }

    /// Choose a quality (0 is Auto), remember it, and restart the video
    /// from where it was when the file to play changes.
    pub(in crate::ui) fn set_viewer_video_quality(&mut self, height: u32, cx: &mut Context<Self>) {
        self.set_media_pref(|prefs| prefs.video_quality = height, cx);
        let elapsed = self.viewer_transport().map(|transport| transport.position);
        if !self.viewer.state.apply_video_quality(height) {
            return;
        }
        if let (Some(item), Some(elapsed)) = (self.viewer.state.current(), elapsed) {
            let key = quill::ids::ChatMessage::new(item.chat_id, item.message_id);
            self.viewer.pending_seek = Some((key, elapsed));
        }
        let orientation = self.viewer.reorient.orientation();
        let fullscreen = self.viewer.extra.video_fullscreen;
        // The same item in another rendition keeps its caption as it is.
        let caption = std::mem::take(&mut self.viewer.extra.caption);
        self.reset_viewer_item_state(cx);
        self.viewer.reorient.reset(orientation);
        self.viewer.extra.video_fullscreen = fullscreen;
        self.viewer.extra.caption = caption;
        cx.notify();
    }

    /// The quality button and its list, for a video with more than one
    /// rendition.
    pub(in crate::ui) fn viewer_quality_picker(
        &mut self,
        item: &MediaViewerItem,
        row_id: u64,
        // A narrowed controller: the button takes the speed pill's
        // tight padding, so "1080p" leaves the row its insets.
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if item.quality_options.len() < 2 {
            return None;
        }
        let saved = self.saved_video_quality();
        let current: Option<VideoQualityOption> = current_quality(item).cloned();
        let options = item.quality_options.clone();
        let button_label = current.as_ref().map_or_else(
            || tr(keys::Q_AV_AUTO).to_string(),
            |option| format!("{}p", option.height),
        );
        let view = cx.entity().downgrade();
        Some(
            Popover::new(("media-viewer-quality", row_id as usize))
                .anchor(Anchor::BottomRight)
                .trigger(
                    Button::new(("media-viewer-quality-button", row_id as usize))
                        .label(button_label)
                        .when(compact, |button| button.compact().px_1())
                        .custom(crate::ui::video_player::controls::overlay_button(cx))
                        .tooltip(tr(keys::Q_AV_VIDEO_QUALITY))
                        .accessibility_label(tr(keys::Q_AV_VIDEO_QUALITY)),
                )
                .content(move |_state, _window, cx| {
                    let popover = cx.entity();
                    let mut rows: Vec<AnyElement> = Vec::new();
                    let mut push = |id: usize, label: String, chosen: bool, height: u32| {
                        let view = view.clone();
                        let popover = popover.clone();
                        rows.push(
                            Button::new(("media-viewer-quality-row", id))
                                .label(label)
                                .ghost()
                                .small()
                                .w_full()
                                .when(chosen, |button| {
                                    button.icon(gpui_kit::assets::IconName::Check)
                                })
                                .on_click(move |_, window, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.set_viewer_video_quality(height, cx);
                                    });
                                    popover.update(cx, |state, cx| state.dismiss(window, cx));
                                })
                                .into_any_element(),
                        );
                    };
                    push(0, tr(keys::Q_AV_AUTO).to_string(), saved == 0, 0);
                    for option in &options {
                        push(
                            option.height as usize,
                            option.label(),
                            saved != 0
                                && current
                                    .as_ref()
                                    .is_some_and(|now| now.file_id == option.file_id),
                            option.height,
                        );
                    }
                    div().w(px(200.)).flex().flex_col().gap_1().children(rows)
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{HashMap, share_position_secs, store_turns};
    use quill::media_viewer::ViewerOrientation;

    #[test]
    fn turns_are_remembered_per_video_and_forgotten_at_zero() {
        let mut map = HashMap::new();
        store_turns(&mut map, (1, 2), 3);
        store_turns(&mut map, (1, 3), 1);
        assert_eq!(map.get(&(1, 2)), Some(&3));
        store_turns(&mut map, (1, 2), 4);
        assert!(!map.contains_key(&(1, 2)));
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn share_position_is_whole_seconds_never_negative() {
        assert_eq!(share_position_secs(12.9), 12);
        assert_eq!(share_position_secs(0.0), 0);
        assert_eq!(share_position_secs(-3.0), 0);
    }

    #[test]
    fn rotation_state_cycles_through_four_turns() {
        let mut orientation = ViewerOrientation::default();
        assert!(orientation.is_identity());
        orientation.rotate_cw();
        assert!(orientation.swaps_axes());
        orientation.rotate_cw();
        assert!(!orientation.swaps_axes());
        assert_eq!(orientation.turns, 2);
        orientation.rotate_cw();
        orientation.rotate_cw();
        assert!(orientation.is_identity());
    }
}
