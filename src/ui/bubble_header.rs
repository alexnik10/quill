//! Bubble headers: the reply strip, the "Forwarded from" line and
//! "via @bot" (tdesktop `HistoryMessageReply`, `HistoryMessageForwarded`,
//! `history/history_item_components.cpp`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::pressable::PressableDiv;
use super::synthetic::BubbleLook;
use super::*;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::MessageId;
use quill::lang::{keys, tr, tr_with};
use quill::state::{ForwardHeader, ForwardLink, ReplyHeader, ReplyTargetView};
use quill::telegram::envelope::MessageSender;
use std::path::PathBuf;

/// Side of the media thumbnail in a reply strip (tdesktop
/// `st::historyReplyPreview`).
/// Telegram Desktop `historyReplyPreview`.
const REPLY_THUMB: f32 = quill::bubble_layout::REPLY_PREVIEW as f32;

/// What a reply strip stands on, which decides its fill and its ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReplyGround {
    /// In your own bubble, on its accent fill.
    OutgoingBubble,
    /// In any other bubble.
    Bubble,
    /// No bubble under it (a sticker, a round video, big emoji, dice, or
    /// bubbles switched off): the strip lies on the chat's background.
    Wallpaper,
}

impl ReplyGround {
    /// The ground of a row drawn with `look`; `plain` is what draws no bubble.
    pub(super) fn of(look: &BubbleLook, outgoing: bool) -> Self {
        match (look.plain, outgoing) {
            (true, _) => Self::Wallpaper,
            (false, true) => Self::OutgoingBubble,
            (false, false) => Self::Bubble,
        }
    }

    /// The strip's fill: a tint of the sender's `color` over a bubble, and on
    /// a wallpaper, which a tint would be lost on, a service pill that `body`
    /// text is read on.
    pub(super) fn fill(self, color: Hsla, body: Hsla, background: Hsla, secondary: Hsla) -> Hsla {
        match self {
            Self::OutgoingBubble | Self::Bubble => color.opacity(0.1),
            Self::Wallpaper => super::style_look::reply_pill(background, secondary, body),
        }
    }
}

/// The strip above a reply's text: the replied-to sender's name in their
/// color, a media thumbnail, and the quote or a one-line preview. A click
/// jumps to the original.
pub(super) fn reply_header_strip(
    row_id: MessageId,
    header: ReplyHeader,
    thumb: Option<PathBuf>,
    // The still of the custom emoji repeated behind the strip, if the
    // replied sender has one and it is downloaded.
    pattern: Option<PathBuf>,
    ground: ReplyGround,
    sizes: &quill::style::ReplySizes,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let on_fill = ground == ReplyGround::OutgoingBubble;
    let color = if on_fill {
        text_on_fill().into()
    } else {
        header
            .accent
            .map(super::chat_theme::peer_name_color)
            .unwrap_or_else(|| accent().into())
    };
    let (body, muted): (Hsla, Hsla) = if on_fill {
        (
            text_on_fill().into(),
            Hsla::from(text_on_fill()).opacity(0.75),
        )
    } else {
        (text_primary().into(), text_muted().into())
    };
    let name = header.name_line();
    let story = header.story;
    let (target_chat, target_id) = (header.target_chat, header.target_id);
    let rgb = color.to_rgb();
    let pattern = pattern.map(|path| {
        let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
        (path, [channel(rgb.r), channel(rgb.g), channel(rgb.b)])
    });
    let external = header.external_chat.is_some();
    let clickable = header.clickable;
    let state = header.state;
    let text = super::search_ui::one_line_preview(&header.text);
    // A quote keeps the formatting of the part it was cut from.
    let quote_line = (header.is_quote && !header.entities.is_empty()).then(|| {
        super::chatlist_style::chat_list_preview_line_layered(
            None,
            &header.text,
            &header.entities,
            &std::collections::HashMap::new(),
            &std::collections::HashMap::new(),
            None,
            // A quote is a step smaller, 12 for 14.
            (super::chatlist_style::QUOTE_TEXT * sizes.text / 14., None),
            accent().into(),
            body,
        )
    });
    let aria = match &name {
        Some(name) => tr_with(
            keys::Q_MISC_REPLY_TO,
            &[("name", &name.to_string()), ("text", &text.to_string())],
        ),
        None => tr_with(keys::Q_MISC_REPLY_2, &[("text", &text.to_string())]),
    };
    div()
        .id(("reply-quote", row_id.0 as u64))
        .test_support()
        .role(if clickable { Role::Button } else { Role::Group })
        .aria_label(aria)
        .mt_1()
        .mb_1()
        .pt(px(sizes.padding.top))
        .pr(px(sizes.padding.right))
        .pb(px(sizes.padding.bottom))
        .pl(px((sizes.padding.left - sizes.line).max(0.)))
        .gap_2()
        .flex()
        .items_center()
        .relative()
        .overflow_hidden()
        .rounded(super::chrome::list_parts::corner(sizes.corner, cx.theme()))
        .border_l(px(sizes.line))
        .border_color(color)
        .bg(ground.fill(color, body, cx.theme().background, cx.theme().secondary))
        .debug_selector(move || format!("reply-strip-{ground:?}-{}", row_id.0))
        .when_some(pattern, |this, (path, rgb)| {
            this.child(super::reply_pattern::layer(path, rgb, header.is_quote))
        })
        .when(clickable, |this| {
            this.tab_index(0)
                .cursor_pointer()
                .pressable(cx.theme())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(story) = story {
                        this.open_story_viewer(
                            target_chat,
                            story,
                            quill::story_viewer::StoryOpenScope::Single,
                            cx,
                        );
                    } else if external {
                        this.select_search_message(target_chat, target_id, window, cx);
                    } else {
                        this.jump_to_replied_message(target_id, cx);
                    }
                }))
        })
        .when_some(thumb, |this, path| {
            this.child(
                img(super::image_budget::sized_media(
                    &path,
                    (px(REPLY_THUMB), px(REPLY_THUMB)),
                    None,
                    super::image_budget::Fit::Cover,
                ))
                .w(px(REPLY_THUMB))
                .h(px(REPLY_THUMB))
                .rounded_sm()
                .object_fit(ObjectFit::Cover)
                .flex_shrink_0(),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .when_some(name, |this, name| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(sizes.text))
                                    .font_semibold()
                                    .text_color(color)
                                    .child(super::bidi_line::name_line(name)),
                            )
                            .when(header.is_quote, |this| {
                                this.child(
                                    Icon::new(gpui_kit::assets::IconName::Quote)
                                        .size(px(12.))
                                        .text_color(color)
                                        .flex_none(),
                                )
                            }),
                    )
                })
                .child(
                    div()
                        .text_size(px(sizes.text))
                        .truncate()
                        .text_color(if state == ReplyTargetView::Ready {
                            body
                        } else {
                            muted
                        })
                        .when(state != ReplyTargetView::Ready, |this| this.italic())
                        .child(quote_line.unwrap_or_else(|| {
                            super::emoji_sprites::one_line(&text, px(sizes.text)).unwrap_or_else(
                                || super::bidi_line::one_line_plain(text).into_any_element(),
                            )
                        })),
                ),
        )
        .into_any_element()
}

