//! Methods moved out of `story_albums.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::scroll_load::{loading_row, watch_scroll};
use gpui_kit::TestSupportExt;
use quill::lang::{keys, tr, tr_with};

/// The tallest a section of the story page grows before it scrolls.
const SECTION_MAX_HEIGHT: f32 = 220.;

impl QuillApp {
    /// Phase 9.7: the chat story page overlay — story albums (list +
    /// opened album), chat-page stories with pin/unpin, and the paginated
    /// archive list. The status line renders the honest
    /// `Session::story_page_ops` state (Sending / Succeeded / Failed).
    pub(in crate::ui) fn story_page_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(page) = self.stories.page.as_ref() else {
            return div().into_any_element();
        };
        let chat_id = page.chat_id;
        let open_album = page.view.open_album();
        let view = page.view;
        let new_album_name = page.new_album_name.clone();
        // One mutation of the page at a time (`story_page_mutate`): its
        // buttons are off while one is in flight, not silently ignored.
        let busy = self
            .session()
            .is_some_and(|s| s.stories.page_ops.mutating(chat_id));
        let rename_input = page.rename_input.clone();
        let title = self
            .session()
            .and_then(|s| s.chats.get(&chat_id.0))
            .map(|c| c.title.clone())
            .unwrap_or_else(|| tr_with(keys::Q_MEDIA_CHAT_3, &[("0", &chat_id.0.to_string())]));
        // Honest operation state: Checking shows as `Sending` (the load
        // already fired), mutations label their action, failures carry
        // the TDLib reason.
        let op_status = self
            .session()
            .and_then(|s| s.stories.page_ops.status_for(Some(chat_id)).cloned())
            .map(|op| match op.state {
                StoryPageOpState::Checking { .. } => format!("{}…", op.kind.label()),
                StoryPageOpState::Sending { .. } => format!("{}…", op.kind.label()),
                StoryPageOpState::Succeeded { .. } => {
                    tr_with(keys::Q_MEDIA_DONE, &[("label", op.kind.label())])
                }
                StoryPageOpState::Failed { reason, .. } => tr_with(
                    keys::Q_MEDIA_FAILED,
                    &[("label", op.kind.label()), ("reason", &reason.to_string())],
                ),
            });
        let label_for = |story_id: i32| {
            let caption = self
                .session()
                .and_then(|s| s.stories.stories.get(&(chat_id.0, story_id)))
                .map(|story| story.caption.clone())
                .unwrap_or_default();
            let snippet: String = caption.chars().take(40).collect();
            if snippet.is_empty() {
                tr_with(keys::Q_MEDIA_STORY, &[("story_id", &story_id.to_string())])
            } else {
                tr_with(
                    keys::Q_MEDIA_STORY_2,
                    &[
                        ("story_id", &story_id.to_string()),
                        ("snippet", &snippet.to_string()),
                    ],
                )
            }
        };

