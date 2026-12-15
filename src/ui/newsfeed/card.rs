//! Post & album cards for the Newsfeed, plus the inline Undo card matching
//! tdesktop's `NewsHiddenCard`.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chat_row::chat_avatar;
use super::super::newsfeed_state::HiddenChannelEntry;
use super::events::media_type_of;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::local_path::sandboxed_display_path;
use quill::telegram::envelope::{
    ChannelMemberStatus, MessageContent, NewsfeedRecommendation, ParsedMessage,
};
use std::path::PathBuf;

impl QuillApp {
    /// Renders either a single post card, an album card, or an inline Undo card
    /// if the channel was hidden in this session.
    pub(super) fn render_newsfeed_post_card(
        &self,
        messages: &[ParsedMessage],
        recommendation: Option<NewsfeedRecommendation>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let primary = messages.first()?;
        let chat_id = primary.chat_id;
        if let Some(hidden) = self.newsfeed.hidden_channels.get(&chat_id.0) {
            return Some(self.render_hidden_channel_card(hidden, cx));
        }

        let theme = cx.theme();
        let message_id = primary.id;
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
        let is_toggle_in_flight =
            session.is_some_and(|s| s.newsfeed.hidden_toggle_in_flight(chat_id.0));

        // Header: avatar + channel title + channel News/Chats action + `⋯` menu.
        let open_chat_title = channel_title.clone();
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
            .child(chat_avatar(&open_chat_title, avatar_path.as_deref(), 28.))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(channel_title.clone()),
            );

        let channel_action = match member_status {
            Some(
                ChannelMemberStatus::Member
                | ChannelMemberStatus::Administrator
                | ChannelMemberStatus::Creator
                | ChannelMemberStatus::Restricted,
            ) if is_hidden_from_chats => {
                Button::new(format!("newsfeed-channel-act-{}", message_id.0))
                    .label(tr(keys::Q_NEWSFEED_ADD_TO_CHATS))
                    .xsmall()
                    .outline()
                    .disabled(is_toggle_in_flight)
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
                .disabled(is_toggle_in_flight)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_channel_hidden_from_chats(chat_id, true, cx);
                })),
            _ => Button::new(format!("newsfeed-channel-act-{}", message_id.0))
                .label(tr(keys::Q_NEWSFEED_ADD_TO_NEWS))
                .xsmall()
                .outline()
                .disabled(is_toggle_in_flight)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_channel_hidden_from_chats(chat_id, true, cx);
                })),
        };

        let owner = cx.entity().downgrade();
        let hide_label = tr_with(
            keys::Q_NEWSFEED_HIDE_CHANNEL,
            &[("channel", &channel_title)],
        );
        let hide_title = channel_title.clone();
        let menu_button = Button::new(format!("newsfeed-card-menu-{}", message_id.0))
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
                let hide_title = hide_title.clone();
                menu.item(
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
                )
                .item(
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
            });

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

        // Post / album content.
        let mut content_col = div().flex().flex_col().gap_1p5();
        if messages.len() > 1 {
            content_col = content_col.child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(theme.muted_foreground)
                    .child(tr_with(
                        keys::Q_NEWSFEED_ALBUM_COUNT,
                        &[("count", &messages.len().to_string())],
                    )),
            );
        }

        let preview_text = messages
            .iter()
            .map(|m| m.content.preview())
            .find(|t| !t.is_empty())
            .unwrap_or_default();
        if !preview_text.is_empty() {
            content_col = content_col.child(
                div()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(preview_text),
            );
        }

        // Media badge / open-media trigger when the post carries media.
        if let Some(file_type) = media_type_of(&primary.content) {
            content_col = content_col.child(
                div().flex().items_center().gap_2().child(
                    Button::new(format!("newsfeed-open-media-{}", message_id.0))
                        .label(tr(keys::Q_NEWSFEED_OPEN_MESSAGE))
                        .xsmall()
                        .outline()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.newsfeed_open_media(
                                chat_id,
                                message_id,
                                file_type,
                                recommendation,
                                window,
                                cx,
                            );
                        })),
                ),
            );
        }

        // Web preview / Instant View link when present.
        if let MessageContent::Text(ref text) = primary.content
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

        // Footer: quick Open / Copy Link / Share actions.
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pt_1()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format_newsfeed_time(primary.date)),
            )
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

        Some(
            div()
                .id(("newsfeed-post-card", message_id.0 as u64))
                .test_support()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_lg()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .child(header)
                .child(content_col)
                .child(footer)
                .into_any_element(),
        )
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
                            .text_sm()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(notice),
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

fn format_newsfeed_time(unix_secs: i32) -> String {
    if unix_secs <= 0 {
        return String::new();
    }
    let civil = quill::local_time::civil_local(unix_secs as i64);
    format!("{:02}:{:02}", civil.hour, civil.minute)
}