/// The "Forwarded from <name>" line (tdesktop `lng_forwarded`): the name is
/// bold and colored, and leads to the origin's profile, chat or post.
pub(super) fn forward_header_line(
    row_id: MessageId,
    header: ForwardHeader,
    via_bot: Option<String>,
    original_date: Option<String>,
    on_fill: bool,
    look: &quill::style::ForwardLook,
    // The small picture before the name, where the style has one.
    photo: Option<AnyElement>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let accented = look.color == quill::style::ForwardColor::Accent;
    let color: Hsla = if on_fill {
        text_on_fill().into()
    } else if accented {
        accent().into()
    } else {
        header
            .accent
            .map(super::chat_theme::peer_name_color)
            .unwrap_or_else(|| accent().into())
    };
    let muted: Hsla = if accented {
        color
    } else if on_fill {
        Hsla::from(text_on_fill()).opacity(0.75)
    } else {
        text_muted().into()
    };
    let link = header.link;
    let known = !header.name.is_empty();
    let name = if known {
        header.display_name()
    } else {
        tr(keys::Q_MISC_FORWARDED_MESSAGE).to_string()
    };
    let tooltip = match (header.tooltip(), original_date) {
        (Some(note), Some(date)) => Some(format!("{note}\n{date}")),
        (Some(note), None) => Some(note.to_string()),
        (None, Some(date)) => Some(date),
        (None, None) => None,
    };
    let clickable = matches!(
        link,
        ForwardLink::User(_) | ForwardLink::Chat { .. } | ForwardLink::Imported
    );
    let imported_note = header.tooltip().map(str::to_string);
    let name_el = div()
        .id(("forward-name", row_id.0 as u64))
        .font_semibold()
        .text_color(color)
        .child(name.clone())
        .when_some(tooltip, |this, text| {
            this.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        })
        .when(clickable, |this| {
            let aria = if known {
                tr_with(keys::Q_MISC_FORWARDED_FROM, &[("name", &name)])
            } else {
                tr(keys::Q_MISC_FORWARDED_MESSAGE).to_string()
            };
            this.rounded_sm()
                .role(Role::Button)
                .aria_label(aria)
                .tab_index(0)
                .cursor_pointer()
                .focus_ring_visible(cx.theme())
                .on_click(cx.listener(move |this, _, window, cx| match link {
                    ForwardLink::User(user_id) => {
                        this.open_avatar_profile(
                            MessageSender::User { user_id: user_id.0 },
                            window,
                            cx,
                        );
                    }
                    ForwardLink::Chat {
                        chat_id,
                        message_id: Some(message_id),
                    } => this.select_search_message(chat_id, message_id, window, cx),
                    ForwardLink::Chat {
                        chat_id,
                        message_id: None,
                    } => this.select_search_chat(chat_id, window, cx),
                    ForwardLink::Imported => {
                        this.set_note(StatusNote::info(imported_note.clone().unwrap_or_default()));
                        cx.notify();
                    }
                    ForwardLink::Hidden | ForwardLink::None => {}
                }))
        });
    let label = known.then(|| tr(keys::Q_MISC_FORWARDED_FROM_2).to_string());
    let via = via_bot.map(|bot| tr_with(keys::INLINE_BOT_VIA, &[("inline_bot", bot.as_str())]));
    // The label, the name and "via @bot" are separate boxes (the name is a
    // button), so the row itself takes the line's reading direction: the
    // label's language decides, as the name is isolated (UAX #9 P2).
    let rtl = forward_line_is_rtl(label.as_deref(), &name, via.as_deref());
    div()
        .id(("forward-from", row_id.0 as u64))
        .mt_1()
        .mb_1()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x_1()
        .map(|line| match look.text {
            Some(size) => line.text_size(px(size)),
            None => line.text_sm(),
        })
        .when(rtl, |this| this.flex_row_reverse())
        .when_some(label, |this, label| {
            this.child(div().text_color(muted).child(label))
        })
        .when_some(photo, |this, photo| this.child(photo))
        .child(name_el)
        .when_some(via, |this, via| {
            this.child(div().text_color(muted).child(via))
        })
        .into_any_element()
}

