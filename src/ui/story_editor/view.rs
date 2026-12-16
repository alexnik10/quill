//! The editor's layer over the window (tdesktop's story `PhotoEditor`
//! layer): the canvas in the content margins (20, 20, 20, 146), the bars
//! under it, the menus and panels over it, and the hidden field the text
//! tool types into.
#![deny(clippy::indexing_slicing)]

use super::bars::{BAR_HEIGHT, menu_card};
use super::canvas::{canvas_element, under_element};
use super::{EnhanceLabel, Mode, Panel, Stage};
use crate::ui::app::QuillApp;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::clock::Instant;
use quill::lang::{keys, tr, tr_with};
use std::time::Duration;

/// tdesktop `photoEditorContentMargins`.
const MARGIN: f32 = 20.0;
const MARGIN_BOTTOM: f32 = 146.0;
/// Room for the window's title-bar buttons over the layer.
const TITLE_ROOM: f32 = 16.0;
/// Enhance's label: shown 600 ms after the last change, then a 350 ms fade.
const ENHANCE_SHOWN: Duration = Duration::from_millis(600);
const ENHANCE_FADE: Duration = Duration::from_millis(350);

/// The Enhance label's opacity at `now`, `None` once gone.
fn enhance_opacity(label: &EnhanceLabel, now: Instant) -> Option<f32> {
    let EnhanceLabel::Shown { since } = label else {
        return None;
    };
    let age = now.saturating_duration_since(*since);
    if age <= ENHANCE_SHOWN {
        return Some(1.0);
    }
    let fade = age.saturating_sub(ENHANCE_SHOWN).as_secs_f32() / ENHANCE_FADE.as_secs_f32();
    (fade < 1.0).then_some(1.0 - fade)
}

/// The legend's rows: what to press, and what it does.
fn key_rows() -> Vec<(String, &'static str)> {
    let command = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    let gesture = |modifier: &str, what: &str| {
        tr_with(
            keys::PHOTO_EDITOR_KEYS_GESTURE,
            &[("modifier", modifier), ("gesture", what)],
        )
    };
    vec![
        (
            tr(keys::PHOTO_EDITOR_KEYS_WHEEL).to_owned(),
            tr(keys::PHOTO_EDITOR_KEYS_ENHANCE),
        ),
        (
            gesture(command, tr(keys::PHOTO_EDITOR_KEYS_GESTURE_WHEEL)),
            tr(keys::PHOTO_EDITOR_KEYS_FIXED_ZOOM),
        ),
        (
            tr(keys::PHOTO_EDITOR_KEYS_GESTURE_DRAG).to_owned(),
            tr(keys::PHOTO_EDITOR_KEYS_FIXED_PAN),
        ),
        (
            format!("{command}+Z"),
            tr(keys::PHOTO_EDITOR_KEYS_CANVAS_UNDO),
        ),
        (format!("{command}+Shift+Z"), tr(keys::Q_PREFS_REDO)),
        (
            gesture("Shift", tr(keys::PHOTO_EDITOR_KEYS_GESTURE_DRAG)),
            tr(keys::PHOTO_EDITOR_KEYS_SHAPES_PROPORTIONS),
        ),
        (
            gesture("Shift", tr(keys::PHOTO_EDITOR_KEYS_GESTURE_DRAG)),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_SNAP),
        ),
        (
            gesture("Shift", tr(keys::PHOTO_EDITOR_KEYS_GESTURE_DRAG_HANDLE)),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_ROTATE),
        ),
        (
            format!("{command}+D"),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_DUPLICATE),
        ),
        (
            format!("{command}+S"),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_FLIP),
        ),
        (
            format!("{command}+]"),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_RAISE),
        ),
        (
            format!("{command}+["),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_LOWER),
        ),
        (
            "Delete".to_owned(),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_DELETE),
        ),
        (
            tr(keys::PHOTO_EDITOR_KEYS_DOUBLE_CLICK).to_owned(),
            tr(keys::PHOTO_EDITOR_KEYS_OBJECTS_TEXT),
        ),
        ("?".to_owned(), tr(keys::PHOTO_EDITOR_KEYS_LEGEND)),
    ]
}

