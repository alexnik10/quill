//! Post & album cards for the Newsfeed in both Collapsed (compact scannable
//! rows) and Expanded (full post cards with "Show more" cutoff and inline media)
//! modes, plus the inline Undo card matching tdesktop's `NewsHiddenCard`.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chat_row::chat_avatar;
use super::super::newsfeed_state::{HiddenChannelEntry, NewsfeedItemKey};
use super::media::{
    clamp_collapsed_preview, collect_post_media, format_compact_count, format_newsfeed_time,
    post_body_text, post_body_with_entities, render_collapsed_media_thumb,
    render_expanded_media_preview, truncate_expanded_post_with_entities,
};
use super::transition::{TransitionSample, lerp};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr, tr_with};
use quill::local_path::sandboxed_display_path;
use quill::settings::NewsfeedViewMode;
use quill::telegram::envelope::{
    ChannelMemberStatus, MessageContent, NewsfeedRecommendation, ParsedMessage,
};
use std::path::PathBuf;

/// Channel metadata resolved once per rendered post or album.
struct PostChannelMeta {
    chat_id: ChatId,
    message_id: MessageId,
    channel_title: String,
    avatar_path: Option<PathBuf>,
    member_status: Option<ChannelMemberStatus>,
    is_hidden_from_chats: bool,
    time_text: String,
    view_count: i32,
}

impl QuillApp {
    /// Renders either a Collapsed post row, an Expanded post/album card, or an
    /// inline Undo card if the channel was hidden in this session, wrapped for
    /// smooth height transitions and scroll-anchor tracking.
    pub(super) fn render_newsfeed_post_card(
        &self,
        messages: &[ParsedMessage],
        recommendation: Option<NewsfeedRecommendation>,
        sample: &TransitionSample,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let primary = messages.first()?;
        let chat_id = primary.chat_id;
        let key = NewsfeedItemKey::Post {
            chat_id: chat_id.0,
            message_id: primary.id.0,
        };
        if let Some(hidden) = self.newsfeed.hidden_channels.get(&chat_id.0) {
            let card = self.render_hidden_channel_card(hidden, cx);
            return Some(self.wrap_animated_newsfeed_card(key, sample.target, sample, card));
        }

        let meta = self.resolve_post_channel_meta(primary);
        let card = match sample.target {
            NewsfeedViewMode::Collapsed => self.render_collapsed_post_row(
                messages,
                &meta,
                recommendation,
                sample.expansion,
                cx,
            ),
            NewsfeedViewMode::Expanded => self.render_expanded_post_card(
                messages,
                &meta,
                recommendation,
                sample.expansion,
                cx,
            ),
        };
        Some(self.wrap_animated_newsfeed_card(key, sample.target, sample, card))
    }

    fn resolve_post_channel_meta(&self, primary: &ParsedMessage) -> PostChannelMeta {
        let chat_id = primary.chat_id;
        let session = self.session();
        let chat = session.and_then(|s| s.chats.get(&chat_id.0));
        let channel_title = chat
            .map(|c| c.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("{} {}", tr(keys::FILTERS_TYPE_CHANNELS), chat_id.0));
        let avatar_path: Option<PathBuf> = chat
            .and_then(|c| c.photo_file_id)
            .and_then(|fid| session.and_then(|s| s.media.files.get(&fid)))
            .and_then(|f| sandboxed_display_path(f.local.path(), &self.media_display_roots()));
        let member_status = chat.and_then(|c| c.member_status());
        let is_hidden_from_chats =
            session.is_some_and(|s| s.chat_is_hidden_from_chat_lists(chat_id));
        let view_count = primary
            .interaction_info
            .as_ref()
            .map(|info| info.view_count)
            .unwrap_or(0);

        PostChannelMeta {
            chat_id,
            message_id: primary.id,
            channel_title,
            avatar_path,
            member_status,
            is_hidden_from_chats,
            time_text: format_newsfeed_time(primary.date),
            view_count,
        }
    }

