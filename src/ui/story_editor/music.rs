//! Music in the story editor (tdesktop's "Audio" media button and
//! `AudioDiscButton`): the picked track shows as a disc beside the
//! canvas's bottom corner in Paint, its menu naming it and removing it. A
//! story of clips lasts at least as long as the track; the track itself is
//! mixed in when the story is posted (`quill::story_music`).
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::story_music::StoryMusicSlot;

/// The disc's diameter (the video lock button's).
const DISC: f32 = 40.;

impl QuillApp {
    /// The picked track's length in milliseconds, 0 without one.
    pub(super) fn story_music_ms(&self) -> i64 {
        self.stories
            .composer
            .music
            .picked()
            .map_or(0, |music| (music.story_secs() * 1000.0).round() as i64)
    }

    /// The disc beside the canvas while a track is picked, in Paint.
    pub(super) fn story_editor_music_disc(
        &self,
        area: gpui_kit::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let editor = self.stories.editor.as_deref()?;
        if !editor.mode.is_paint() {
            return None;
        }
        let name = self.stories.composer.music.picked()?.name();
        let canvas = super::canvas::CanvasView::fit(Bounds::new(Point::default(), area)).bounds;
        let owner = cx.entity().downgrade();
        let menu_name = name.clone();
        let button = Button::new("story-editor-music-disc")
            .icon(IconName::Music)
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(gpui_kit::black().opacity(0.45))
                    .foreground(gpui_kit::white())
                    .hover(gpui_kit::black().opacity(0.6))
                    .active(gpui_kit::black().opacity(0.7))
                    .shadow(false),
            )
            .size(px(DISC))
            .rounded_full()
            .border_2()
            .border_color(gpui_kit::white().opacity(0.85))
            .tooltip(name.clone())
            .accessibility_label(name)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                let owner = owner.clone();
                menu.item(
                    PopupMenuItem::new(menu_name.clone())
                        .icon(IconName::Music)
                        .disabled(true),
                )
                .separator()
                .item(
                    PopupMenuItem::new(tr(keys::PHOTO_EDITOR_AUDIO_REMOVE))
                        .icon(IconName::Delete)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.stories.composer.music = StoryMusicSlot::Empty;
                                cx.notify();
                            });
                        }),
                )
            });
        Some(
            div()
                .absolute()
                .left(canvas.origin.x + canvas.size.width + px(12.))
                .top(canvas.origin.y + canvas.size.height - px(DISC))
                .child(button)
                .into_any_element(),
        )
    }
}
