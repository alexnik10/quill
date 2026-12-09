//! The row of area buttons over the editor's stickers panel (tdesktop
//! `StickersListWidget::prepareMediaButtons`: Link, Location, Weather,
//! Photo, Reaction), the link box (`editor_link_box.cpp`) and what a
//! double click on an area item opens.
#![deny(clippy::indexing_slicing)]

use super::bars::menu_card;
use super::{Panel, StoryEditor, load_photo};
use crate::ui::app::QuillApp;
use crate::ui::media_panel::PanelTab;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::story_scene::{
    EntryNumber, ImageItem, ItemKind, LinkItem, PillStyle, ReactionId, ReactionItem,
};

/// The reaction a new reaction item suggests until another is picked.
const DEFAULT_REACTION: &str = "❤️";

/// A button in the area row: upper-case label on a light chip (tdesktop
/// `stickersPhotoButton`, 14 px bold, radius 8).
fn chip(id: &'static str, label: String, cx: &App) -> Button {
    Button::new(id).label(label.to_uppercase()).small().custom(
        ButtonCustomVariant::new(cx)
            .color(gpui_kit::white().opacity(0.1))
            .foreground(gpui_kit::white())
            .hover(gpui_kit::white().opacity(0.18))
            .active(gpui_kit::white().opacity(0.24))
            .shadow(false),
    )
}

