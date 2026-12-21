//! Repost to Story (tdesktop 7.4.7): the share box of one channel post
//! offers it first; the editor opens on a clear canvas over the post
//! photo's colours (or tdesktop's blue-green gradient) with the post
//! drawn as a bubble in the middle, which goes out as a channel-post area
//! that opens the post.
#![deny(clippy::indexing_slicing)]

use super::StoryEditor;
use super::post_card::{PostCard, draw_card};
use crate::ui::app::QuillApp;
use crate::ui::image_decode::{DecodeSize, decode_file};
use crate::ui::status_note::StatusNote;
use gpui_kit::component::{ActiveTheme, Icon, StyledExt};
use gpui_kit::*;
use image::RgbaImage;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::story_scene::{Background, Item, ItemKind, MessageItem, Placement, Rgba};
use quill::telegram::envelope::MessageContent;
use std::path::PathBuf;
use std::sync::Arc;

/// tdesktop's backdrop for a post without a picture:
/// `groupCallMuted1.darker(250)` to `groupCallLive1.darker(300)`.
const NO_PHOTO_BACKGROUND: Background = Background {
    top: Rgba::rgb(0x03, 0x2f, 0x5b),
    bottom: Rgba::rgb(0x04, 0x44, 0x13),
};

/// What the card is drawn from, read on the UI thread.
struct CardSource {
    chat_id: ChatId,
    message_id: MessageId,
    channel: String,
    text: String,
    footer: String,
    photo: Option<PathBuf>,
    dark: bool,
}

impl StoryEditor {
    /// The editor on a clear canvas with the post's card in the middle.
    fn new_repost(
        composer_id: u64,
        post: MessageItem,
        card: RgbaImage,
        background: Background,
    ) -> Self {
        let clear = RgbaImage::from_pixel(9, 16, image::Rgba([0, 0, 0, 0]));
        let mut editor = Self::new(composer_id, clear);
        editor.scene.background = background;
        let (w, h) = card.dimensions();
        let aspect = f64::from(h.max(1)) / f64::from(w.max(1));
        editor
            .assets
            .posts
            .insert((post.chat_id, post.message_id), Arc::new(card));
        let center = (
            quill::story_scene::CANVAS_WIDTH / 2.0,
            quill::story_scene::CANVAS_HEIGHT / 2.0,
        );
        editor.scene.add(Item {
            placement: Placement::centered(center.0, center.1, f64::from(w), aspect, 0.0),
            kind: ItemKind::Message(post),
        });
        editor.opened_as = editor.scene.to_draft().0;
        editor
    }
}

impl QuillApp {
    /// The one post the share box is open for, when it can go to a story.
    pub(in crate::ui) fn story_repost_target(&self) -> Option<(ChatId, MessageId)> {
        if self.windows.in_window() {
            return None;
        }
        let draft = self.forward_draft()?;
        let [id] = draft.message_ids.as_slice() else {
            return None;
        };
        let session = self.session()?;
        let chat = session.chats.get(&draft.from_chat_id.0)?;
        let message = session
            .histories
            .get(&draft.from_chat_id.0)?
            .messages
            .get(&id.0)?;
        let protected = session.chat_has_protected_content(draft.from_chat_id);
        quill::story_post_repost::can_repost(chat, message, protected)
            .then_some((draft.from_chat_id, *id))
    }

    fn story_card_source(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &App,
    ) -> Option<CardSource> {
        let session = self.session()?;
        let chat = session.chats.get(&chat_id.0)?;
        let message = session
            .histories
            .get(&chat_id.0)?
            .messages
            .get(&message_id.0)?;
        let roots = self.media_display_roots();
        let photo = match &message.content {
            MessageContent::Photo(photo) => {
                crate::ui::message_media::photo_display_path(photo, &session.media.files, &roots)
            }
            _ => None,
        };
        let time = quill::state::message_time_hhmm(message.date).unwrap_or_default();
        let footer = match message
            .interaction_info
            .as_ref()
            .map(|info| info.view_count)
        {
            Some(views) if views > 0 => format!(
                "{} \u{b7} {time}",
                crate::ui::statistics::format_view_count(views)
            ),
            _ => time,
        };
        Some(CardSource {
            chat_id,
            message_id,
            channel: chat.title.clone(),
            text: quill::story_post_repost::card_text(&message.content),
            footer,
            photo,
            dark: cx.theme().is_dark(),
        })
    }

    /// The share box's "Repost to Story": close the box, open a new story
    /// and the editor on the post.
    pub(in crate::ui) fn repost_to_story(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((chat_id, message_id)) = self.story_repost_target() else {
            return;
        };
        let Some(source) = self.story_card_source(chat_id, message_id, cx) else {
            return;
        };
        self.close_forward_picker(window, cx);
        self.end_selection(window, cx);
        self.open_story_composer(window, cx);
        if !self.stories.composer.is_open() {
            return;
        }
        let asked = self.stories.composer.id;
        self.run_off_ui_scoped_then(
            move || {
                let photo = source
                    .photo
                    .as_deref()
                    .and_then(|path| decode_file(path, DecodeSize::FULL).ok());
                let background = photo
                    .as_ref()
                    .map_or(NO_PHOTO_BACKGROUND, super::enhance::dominant_background);
                let card = draw_card(&PostCard {
                    channel: source.channel,
                    text: source.text,
                    footer: source.footer,
                    photo,
                    dark: source.dark,
                })?;
                Some((source.chat_id, source.message_id, card, background))
            },
            move |this, drawn, cx| {
                if this.stories.composer.id != asked || !this.stories.composer.is_open() {
                    return;
                }
                match drawn {
                    Some((chat_id, message_id, card, background)) => {
                        let post = MessageItem {
                            chat_id: chat_id.0,
                            message_id: message_id.0,
                            dark: None,
                            links_back: true,
                        };
                        this.stories.editor = Some(Box::new(StoryEditor::new_repost(
                            asked, post, card, background,
                        )));
                    }
                    None => this.set_note(StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_RENDER))),
                }
                cx.notify();
            },
            cx,
        );
    }
}

impl QuillApp {
    /// The share box's first row while it is open for one post that can
    /// go to a story (tdesktop's gradient "Repost to Story" tile).
    pub(in crate::ui) fn story_repost_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.story_repost_target()?;
        let label = tr(keys::REPOST_TO_STORY).replace('\n', " ");
        let theme = cx.theme();
        Some(
            div()
                .id("share-repost-to-story")
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_md()
                .cursor_pointer()
                .hover(|this| this.bg(theme.list_hover))
                .role(gpui_kit::Role::Button)
                .aria_label(label.clone())
                .child(
                    div()
                        .size(px(40.))
                        .flex_none()
                        .rounded_full()
                        .bg(linear_gradient(
                            135.,
                            linear_color_stop(gpui_kit::rgb(0x3fa4f7), 0.),
                            linear_color_stop(gpui_kit::rgb(0x5bd170), 1.),
                        ))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(gpui_kit::assets::IconName::CirclePlus)
                                .size(px(20.))
                                .text_color(gpui_kit::white()),
                        ),
                )
                .child(div().text_sm().font_medium().child(label))
                .on_click(cx.listener(|this, _, window, cx| this.repost_to_story(window, cx)))
                .into_any_element(),
        )
    }
}