/// Whether the forward line reads right to left: the direction of the whole
/// sentence with the name isolated, so a Hebrew name in an English line keeps
/// the line left to right and an English name in a Hebrew one keeps it right
/// to left.
fn forward_line_is_rtl(label: Option<&str>, name: &str, via: Option<&str>) -> bool {
    // With no label the name is the whole sentence ("Forwarded message").
    let name = match label {
        Some(_) => format!("\u{2068}{name}\u{2069}"),
        None => name.to_string(),
    };
    let line = [label.unwrap_or_default(), &name, via.unwrap_or_default()].join(" ");
    quill::text::is_rtl_text(&line)
}

/// "via @bot" on a message that is not a forward.
pub(super) fn via_bot_line(row_id: MessageId, bot: String, on_fill: bool) -> AnyElement {
    div()
        .id(("via-bot", row_id.0 as u64))
        .mt_1()
        .text_xs()
        .text_color(if on_fill {
            Hsla::from(text_on_fill()).opacity(0.75)
        } else {
            text_muted().into()
        })
        .child(tr_with(
            keys::INLINE_BOT_VIA,
            &[("inline_bot", bot.as_str())],
        ))
        .into_any_element()
}

impl QuillApp {
    /// Local image for a reply strip's thumbnail candidates.
    /// Local still of the custom emoji behind a reply strip.
    pub(super) fn reply_pattern_path(
        header: &ReplyHeader,
        session: Option<&quill::state::Session>,
        files: &quill::state::FileMap,
        media_roots: &[PathBuf],
    ) -> Option<PathBuf> {
        let id = header.background_emoji?;
        let file = session?
            .stickers
            .emoji
            .custom_emoji_stickers
            .lookup(id)?
            .display_file_id()?;
        files
            .get(&file.0)
            .and_then(|file| file.usable_path())
            .and_then(|path| quill::local_path::sandboxed_display_path(path, media_roots))
    }

    pub(super) fn reply_thumb_path(
        header: &ReplyHeader,
        files: &quill::state::FileMap,
        media_roots: &[PathBuf],
    ) -> Option<PathBuf> {
        header.thumb.iter().find_map(|id| {
            files
                .get(&id.0)
                .and_then(|file| file.usable_path())
                .and_then(|path| quill::local_path::sandboxed_display_path(path, media_roots))
        })
    }
}

#[cfg(test)]
mod forward_line_tests {
    use super::forward_line_is_rtl;

    #[test]
    fn the_label_decides_and_the_name_does_not() {
        assert!(!forward_line_is_rtl(Some("Forwarded from"), "עידן", None));
        assert!(forward_line_is_rtl(
            Some("הועבר מאת"),
            "Idan",
            Some("via @bot")
        ));
        assert!(forward_line_is_rtl(None, "הודעה שהועברה", None));
        assert!(!forward_line_is_rtl(None, "Forwarded message", None));
    }
}

#[cfg(test)]
mod reply_ground_tests {
    use super::ReplyGround;
    use crate::ui::synthetic::BubbleLook;
    use gpui_kit::{Hsla, rgb};

    #[test]
    fn a_strip_in_a_bubble_keeps_its_tint() {
        let color = Hsla::from(rgb(0x0969da));
        for ground in [ReplyGround::Bubble, ReplyGround::OutgoingBubble] {
            assert_eq!(ground.fill(color, color, color, color), color.opacity(0.1));
        }
    }

    #[test]
    fn only_a_row_without_a_bubble_is_on_the_wallpaper() {
        let drawn = BubbleLook::demo();
        let plain = BubbleLook {
            plain: true,
            ..BubbleLook::demo()
        };
        assert_eq!(ReplyGround::of(&drawn, false), ReplyGround::Bubble);
        assert_eq!(ReplyGround::of(&drawn, true), ReplyGround::OutgoingBubble);
        for outgoing in [false, true] {
            assert_eq!(ReplyGround::of(&plain, outgoing), ReplyGround::Wallpaper);
        }
    }
}