        let mut body = div().flex().flex_col().gap_3();
        if page.picker.is_some() {
            body = body.child(self.album_picker_view(cx));
        } else if let Some(album_id) = open_album {
            // ---- Opened album: rename, delete, stories, add. ----
            let name = self
                .session()
                .and_then(|s| s.stories.albums.get(&chat_id.0))
                .and_then(|albums| albums.iter().find(|a| a.id == album_id))
                .map(|a| a.name.clone())
                .unwrap_or_else(|| {
                    tr_with(keys::Q_MEDIA_ALBUM, &[("album_id", &album_id.to_string())])
                });
            let story_ids: Vec<i32> = self
                .session()
                .and_then(|s| s.stories.album_stories.get(&(chat_id.0, album_id)))
                .cloned()
                .unwrap_or_default();
            let mut detail = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("story-page-back")
                                .label(tr(keys::Q_MEDIA_ALBUMS))
                                .ghost()
                                .text_color(cx.theme().foreground)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.back_to_story_albums(cx);
                                })),
                        )
                        .child(
                            div()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child(name.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Textarea::new(&rename_input)
                                .aria_label(tr(keys::Q_MEDIA_STORY_ALBUM_NAME))
                                .h(px(36.))
                                .flex_1(),
                        )
                        .child(
                            Button::new("story-page-rename")
                                .disabled(busy)
                                .label(tr(keys::Q_MEDIA_RENAME))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.rename_story_album(cx);
                                })),
                        ),
                )
                .child(
                    Button::new("story-page-delete")
                        .disabled(busy)
                        .label(if view.delete_armed(album_id) {
                            tr(keys::Q_MEDIA_CONFIRM_DELETE)
                        } else {
                            tr(keys::Q_MEDIA_DELETE_ALBUM)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.delete_story_album(album_id, cx);
                        })),
                );
            let album_story_ids = story_ids.clone();
            for story_id in story_ids {
                let label = label_for(story_id);
                let list_ids = album_story_ids.clone();
                detail = detail.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(cx.theme().secondary)
                        .child(
                            div()
                                .id(("story-page-album-view", story_id as u64))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .rounded_sm()
                                .px_1()
                                .py_0p5()
                                .role(gpui_kit::Role::Button)
                                .aria_label(label.clone())
                                .tab_index(0)
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .hover(|style| style.bg(cx.theme().accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_story_from_page(chat_id, &list_ids, story_id, cx);
                                }))
                                .child(label),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new(("story-page-album-top", story_id as u64))
                                        .disabled(busy)
                                        .label(tr(keys::Q_MEDIA_TOP))
                                        .ghost()
                                        .text_color(cx.theme().foreground)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.move_story_to_album_top(album_id, story_id, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("story-page-album-remove", story_id as u64))
                                        .disabled(busy)
                                        .label(tr(keys::BOX_REMOVE))
                                        .ghost()
                                        .text_color(cx.theme().foreground)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_story_from_album(album_id, story_id, cx);
                                        })),
                                ),
                        ),
                );
            }
            detail = detail.child(
                div().flex().items_center().gap_2().child(
                    Button::new("story-page-add-stories")
                        .label(tr(keys::Q_MEDIA_ALBUM_ADD_STORIES))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_album_picker(AlbumPickerTarget::Album(album_id), cx);
                        })),
                ),
            );
            body = body.child(detail);
        } else {
            // ---- Album list + create form. ----
            let albums: Vec<(i32, String)> = self
                .session()
                .and_then(|s| s.stories.albums.get(&chat_id.0))
                .map(|albums| albums.iter().map(|a| (a.id, a.name.clone())).collect())
                .unwrap_or_default();
            let mut list = div().flex().flex_col().gap_2().child(
                div()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(tr(keys::Q_MEDIA_ALBUMS_2)),
            );
            for (index, (album_id, name)) in albums.iter().enumerate() {
                let album_id = *album_id;
                let at_top = index == 0;
                let at_bottom = index + 1 == albums.len();
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(cx.theme().secondary)
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new(("story-page-open", album_id as u64))
                                        .label(tr(keys::PROFILE_OPEN_APP_SHORT))
                                        .ghost()
                                        .text_color(cx.theme().foreground)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_story_album(album_id, window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("story-page-up", album_id as u64))
                                        .label("↑")
                                        .ghost()
                                        .text_color(cx.theme().foreground)
                                        .disabled(at_top)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.move_story_album(album_id, true, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("story-page-down", album_id as u64))
                                        .label("↓")
                                        .ghost()
                                        .text_color(cx.theme().foreground)
                                        .disabled(at_bottom)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.move_story_album(album_id, false, cx);
                                        })),
                                ),
                        ),
                );
            }
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr(keys::Q_MEDIA_NEW_ALBUM)),
                    )
                    .child(
                        Textarea::new(&new_album_name)
                            .aria_label(tr(keys::Q_MEDIA_NEW_STORY_ALBUM_NAME))
                            .h(px(36.)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("story-page-choose-stories")
                                    .label(tr(keys::Q_MEDIA_ALBUM_CHOOSE_STORIES))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_album_picker(AlbumPickerTarget::NewAlbum, cx);
                                    })),
                            )
                            .child(
                                Button::new("story-page-create")
                                    .disabled(busy)
                                    .label(tr(keys::Q_MEDIA_CREATE_ALBUM))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.create_story_album(cx);
                                    })),
                            ),
                    ),
            );
            // ---- Chat-page stories with pin/unpin. ----
            let (pinned, chat_page_ids): (Vec<i32>, Vec<i32>) = self
                .session()
                .and_then(|s| s.stories.chat_page_stories.get(&chat_id.0))
                .map(|state| (state.pinned_story_ids.clone(), state.story_ids.clone()))
                .unwrap_or_default();
            let mut chat_page = div().flex().flex_col().gap_2().child(
                div()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(tr(keys::Q_MEDIA_CHAT_PAGE_STORIES)),
            );
            let (posted_scroll, archive_scroll) = match self.stories.page.as_ref() {
                Some(page) => (page.posted_scroll.clone(), page.archive_scroll.clone()),
                None => Default::default(),
            };
            let mut posted_rows = div()
                .id("story-page-posted")
                .flex()
                .flex_col()
                .gap_2()
                .max_h(px(SECTION_MAX_HEIGHT))
                .overflow_y_scroll()
                .scrollbar_for(&posted_scroll)
                .on_scroll(watch_scroll(cx, Self::story_posted_more));
            for story_id in &chat_page_ids {
                let story_id = *story_id;
                let label = label_for(story_id);
                let is_pinned = pinned.contains(&story_id);
                let list_ids = chat_page_ids.clone();
                posted_rows = posted_rows.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(cx.theme().secondary)
                        .child(
                            div()
                                .id(("story-page-posted-view", story_id as u64))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .rounded_sm()
                                .px_1()
                                .py_0p5()
                                .role(gpui_kit::Role::Button)
                                .aria_label(label.clone())
                                .tab_index(0)
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .hover(|style| style.bg(cx.theme().accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_story_from_page(chat_id, &list_ids, story_id, cx);
                                }))
                                .child(label),
                        )
                        .child(
                            Button::new(("story-page-pin", story_id as u64))
                                .disabled(busy)
                                .label(if is_pinned {
                                    tr(keys::Q_MEDIA_UNPIN)
                                } else {
                                    tr(keys::CONTEXT_PIN_MSG)
                                })
                                .ghost()
                                .text_color(cx.theme().foreground)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_story_pin(story_id, cx);
                                })),
                        ),
                );
            }
            if self.chat_page_loading() && self.chat_page_has_more() {
                posted_rows = posted_rows.child(loading_row("story-page-posted-loading", cx));
            }
            chat_page = chat_page.child(posted_rows);
            // ---- Archive. ----
            let archived_ids: Vec<i32> = self
                .session()
                .and_then(|s| s.stories.archived_stories.get(&chat_id.0))
                .map(|state| state.story_ids.clone())
                .unwrap_or_default();
            let mut archive = div().flex().flex_col().gap_2().child(
                div()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(tr(keys::Q_MEDIA_ARCHIVE)),
            );
            let mut archive_rows = div()
                .id("story-page-archive")
                .flex()
                .flex_col()
                .gap_2()
                .max_h(px(SECTION_MAX_HEIGHT))
                .overflow_y_scroll()
                .scrollbar_for(&archive_scroll)
                .on_scroll(watch_scroll(cx, Self::story_archive_more));
            for story_id in &archived_ids {
                let story_id = *story_id;
                let label = label_for(story_id);
                let list_ids = archived_ids.clone();
                archive_rows = archive_rows.child(
                    div()
                        .id(("story-page-archive-view", story_id as u64))
                        .cursor_pointer()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(cx.theme().secondary)
                        .hover(|style| style.bg(cx.theme().accent))
                        .role(gpui_kit::Role::Button)
                        .aria_label(label.clone())
                        .tab_index(0)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_story_from_page(chat_id, &list_ids, story_id, cx);
                        }))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().foreground)
                                .child(label),
                        ),
                );
            }
            if self.archived_loading() && self.picker_has_more() {
                archive_rows = archive_rows.child(loading_row("story-page-archive-loading", cx));
            }
            archive = archive.child(archive_rows);
            body = body.child(list).child(chat_page).child(archive);
        }

        DismissLayer::new(
            "story-page-overlay",
            cx.listener(|this, _, _, cx| this.close_story_page(cx)),
        )
        .layer(|layer| {
            layer
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x000000e6))
        })
        .content(
            div()
                .id("story-page-panel")
                .test_support()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .max_w(px(560.))
                .max_h_full()
                .overflow_y_scroll()
                .with_scrollbar()
                .rounded_lg()
                .bg(cx.theme().popover)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child(tr_with(
                                    keys::Q_MEDIA_STORIES_2,
                                    &[("title", &title.to_string())],
                                )),
                        )
                        .child(
                            Button::new("story-page-close")
                                .icon(gpui_kit::assets::IconName::X)
                                .tooltip(tr(keys::CLOSE))
                                .accessibility_label(tr(keys::CLOSE))
                                .ghost()
                                .text_color(cx.theme().foreground)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_story_page(cx);
                                })),
                        ),
                )
                .when_some(op_status, |this, status| {
                    this.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(status),
                    )
                })
                .child(body),
        )
        .into_any_element()
    }
}