    /// Compact scannable row matching Telegram Desktop's `NewsShortLayout`.
    fn render_collapsed_post_row(
        &self,
        messages: &[ParsedMessage],
        meta: &PostChannelMeta,
        recommendation: Option<NewsfeedRecommendation>,
        expansion: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let chat_id = meta.chat_id;
        let message_id = meta.message_id;
        let media_roots = self.media_display_roots();
        let previews = collect_post_media(messages, self.session(), &media_roots, false);
        let first_media = previews.first();
        let has_media = first_media.is_some();

        let body_raw = post_body_text(messages);
        let snippet = clamp_collapsed_preview(&body_raw, has_media);

        // Top line: small avatar, channel name, timestamp, optional views.
        let mut header_line = div().flex().items_center().gap_1p5().min_w_0().child(
            div()
                .id(("newsfeed-collapsed-channel", message_id.0 as u64))
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.newsfeed_open_chat(chat_id, message_id.0, recommendation, window, cx);
                }))
                .child(chat_avatar(
                    &meta.channel_title,
                    meta.avatar_path.as_deref(),
                    20.,
                ))
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .font_semibold()
                        .truncate()
                        .text_color(theme.foreground)
                        .child(super::super::bidi_line::name_line(
                            meta.channel_title.clone(),
                        )),
                ),
        );

        if !meta.time_text.is_empty() {
            header_line = header_line.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(meta.time_text.clone()),
            );
        }
        if meta.view_count > 0 {
            header_line = header_line.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        Icon::new(IconName::Eye)
                            .size(px(11.))
                            .text_color(theme.muted_foreground),
                    )
                    .child(format_compact_count(meta.view_count)),
            );
        }

        let mut left_col = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(header_line);

        if !snippet.is_empty() {
            let snippet_selector = format!("newsfeed-collapsed-snippet-{}", message_id.0);
            left_col = left_col.child(
                div()
                    .id(("newsfeed-collapsed-open", message_id.0 as u64))
                    .debug_selector(move || snippet_selector.clone())
                    .test_support()
                    .w_full()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.newsfeed_open_message(chat_id, message_id, recommendation, window, cx);
                    }))
                    .child(super::super::bidi_line::aligned_block(snippet).w_full()),
            );
        }

        let mut right_side = div().flex().items_center().gap_1p5().flex_none();
        let m = self.shape();
        let thumb_side = px((m.chat_row_photo + 12.).clamp(44., 56.));
        if let Some(preview) = first_media {
            let file_type = preview.file_type;
            let thumb_selector = format!("newsfeed-collapsed-thumb-{}", message_id.0);
            let thumb = render_collapsed_media_thumb(
                ("newsfeed-collapsed-thumb", message_id.0 as u64),
                preview,
                messages.len(),
                thumb_side,
                &theme,
            )
            .debug_selector(move || thumb_selector.clone())
            .test_support()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.newsfeed_open_media(
                    chat_id,
                    message_id,
                    file_type,
                    recommendation,
                    window,
                    cx,
                );
            }));
            right_side = right_side.child(thumb);
        }

        right_side = right_side.child(self.build_post_menu_button(meta, recommendation, true, cx));

        let row_selector = format!("newsfeed-collapsed-row-{}", message_id.0);
        let pad_x = px(m.chat_row_side_padding.max(10.));
        let pad_y = px(lerp(
            (m.chat_row_side_padding * 0.75).max(8.),
            m.chat_row_side_padding.max(10.),
            expansion,
        ));
        let card_bg = if self.card_glass(cx).is_some() {
            theme.secondary.opacity(0.84)
        } else {
            theme.secondary
        };
        div()
            .id(("newsfeed-post-card", message_id.0 as u64))
            .debug_selector(move || row_selector.clone())
            .test_support()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(m.chat_row_gap.max(8.)))
            .px(pad_x)
            .py(pad_y)
            .rounded_lg()
            .bg(card_bg)
            .border_1()
            .border_color(theme.border)
            .child(left_col)
            .child(right_side)
            .into_any_element()
    }

    /// Full post card matching Telegram Desktop's `NewsExpandedLayout`.
    fn render_expanded_post_card(
        &self,
        messages: &[ParsedMessage],
        meta: &PostChannelMeta,
        recommendation: Option<NewsfeedRecommendation>,
        expansion: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let chat_id = meta.chat_id;
        let message_id = meta.message_id;
        let primary = messages.first();

        // Header: 32px avatar + channel title + News/Chats action + `⋯` menu.
        let title_button = div()
            .id(("newsfeed-channel-open", message_id.0 as u64))
            .flex()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.newsfeed_open_chat(chat_id, message_id.0, recommendation, window, cx);
            }))
            .child(chat_avatar(
                &meta.channel_title,
                meta.avatar_path.as_deref(),
                32.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .font_semibold()
                            .truncate()
                            .text_color(theme.foreground)
                            .child(super::super::bidi_line::name_line(
                                meta.channel_title.clone(),
                            )),
                    )
                    .when(!meta.time_text.is_empty(), |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(meta.time_text.clone()),
                        )
                    }),
            );

        let channel_action = self.build_channel_action_button(meta, cx);
        let menu_button = self.build_post_menu_button(meta, recommendation, false, cx);

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(title_button)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(channel_action)
                    .child(menu_button),
            );

        // Post / album text with "Show more" cutoff for long posts.
        let mut content_col = div().flex().flex_col().w_full().min_w_0().gap_2();
        let (body_text, body_entities) = post_body_with_entities(messages);
        if !body_text.is_empty() {
            let is_expanded_text = self
                .newsfeed
                .expanded_posts
                .contains(&(chat_id.0, message_id.0));
            let truncated = if is_expanded_text {
                None
            } else {
                truncate_expanded_post_with_entities(&body_text, &body_entities)
            };
            let (display_text, display_entities) =
                truncated.clone().unwrap_or((body_text, body_entities));
            let body_rtl = quill::text::is_rtl_text(&display_text);
            let rich_el = super::super::message_text::rich_text_full_width(
                &display_text,
                &display_entities,
                (chat_id.0, message_id.0 as u64),
                &self.message_ui.revealed,
                px(14.),
                &Default::default(),
                &Default::default(),
                cx,
            );
            let body_selector = format!("newsfeed-expanded-body-{}", message_id.0);
            content_col = content_col.child(
                div()
                    .id(("newsfeed-expanded-body", message_id.0 as u64))
                    .debug_selector(move || body_selector.clone())
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(rich_el),
            );
            if truncated.is_some() {
                let more_selector = format!("newsfeed-show-more-{}", message_id.0);
                content_col = content_col.child(
                    div()
                        .id(("newsfeed-show-more-wrap", message_id.0 as u64))
                        .debug_selector(move || more_selector.clone())
                        .test_support()
                        .flex()
                        .when(body_rtl, |d| d.justify_end())
                        .child(
                            Button::new(format!("newsfeed-show-more-btn-{}", message_id.0))
                                .label(tr(keys::CHANNELS_YOUR_MORE))
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.expand_newsfeed_post(chat_id.0, message_id.0, cx);
                                })),
                        ),
                );
            }
        }

        // Large inline media / album preview when the post carries media.
        let media_roots = self.media_display_roots();
        let previews = collect_post_media(messages, self.session(), &media_roots, true);
        if let Some(first_media) = previews.first() {
            let file_type = first_media.file_type;
            if let Some(media_el) = render_expanded_media_preview(
                format!("newsfeed-exp-{}", message_id.0),
                &previews,
                messages.len(),
                &theme,
            ) {
                content_col = content_col.child(media_el.cursor_pointer().on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.newsfeed_open_media(
                            chat_id,
                            message_id,
                            file_type,
                            recommendation,
                            window,
                            cx,
                        );
                    },
                )));
            }
        }

        // Web preview / Instant View link when present.
        if let Some(primary) = primary
            && let MessageContent::Text(ref text) = primary.content
            && let Some(ref preview) = text.link_preview
            && !preview.url.is_empty()
        {
            let link_url = preview.url.clone();
            let iv_url = preview.url.clone();
            let has_iv = preview.instant_view_version > 0;
            let mut link_row = div().flex().items_center().gap_1p5().child(
                Button::new(format!("newsfeed-open-link-{}", message_id.0))
                    .label(if preview.title.is_empty() {
                        preview.url.clone()
                    } else {
                        preview.title.clone()
                    })
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.newsfeed_open_link(
                            chat_id.0,
                            message_id.0,
                            &link_url,
                            recommendation,
                            cx,
                        );
                    })),
            );
            if has_iv {
                link_row = link_row.child(
                    Button::new(format!("newsfeed-instant-view-{}", message_id.0))
                        .label(tr(keys::Q_NEWSFEED_INSTANT_VIEW))
                        .xsmall()
                        .outline()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.newsfeed_open_instant_view(
                                chat_id.0,
                                message_id.0,
                                &iv_url,
                                recommendation,
                                cx,
                            );
                        })),
                );
            }
            content_col = content_col.child(link_row);
        }

        // Reactions row when present.
        if let Some(primary) = primary
            && let Some(ref info) = primary.interaction_info
        {
            let chips = info.display_chips();
            if !chips.is_empty() {
                let mut row = div().flex().flex_wrap().gap_1();
                for chip in chips.iter().take(6) {
                    let Some(emoji) = chip.reaction_type.emoji_text() else {
                        continue;
                    };
                    row = row.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(theme.muted)
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.foreground)
                            .child(format!(
                                "{} {}",
                                emoji,
                                format_compact_count(chip.total_count)
                            )),
                    );
                }
                content_col = content_col.child(row);
            }
        }

        // Footer: metadata (views) + Open / Copy Link / Share actions.
        let mut footer_left = div().flex().items_center().gap_2();
        if meta.view_count > 0 {
            footer_left = footer_left.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        Icon::new(IconName::Eye)
                            .size(px(12.))
                            .text_color(theme.muted_foreground),
                    )
                    .child(format_compact_count(meta.view_count)),
            );
        } else if !meta.time_text.is_empty() {
            footer_left = footer_left.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(meta.time_text.clone()),
            );
        }

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_1p5()
            .border_t_1()
            .border_color(theme.border)
            .child(footer_left)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(format!("newsfeed-open-{}", message_id.0))
                            .label(tr(keys::Q_NEWSFEED_OPEN_MESSAGE))
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.newsfeed_open_message(
                                    chat_id,
                                    message_id,
                                    recommendation,
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(format!("newsfeed-copy-{}", message_id.0))
                            .icon(IconName::Link)
                            .xsmall()
                            .ghost()
                            .tooltip(tr(keys::CONTEXT_COPY_LINK))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.newsfeed_copy_link(chat_id, message_id, recommendation, cx);
                            })),
                    )
                    .child(
                        Button::new(format!("newsfeed-share-{}", message_id.0))
                            .label(tr(keys::BACKGROUND_SHARE))
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.newsfeed_share_message(
                                    chat_id,
                                    message_id,
                                    recommendation,
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );

        let card_selector = format!("newsfeed-expanded-card-{}", message_id.0);
        let m = self.shape();
        let pad_x = px(m.chat_row_side_padding.max(10.));
        let pad_y = px(lerp(
            (m.chat_row_side_padding * 0.75).max(8.),
            m.chat_row_side_padding.max(10.),
            expansion,
        ));
        let card_bg = if self.card_glass(cx).is_some() {
            theme.secondary.opacity(0.84)
        } else {
            theme.secondary
        };
        div()
            .id(("newsfeed-post-card", message_id.0 as u64))
            .debug_selector(move || card_selector.clone())
            .test_support()
            .flex()
            .flex_col()
            .gap(px(m.chat_row_gap.max(8.)))
            .px(pad_x)
            .py(pad_y)
            .rounded_lg()
            .bg(card_bg)
            .border_1()
            .border_color(theme.border)
            .child(header)
            .child(content_col)
            .child(footer)
            .into_any_element()
    }

    fn build_channel_action_button(
        &self,
        meta: &PostChannelMeta,
        cx: &mut Context<Self>,
    ) -> Button {
        let chat_id = meta.chat_id;
        let message_id = meta.message_id;
        let disabled = self
            .session()
            .is_some_and(|s| s.newsfeed.hidden_toggle_in_flight(chat_id.0));
        match meta.member_status {
            Some(
                ChannelMemberStatus::Member
                | ChannelMemberStatus::Administrator
                | ChannelMemberStatus::Creator
                | ChannelMemberStatus::Restricted,
            ) if meta.is_hidden_from_chats => {
                Button::new(format!("newsfeed-channel-act-{}", message_id.0))
                    .label(tr(keys::Q_NEWSFEED_ADD_TO_CHATS))
                    .xsmall()
                    .outline()
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_channel_hidden_from_chats(chat_id, false, cx);
                    }))
            }
            Some(
                ChannelMemberStatus::Member
                | ChannelMemberStatus::Administrator
                | ChannelMemberStatus::Creator
                | ChannelMemberStatus::Restricted,
            ) => Button::new(format!("newsfeed-channel-act-{}", message_id.0))
                .label(tr(keys::Q_NEWSFEED_HIDE_FROM_CHATS))
                .xsmall()
                .ghost()
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_channel_hidden_from_chats(chat_id, true, cx);
                })),
            _ => Button::new(format!("newsfeed-channel-act-{}", message_id.0))
                .label(tr(keys::Q_NEWSFEED_ADD_TO_NEWS))
                .xsmall()
                .outline()
                .disabled(disabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_channel_hidden_from_chats(chat_id, true, cx);
                })),
        }
    }

    fn build_post_menu_button(
        &self,
        meta: &PostChannelMeta,
        recommendation: Option<NewsfeedRecommendation>,
        include_channel_toggle: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let chat_id = meta.chat_id;
        let message_id = meta.message_id;
        let owner = cx.entity().downgrade();
        let hide_label = tr_with(
            keys::Q_NEWSFEED_HIDE_CHANNEL,
            &[("channel", &meta.channel_title)],
        );
        let hide_title = meta.channel_title.clone();
        let (toggle_label, toggle_target) = match meta.member_status {
            Some(
                ChannelMemberStatus::Member
                | ChannelMemberStatus::Administrator
                | ChannelMemberStatus::Creator
                | ChannelMemberStatus::Restricted,
            ) if meta.is_hidden_from_chats => (tr(keys::Q_NEWSFEED_ADD_TO_CHATS), false),
            Some(
                ChannelMemberStatus::Member
                | ChannelMemberStatus::Administrator
                | ChannelMemberStatus::Creator
                | ChannelMemberStatus::Restricted,
            ) => (tr(keys::Q_NEWSFEED_HIDE_FROM_CHATS), true),
            _ => (tr(keys::Q_NEWSFEED_ADD_TO_NEWS), true),
        };

        Button::new(format!("newsfeed-card-menu-{}", message_id.0))
            .icon(IconName::Ellipsis)
            .xsmall()
            .ghost()
            .dropdown_menu(move |menu, _, _| {
                let w1 = owner.clone();
                let w2 = owner.clone();
                let w3 = owner.clone();
                let w4 = owner.clone();
                let w5 = owner.clone();
                let w6 = owner.clone();
                let w7 = owner.clone();
                let hide_title = hide_title.clone();
                let mut menu = menu
                    .item(
                        PopupMenuItem::new(tr(keys::Q_NEWSFEED_INTERESTING)).on_click(
                            move |_, _, cx| {
                                let _ = w1.update(cx, |this, cx| {
                                    this.newsfeed_set_message_interest(
                                        chat_id.0,
                                        message_id.0,
                                        true,
                                        cx,
                                    );
                                });
                            },
                        ),
                    )
                    .item(
                        PopupMenuItem::new(tr(keys::Q_NEWSFEED_FEWER_LIKE_THIS)).on_click(
                            move |_, _, cx| {
                                let _ = w2.update(cx, |this, cx| {
                                    this.newsfeed_set_message_interest(
                                        chat_id.0,
                                        message_id.0,
                                        false,
                                        cx,
                                    );
                                });
                            },
                        ),
                    );
                if include_channel_toggle {
                    menu = menu.item(PopupMenuItem::new(toggle_label).on_click(move |_, _, cx| {
                        let _ = w7.update(cx, |this, cx| {
                            this.toggle_channel_hidden_from_chats(chat_id, toggle_target, cx);
                        });
                    }));
                }
                menu.item(
                    PopupMenuItem::new(hide_label.clone()).on_click(move |_, _, cx| {
                        let title = hide_title.clone();
                        let _ = w3.update(cx, |this, cx| {
                            this.newsfeed_hide_channel(
                                chat_id.0,
                                title,
                                message_id.0,
                                recommendation,
                                cx,
                            );
                        });
                    }),
                )
                .item(
                    PopupMenuItem::new(tr(keys::Q_NEWSFEED_OPEN_MESSAGE)).on_click(
                        move |_, window, cx| {
                            let _ = w4.update(cx, |this, cx| {
                                this.newsfeed_open_message(
                                    chat_id,
                                    message_id,
                                    recommendation,
                                    window,
                                    cx,
                                );
                            });
                        },
                    ),
                )
                .item(
                    PopupMenuItem::new(tr(keys::CONTEXT_COPY_LINK)).on_click(move |_, _, cx| {
                        let _ = w5.update(cx, |this, cx| {
                            this.newsfeed_copy_link(chat_id, message_id, recommendation, cx);
                        });
                    }),
                )
                .item(PopupMenuItem::new(tr(keys::BACKGROUND_SHARE)).on_click(
                    move |_, window, cx| {
                        let _ = w6.update(cx, |this, cx| {
                            this.newsfeed_share_message(
                                chat_id,
                                message_id,
                                recommendation,
                                window,
                                cx,
                            );
                        });
                    },
                ))
            })
    }

    /// Inline Undo card matching tdesktop's `NewsHiddenCard`.
    fn render_hidden_channel_card(
        &self,
        entry: &HiddenChannelEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let chat_id = entry.chat_id;
        let notice = tr_with(
            keys::Q_NEWSFEED_HIDDEN_CHANNEL_NOTICE,
            &[("channel", &entry.title)],
        );
        div()
            .id(("newsfeed-hidden-card", chat_id as u64))
            .test_support()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(theme.muted)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        Icon::new(IconName::EyeOff)
                            .size(px(16.))
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(super::super::bidi_line::one_line_plain(notice)),
                    ),
            )
            .child(
                Button::new(format!("newsfeed-undo-hide-{chat_id}"))
                    .label(tr(keys::TRANSLATE_UNDO))
                    .small()
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.newsfeed_undo_hide_channel(chat_id, cx);
                    })),
            )
            .into_any_element()
    }
}