impl QuillApp {
    /// The editor's layer, while there is an editor. Built before the root
    /// so it can update the editor's screen copies.
    pub(in crate::ui) fn story_editor_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let in_front = self.story_editor_in_front();
        let focus = self.stories.editor_focus.clone();
        let text_cursor = {
            let input = self.stories.editor_text.read(cx);
            let value = input.value();
            value
                .get(..input.cursor().min(value.len()))
                .map_or(0, |before| before.chars().count())
        };
        let editor = self.stories.editor.as_deref_mut()?;
        editor.text_cursor = text_cursor;
        // The screen copies are drawn for the canvas as it was last laid
        // out, in device pixels, in 1/16 steps so a resize does not redraw
        // every item.
        let zoom = editor
            .canvas_bounds
            .get()
            .map(|bounds| f32::from(bounds.size.width) / quill::story_scene::CANVAS_WIDTH as f32)
            .unwrap_or_else(|| {
                let viewport = window.viewport_size();
                (f32::from(viewport.height) - MARGIN - MARGIN_BOTTOM - TITLE_ROOM)
                    / quill::story_scene::CANVAS_HEIGHT as f32
            });
        let scale = ((zoom * window.scale_factor() * 16.0).ceil() / 16.0).max(1.0 / 16.0);
        let mut frame = editor.prepare_frame(scale);
        // A video plays between the backdrop and the items, so the
        // backdrop is painted on its own under it.
        let under = editor
            .video
            .as_ref()
            .and_then(|video| video.playback.player())
            .and_then(|_| frame.take_under());
        let now = Instant::now();
        let enhance = enhance_opacity(&editor.enhance_label, now);
        if enhance.is_none() {
            editor.enhance_label = EnhanceLabel::Hidden;
        } else {
            window.request_animation_frame();
        }
        let enhance_value = editor.scene.edits.enhance;
        let bounds_cell = editor.canvas_bounds.clone();
        if in_front && !focus.contains_focused(window, cx) {
            window.focus(&focus, cx);
        }
        let editor = self.stories.editor.as_deref()?;
        let paint = editor.mode.is_paint();
        let panel = editor.panel;
        let note = editor.note.clone();
        let busy = matches!(editor.stage, Stage::Composing { .. } | Stage::Saving { .. });
        let rounding = self.story_round_recording();
        let above = if rounding {
            div().into_any_element()
        } else if paint {
            self.story_editor_paint_bar(editor, cx)
        } else {
            self.story_editor_caption_bar(cx)
        };
        let main_bar = if rounding {
            self.story_round_bar(cx)
        } else {
            self.story_editor_main_bar(editor, cx)
        };
        let canvas = canvas_element(frame, bounds_cell, cx.entity().downgrade());
        let viewport = window.viewport_size();
        let area = size(
            (viewport.width - px(MARGIN * 2.0)).max(px(1.0)),
            (viewport.height - px(MARGIN + TITLE_ROOM + MARGIN_BOTTOM)).max(px(1.0)),
        );
        let (video_picture, video_lock) = self.story_video_layer(area, cx);
        let round_preview = self.story_round_preview(area, cx);
        let music_disc = self.story_editor_music_disc(area, cx);
        // Stickers come with the area buttons over them; a reaction's
        // emoji choice without.
        let media_panel = self.story_editor_panel_active().then(|| {
            let buttons = (panel == Panel::Media).then(|| self.story_editor_area_buttons(cx));
            crate::ui::anim_layer::occluder(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_2()
                    .children(buttons)
                    .child(self.media_panel(cx)),
            )
        });
        let menu = match panel {
            Panel::Shapes if paint => Some(self.story_editor_shapes_menu(cx)),
            Panel::Period if !paint => Some(self.story_editor_period_menu(cx)),
            Panel::Link(_) => Some(self.story_editor_link_box(cx)),
            _ => None,
        };
        let layer = div()
            .id("story-editor")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&focus)
            .key_context("StoryEditor")
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.stories.editor_focus.is_focused(window)
                    && event.keystroke.key != "escape"
                    && this.story_editor_key(event, window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .bg(gpui_kit::rgb(0x0b0b0c))
            .text_color(gpui_kit::white())
            .child(
                div()
                    .absolute()
                    .top(px(MARGIN + TITLE_ROOM))
                    .left(px(MARGIN))
                    .right(px(MARGIN))
                    .bottom(px(MARGIN_BOTTOM))
                    .children(
                        under.map(|under| div().absolute().inset_0().child(under_element(under))),
                    )
                    .children(video_picture)
                    .child(div().absolute().inset_0().child(canvas))
                    .children(video_lock)
                    .children(round_preview)
                    .children(music_disc)
                    .when_some(enhance, |this, opacity| {
                        this.child(
                            div()
                                .absolute()
                                .top(relative(0.22))
                                .left_0()
                                .right_0()
                                .flex()
                                .flex_col()
                                .items_center()
                                .opacity(opacity)
                                .font_semibold()
                                .child(div().text_2xl().child(tr(keys::PHOTO_EDITOR_ENHANCE)))
                                .child(div().text_size(px(44.)).child(enhance_value.to_string())),
                        )
                    }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(MARGIN))
                    .right(px(MARGIN))
                    .bottom(px(MARGIN))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.))
                    .child(above)
                    .child(main_bar),
            )
            .child(
                div().absolute().left(px(16.)).bottom(px(MARGIN)).child(
                    Button::new("story-editor-keys")
                        .icon(gpui_kit::assets::IconName::Keyboard)
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .foreground(gpui_kit::white().opacity(0.7))
                                .hover(gpui_kit::white().opacity(0.12))
                                .shadow(false),
                        )
                        .tooltip(tr(keys::Q_PREFS_KEYBOARD_SHORTCUTS))
                        .accessibility_label(tr(keys::Q_PREFS_KEYBOARD_SHORTCUTS))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = this.stories.editor.as_deref_mut() {
                                editor.panel = if editor.panel == Panel::Keys {
                                    Panel::None
                                } else {
                                    Panel::Keys
                                };
                            }
                            cx.notify();
                        })),
                ),
            )
            .when_some(note, |this, note| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(MARGIN + BAR_HEIGHT * 2.0 + 16.0))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(gpui_kit::black().opacity(0.7))
                                .text_sm()
                                .child(note),
                        ),
                )
            })
            .when_some(menu, |this, menu| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(MARGIN + BAR_HEIGHT * 2.0 + 12.0))
                        .flex()
                        .justify_center()
                        .child(menu),
                )
            })
            .when_some(media_panel, |this, panel| {
                this.child(
                    div()
                        .absolute()
                        .right(px(MARGIN))
                        .bottom(px(MARGIN_BOTTOM))
                        .child(panel),
                )
            })
            .when(panel == Panel::Keys, |this| {
                this.child(self.story_editor_keys_legend())
            })
            .when(panel == Panel::Discard, |this| {
                this.child(self.story_editor_discard_prompt(cx))
            })
            // The text tool types here: input methods, paste and the
            // field's own undo work as anywhere else; the canvas shows
            // the text as it is typed.
            .child(
                div()
                    .absolute()
                    .left(px(-4000.))
                    .top_0()
                    .w(px(400.))
                    .opacity(0.)
                    .child(
                        Textarea::new(&self.stories.editor_text)
                            .aria_label(tr(keys::PHOTO_EDITOR_TEXT_PLACEHOLDER)),
                    ),
            )
            .when(busy, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor(CursorStyle::Arrow),
                )
            });
        Some(layer.into_any_element())
    }

    fn story_editor_keys_legend(&self) -> AnyElement {
        div()
            .absolute()
            .left(px(16.))
            .bottom(px(MARGIN + BAR_HEIGHT + 8.0))
            .child(
                menu_card()
                    .p_3()
                    .gap_1()
                    .min_w(px(320.))
                    .child(
                        div()
                            .pb_1()
                            .font_semibold()
                            .child(tr(keys::KEYS_LEGEND_TITLE)),
                    )
                    .children(key_rows().into_iter().map(|(press, what)| {
                        div()
                            .flex()
                            .justify_between()
                            .gap_4()
                            .text_sm()
                            .child(
                                div()
                                    .text_color(gpui_kit::white().opacity(0.6))
                                    .child(press),
                            )
                            .child(what)
                    })),
            )
            .into_any_element()
    }

    /// "Discard changes?" (tdesktop `ShowDiscardStoryPrompt`).
    fn story_editor_discard_prompt(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui_kit::black().opacity(0.5))
            .flex()
            .items_center()
            .justify_center()
            .child(
                menu_card()
                    .p_4()
                    .gap_3()
                    .w(px(320.))
                    .child(div().font_semibold().child(tr(keys::STORY_DISCARD_TITLE)))
                    .child(div().text_sm().child(tr(keys::STORY_DISCARD_TEXT)))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("story-editor-discard-cancel")
                                    .label(tr(keys::CANCEL))
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(editor) = this.stories.editor.as_deref_mut() {
                                            editor.panel = Panel::None;
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("story-editor-discard")
                                    .label(tr(keys::STORY_DISCARD_BUTTON))
                                    .danger()
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_story_editor(cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Escape on the editor, innermost first: the text being typed, a
    /// panel or armed shape, the selection, Paint; then Cancel.
    pub(in crate::ui) fn story_editor_escape(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        if !matches!(editor.text, super::TextEdit::None) {
            self.story_editor_end_text(false, window, cx);
            return;
        }
        let media = editor.panel.uses_media_panel();
        if editor.escape() {
            if media {
                self.close_media_panel(cx);
            }
            cx.notify();
            return;
        }
        if matches!(editor.mode, Mode::Transform) {
            self.story_editor_cancel(cx);
        }
    }
}