impl QuillApp {
    /// Link, Location, Weather, Photo and Reaction, over the stickers.
    pub(super) fn story_editor_area_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .p_2()
            .max_w(px(360.))
            .rounded_lg()
            .bg(gpui_kit::rgb(0x1f1f1f))
            .child(
                chip("story-area-link", tr(keys::Q_MISC_LINK).to_string(), cx).on_click(
                    cx.listener(|this, _, window, cx| this.open_story_link_box(None, window, cx)),
                ),
            )
            .child(
                chip(
                    "story-area-location",
                    tr(keys::LOCATION_TITLE).to_string(),
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.pick_story_location(None, cx))),
            )
            .child(
                chip("story-area-weather", self.story_weather_chip_label(), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.add_story_weather(cx))),
            )
            .child(
                chip("story-area-photo", tr(keys::Q_MISC_PHOTO).to_string(), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.pick_story_photo(cx))),
            )
            .child(
                chip("story-area-audio", tr(keys::Q_AV_AUDIO).to_string(), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_story_music(cx))),
            )
            .child(
                chip("story-area-reaction", DEFAULT_REACTION.to_owned(), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.add_story_reaction(cx))),
            )
            .into_any_element()
    }

    /// A double click on an area item: the box or picker that made it.
    pub(super) fn edit_story_area(
        &mut self,
        number: EntryNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self
            .stories
            .editor
            .as_deref()
            .and_then(|editor| editor.scene.item(number))
            .map(|item| item.kind.clone());
        match kind {
            Some(ItemKind::Link(_)) => self.open_story_link_box(Some(number), window, cx),
            Some(ItemKind::Location(_)) => self.pick_story_location(Some(number), cx),
            Some(ItemKind::Reaction(_)) => self.choose_story_reaction(number, cx),
            _ => {}
        }
    }

    /// A reaction bubble in the middle, then the emoji panel to pick what
    /// it suggests.
    fn add_story_reaction(&mut self, cx: &mut Context<Self>) {
        let kind = ItemKind::Reaction(ReactionItem {
            reaction: ReactionId::Emoji(DEFAULT_REACTION.to_owned()),
            dark: false,
        });
        let added = self
            .stories
            .editor
            .as_deref_mut()
            .and_then(|editor| editor.add_area(kind));
        if let Some(number) = added {
            self.choose_story_reaction(number, cx);
        }
    }

    fn choose_story_reaction(&mut self, number: EntryNumber, cx: &mut Context<Self>) {
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            editor.panel = Panel::Reaction(number);
        }
        self.open_media_panel(PanelTab::Emoji, cx);
        cx.notify();
    }

    /// The link box, empty for a new pill or filled from the one it edits.
    /// Links in stories need Premium (tdesktop `ShowStoryLinkPremiumToast`).
    fn open_story_link_box(
        &mut self,
        editing: Option<EntryNumber>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session().is_some_and(|s| s.my_is_premium()) {
            self.set_note(StatusNote::info(tr_with(
                keys::STORY_LINK_PREMIUM,
                &[("link", tr(keys::STORY_PERIOD_PREMIUM_LINK))],
            )));
            cx.notify();
            return;
        }
        let (url, name) = editing
            .and_then(|number| {
                let editor = self.stories.editor.as_deref()?;
                match &editor.scene.item(number)?.kind {
                    ItemKind::Link(link) => Some((link.url.clone(), link.name.clone())),
                    _ => None,
                }
            })
            .unwrap_or_else(|| ("https://".to_owned(), String::new()));
        self.stories
            .editor_link_url
            .update(cx, |input, cx| input.set_value(&url, window, cx));
        self.stories
            .editor_link_name
            .update(cx, |input, cx| input.set_value(&name, window, cx));
        if self.story_editor_panel_active() {
            self.close_media_panel(cx);
        }
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            editor.panel = Panel::Link(editing);
        }
        self.stories
            .editor_link_url
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Create / Save in the link box: a new pill, or the edited one with
    /// its new text. A URL without a scheme gets https://.
    pub(in crate::ui) fn apply_story_link(&mut self, cx: &mut Context<Self>) {
        let typed = self
            .stories
            .editor_link_url
            .read(cx)
            .value()
            .trim()
            .to_string();
        let name = self
            .stories
            .editor_link_name
            .read(cx)
            .value()
            .trim()
            .to_string();
        let url = if typed.contains("://") {
            typed
        } else {
            format!("https://{typed}")
        };
        if quill::story_composer::StoryComposer::link_url_error(&url).is_some()
            || url.trim_end_matches('/').ends_with("://")
        {
            self.set_note(StatusNote::error(tr(keys::STORIES_LINK_INVALID)));
            cx.notify();
            return;
        }
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        let Panel::Link(editing) = editor.panel else {
            return;
        };
        let style = editing
            .and_then(|number| match &editor.scene.item(number)?.kind {
                ItemKind::Link(link) => Some(link.style),
                _ => None,
            })
            .unwrap_or(PillStyle::Framed);
        let kind = ItemKind::Link(LinkItem { url, name, style });
        match editing {
            Some(number) => editor.replace_area(number, kind),
            None => {
                editor.add_area(kind);
            }
        }
        editor.panel = Panel::None;
        cx.notify();
    }

    /// The link box card (tdesktop's has the preview options of a message
    /// link too; a story pill has only its URL and text).
    pub(super) fn story_editor_link_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let editing = matches!(
            self.stories.editor.as_deref().map(|editor| editor.panel),
            Some(Panel::Link(Some(_)))
        );
        let (title, confirm) = if editing {
            (tr(keys::Q_CHATLIST_EDIT_LINK), tr(keys::SETTINGS_SAVE))
        } else {
            (
                tr(keys::Q_CHAT_CREATE_LINK),
                tr(keys::FORMATTING_LINK_CREATE),
            )
        };
        let label = |text: &str| {
            div()
                .text_xs()
                .text_color(gpui_kit::white().opacity(0.6))
                .child(text.to_owned())
        };
        menu_card()
            .w(px(360.))
            .p_4()
            .gap_2()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_string()),
            )
            .child(label(tr(keys::Q_POLLS_LINK_URL)))
            .child(
                Textarea::new(&self.stories.editor_link_url)
                    .aria_label(tr(keys::Q_POLLS_LINK_URL))
                    .h(px(32.)),
            )
            .child(label(tr(keys::PHOTO_EDITOR_LINK_CUSTOMIZE)))
            .child(
                Textarea::new(&self.stories.editor_link_name)
                    .aria_label(tr(keys::PHOTO_EDITOR_LINK_CUSTOMIZE))
                    .h(px(32.)),
            )
            .child(
                div()
                    .pt_2()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("story-link-cancel")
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
                        Button::new("story-link-apply")
                            .label(confirm)
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.apply_story_link(cx))),
                    ),
            )
            .into_any_element()
    }

    /// Photo: a picture from a file, placed as an image item.
    fn pick_story_photo(&mut self, cx: &mut Context<Self>) {
        let asked = self.stories.composer.id;
        if self.story_editor_panel_active() {
            self.close_media_panel(cx);
        }
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            editor.panel = Panel::None;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(keys::Q_MISC_PHOTO).into()),
        });
        self.spawn_screen(cx, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.run_off_ui_scoped_then(
                    move || load_photo(&path),
                    move |this, pixels, cx| {
                        let editor = this
                            .stories
                            .editor
                            .as_deref_mut()
                            .filter(|editor| editor.composer_id == asked);
                        match (editor, pixels) {
                            (Some(editor), Some(pixels)) => editor.place_photo(pixels),
                            (Some(_), None) => this
                                .set_note(StatusNote::error(tr(keys::Q_STORY_EDITOR_PHOTO_FAILED))),
                            (None, _) => {}
                        }
                        cx.notify();
                    },
                    cx,
                );
            });
        })
        .detach();
    }
}

impl StoryEditor {
    /// A picture from a file, as an image item.
    fn place_photo(&mut self, pixels: image::RgbaImage) {
        let pixels = super::enhance::preview_pixels(&pixels);
        let file = super::paint::new_scene_file(&self.work_dir, "photo");
        let (w, h) = pixels.dimensions();
        let aspect = f64::from(h.max(1)) / f64::from(w.max(1));
        let width = quill::story_scene::geometry::media_item_width(aspect);
        self.add_centered(
            ItemKind::Image(ImageItem { file: file.clone() }),
            aspect,
            width,
        );
        self.keep_file(file, pixels);
        self.trim_cache();
    }
}
