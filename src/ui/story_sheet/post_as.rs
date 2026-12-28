//! "Post story as": who the story goes out as, one row with the photo,
//! name and kind of the current choice that opens a menu of the others
//! (tdesktop `SetupPostAs` and `ChooseStoryPostAsBox`). Shown only when
//! there is a choice: the user's own stories plus a channel or group from
//! `getChatsToPostStories`.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use crate::ui::chat_row::chat_avatar;
use crate::ui::pressable::PressableDiv;
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::telegram::envelope::MessageSender;
use std::path::PathBuf;

/// The menu's width; long names truncate.
const MENU_WIDTH: f32 = 360.;

/// One identity a story can be posted as.
#[derive(Clone)]
struct PostAs {
    /// `None` is the user's own stories.
    chat: Option<i64>,
    name: String,
    kind: String,
    photo: Option<PathBuf>,
}

impl QuillApp {
    /// The identities to choose from, the user first; empty while the list
    /// is not in or holds no chat (nothing to choose).
    fn story_post_as_list(&self) -> Vec<PostAs> {
        let Some(session) = self.session() else {
            return Vec::new();
        };
        let chats: Vec<i64> = session
            .stories
            .post_as
            .data()
            .into_iter()
            .flatten()
            .copied()
            .collect();
        if chats.is_empty() {
            return Vec::new();
        }
        let me = session.my_user_id.unwrap_or_default();
        let mut list = vec![PostAs {
            chat: None,
            name: session.message_sender_title(MessageSender::User { user_id: me }),
            kind: tr(keys::STORY_POST_AS_PERSONAL).into(),
            photo: session.user_photo_path(me).map(PathBuf::from),
        }];
        list.extend(chats.into_iter().map(|id| {
            let chat = session.chats.get(&id);
            PostAs {
                chat: Some(id),
                name: chat
                    .map(|chat| chat.title.clone())
                    .unwrap_or_else(|| tr_with(keys::Q_MEDIA_CHAT, &[("id", &id.to_string())])),
                kind: tr(if chat.is_some_and(|chat| chat.is_channel()) {
                    keys::Q_MISC_CHANNEL
                } else {
                    keys::Q_MISC_GROUP
                })
                .into(),
                photo: session.chat_photo_path(ChatId(id)).map(PathBuf::from),
            }
        }));
        list
    }

    /// The "Post story as" section, or `None` when there is nothing to
    /// choose (no list, or only the user) and the list did not fail.
    pub(super) fn story_sheet_post_as(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let composer = &self.stories.composer;
        if composer.is_edit() {
            return None;
        }
        let error = self
            .session()
            .and_then(|session| session.stories.post_as.error().map(str::to_owned));
        let list = self.story_post_as_list();
        if list.is_empty() {
            let error = error?;
            return Some(
                super::section(
                    tr(keys::STORY_POST_AS),
                    div().text_sm().text_color(cx.theme().danger).child(error),
                    cx,
                )
                .into_any_element(),
            );
        }
        let current = composer.post_as();
        let chosen = list
            .iter()
            .find(|entry| entry.chat == current)
            .or_else(|| list.first())
            .cloned()?;
        let busy = composer.stage.busy();
        let view = cx.entity().downgrade();
        let trigger = Button::new("story-sheet-post-as")
            .outline()
            .w_full()
            .h(px(56.))
            .px_3()
            .disabled(busy)
            .accessibility_label(format!("{}: {}", tr(keys::STORY_POST_AS), chosen.name))
            .child(identity_row(&chosen, 36., cx).flex_1())
            .child(
                Icon::new(IconName::ChevronsUpDown)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            );
        let picker = Popover::new("story-sheet-post-as-menu")
            .anchor(Anchor::TopLeft)
            .trigger_style(StyleRefinement::default().w_full())
            .trigger(trigger)
            .content(move |_, _, cx| {
                let popover = cx.entity();
                let rows = list.iter().enumerate().map(|(index, entry)| {
                    let view = view.clone();
                    let popover = popover.clone();
                    let chat = entry.chat;
                    let selected = chat == current;
                    div()
                        .id(("story-sheet-post-as-row", index))
                        .flex()
                        .items_center()
                        .gap_3()
                        .h(px(52.))
                        .flex_none()
                        .px_2()
                        .rounded_md()
                        .role(gpui_kit::Role::MenuItemRadio)
                        .aria_label(format!("{}, {}", entry.name, entry.kind))
                        .tab_index(0)
                        .cursor_pointer()
                        .pressable(cx.theme())
                        .on_click(move |_, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.stories.composer.set_post_as(chat);
                                this.stories.composer.clear_error();
                                cx.notify();
                            });
                            popover.update(cx, |state, cx| state.dismiss(window, cx));
                        })
                        .child(identity_row(entry, 36., cx).flex_1())
                        .when(selected, |row| {
                            row.child(
                                Icon::new(IconName::Check)
                                    .small()
                                    .text_color(cx.theme().primary),
                            )
                        })
                });
                div()
                    .id("story-sheet-post-as-list")
                    .w(px(MENU_WIDTH))
                    .max_h(px(360.))
                    .overflow_y_scroll()
                    .with_scrollbar()
                    .flex()
                    .flex_col()
                    .children(rows)
            });
        Some(
            super::section(tr(keys::STORY_POST_AS), picker, cx)
                .children(
                    error.map(|error| div().text_xs().text_color(cx.theme().danger).child(error)),
                )
                .into_any_element(),
        )
    }
}

/// A photo, the name on one line (right to left where it is written so)
/// and the kind of identity under it.
fn identity_row(entry: &PostAs, photo: f32, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_w_0()
        .child(chat_avatar(&entry.name, entry.photo.as_deref(), photo))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .child(
                    div()
                        .w_full()
                        .text_sm()
                        .font_medium()
                        .text_color(cx.theme().foreground)
                        .child(crate::ui::bidi_line::name_line(entry.name.clone())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(entry.kind.clone()),
                ),
        )
}
