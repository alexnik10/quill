//! Methods moved out of `chat_row.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::status_emoji::{StatusGlyph, status_element};
use quill::lang::{keys, tr};
use quill::style::{RowText, Shape};

/// The active-video-chat badge on a group or channel avatar, bottom-right
/// and ringed in the row's fill like the online dot (tdesktop paints a
/// speaking indicator there, `dialogs_row.cpp` `paintCornerBadge`).
pub(in crate::ui) fn with_call_badge(
    avatar: AnyElement,
    active: bool,
    m: &Shape,
    // The ring between mark and photo: the row's fill.
    ring: Hsla,
    cx: &App,
) -> AnyElement {
    if !active {
        return avatar;
    }
    let badge = m.call_mark();
    let inner = m.chat_row_call_size;
    div()
        .relative()
        .flex_none()
        .child(avatar)
        .child(
            div()
                .absolute()
                .right(px(-1.))
                .bottom(px(-1.))
                .size(px(badge))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(ring)
                .child(
                    div()
                        .size(px(inner))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(cx.theme().success)
                        .child(
                            Icon::new(IconName::Mic)
                                .size(px(inner - 3.))
                                .text_color(gpui_kit::white()),
                        ),
                ),
        )
        .into_any_element()
}

/// Small inline icon in a chat row (lock, muted bell, pin, receipts).
pub(in crate::ui) fn row_glyph(name: IconName, color: Hsla) -> impl IntoElement {
    Icon::new(name).size(px(14.)).flex_none().text_color(color)
}

/// Trailing title-line stamp: `(status mark for an outgoing last
/// message, local time/day label)`, or `None` for an empty chat.
pub(super) fn row_stamp(chat: &ChatSummary) -> Option<(RowStatusIcon, String)> {
    let stamp = quill::local_time::list_stamp(chat.last_message()?.date)?;
    Some((chat.row_status(), stamp))
}

/// The mark beside the date: a clock while sending, a red "!" when the
/// send failed, one check when delivered, two when read.
pub(super) fn row_status_mark(status: RowStatusIcon, ink: BadgeInk, cx: &App) -> AnyElement {
    let on_fill = ink.on_fill();
    let check = on_fill.unwrap_or(accent().into());
    let (alarm, bang) = match ink {
        BadgeInk::Own => (cx.theme().danger, text_on_fill().into()),
        BadgeInk::OnFill { fill, text } => (text, fill),
    };
    match status {
        RowStatusIcon::None => div().into_any_element(),
        RowStatusIcon::Sending => {
            let tone = on_fill.unwrap_or(cx.theme().muted_foreground);
            row_glyph(IconName::Clock, tone).into_any_element()
        }
        RowStatusIcon::Failed => div()
            .id("row-send-failed")
            .flex_none()
            .size(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(alarm)
            .text_color(bang)
            .text_size(px(10.))
            .line_height(px(14.))
            .font_bold()
            .child("!")
            .into_any_element(),
        RowStatusIcon::Sent => row_glyph(IconName::Check, check).into_any_element(),
        RowStatusIcon::Read => row_glyph(IconName::CheckCheck, check).into_any_element(),
    }
}

/// The red "Draft:" lead of a draft preview, with Telegram Desktop's
/// reply mark before it when the draft replies to a message
/// (`dialogsDraftFg`).
pub(in crate::ui) fn draft_prefix(
    reply: bool,
    bare: bool,
    text: RowText,
    on_fill: Option<Hsla>,
) -> impl IntoElement {
    let tone = on_fill.unwrap_or(danger().into());
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_0p5()
        .row_text(text)
        .text_color(tone)
        .when(reply, |this| {
            this.child(
                Icon::new(IconName::Reply)
                    .size(px(12.))
                    .flex_none()
                    .text_color(tone),
            )
        })
        .child(if bare {
            tr(keys::Q_CHATLIST_DRAFT_2)
        } else {
            tr(keys::Q_CHATLIST_DRAFT_3)
        })
}

/// The mark after a row title: verified check, Premium star or status
/// emoji, or a bordered SCAM / FAKE label (`Ui::PeerBadge`).
pub(in crate::ui) fn title_badge_element(
    badge: TitleBadge,
    emoji: Option<StatusGlyph>,
    // The one colour on a solid row; the mark's own elsewhere.
    on_fill: Option<Hsla>,
    // Size of the emoji (`chat_row.name.emoji.size` in the chat list).
    emoji_size: f32,
    cx: &App,
) -> AnyElement {
    if let Some(label) = badge.label() {
        let tone = on_fill.unwrap_or(cx.theme().danger);
        // `dialogsScamFont` 9px semibold, 2px padding, 2px radius.
        return div()
            .flex_none()
            .px(px(2.))
            .rounded(px(2.))
            .border_1()
            .border_color(tone)
            .text_color(tone)
            .text_size(px(9.))
            .line_height(px(11.))
            .font_semibold()
            .child(label)
            .into_any_element();
    }
    match (badge, emoji) {
        (TitleBadge::Verified, _) => Icon::new(IconName::BadgeCheck)
            .size(px(14.))
            .flex_none()
            .text_color(on_fill.unwrap_or(accent_strong().into()))
            .into_any_element(),
        (TitleBadge::EmojiStatus(_), Some(emoji)) => status_element(emoji, emoji_size),
        // A status that has not downloaded yet shows the star.
        (TitleBadge::EmojiStatus(_) | TitleBadge::PremiumStar, _) => div()
            .flex_none()
            .text_size(px(13.))
            .line_height(px(14.))
            .text_color(on_fill.unwrap_or(accent_strong().into()))
            .child("\u{2605}")
            .into_any_element(),
        (TitleBadge::Scam | TitleBadge::Fake, _) => div().into_any_element(),
    }
}

/// Unread counter at the row's trailing edge: accent for active chats,
/// neutral for muted ones; a bare dot for marked-as-unread.
pub(super) fn unread_pill(
    id: ElementId,
    count: i32,
    dot: bool,
    muted: bool,
    ink: BadgeInk,
    // 0..1 scale-in progress (1 = settled); see `quill::row_fx`.
    scale: f32,
    m: &Shape,
    cx: &App,
) -> AnyElement {
    let (bg, fg) = match (ink, muted) {
        (BadgeInk::Own, true) => (
            cx.theme().muted_foreground.opacity(0.55),
            Hsla::from(text_on_fill()),
        ),
        (BadgeInk::Own, false) => (Hsla::from(accent_strong()), Hsla::from(text_on_fill())),
        (BadgeInk::OnFill { fill, text }, true) => (text.opacity(0.7), fill),
        (BadgeInk::OnFill { fill, text }, false) => (text, fill),
    };
    let label = if count > 999 {
        format!("{}K", count / 1000)
    } else {
        count.to_string()
    };
    // Appearing badges grow from 60% and fade in; a settled one is the
    // plain pill, with no extra styling.
    let animating = scale < 1.;
    let k = 0.6 + 0.4 * scale;
    div()
        .id(id)
        .test_support()
        .flex_none()
        .h(px(m.chat_row_counter_height))
        .min_w(px(m.chat_row_counter_height))
        .when(dot, |this| {
            let edge = px(m.unread_dot());
            this.w(edge).h(edge).min_w(edge)
        })
        .when(animating, |this| {
            let full = match dot {
                true => m.unread_dot(),
                false => m.chat_row_counter_height,
            };
            let edge = full * k;
            this.h(px(edge))
                .min_w(px(edge))
                .when(dot, |this| this.w(px(edge)))
                .opacity(scale)
        })
        .px(px(if dot {
            0.
        } else {
            m.chat_row_counter_side_padding
        }))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .text_color(fg)
        .row_text(m.counter_text())
        .when(!dot, |this| this.child(label))
        .into_any_element()
}

/// Phase 5.1: forum indicator for forum supergroups in the chat list.
pub(super) fn forum_badge(
    chat_id: ChatId,
    text: RowText,
    on_fill: Option<Hsla>,
    cx: &App,
) -> impl IntoElement {
    div()
        .id(("forum-badge", chat_id.0 as u64))
        .flex_none()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(on_fill.unwrap_or(cx.theme().border))
        .text_color(on_fill.unwrap_or(cx.theme().muted_foreground))
        .text_size(px(text.size))
        .child(tr(keys::Q_CHATLIST_TOPICS))
}

/// kit Phase 4: the unread indicator is a kit `Badge` overlaying the given
/// anchor (the chat avatar in chat rows, the topic name in topic rows) —
/// the kit's designed badge pattern. A count pill for `count > 0`
/// (capped at `99+` like the old pill), a dot for marked-as-unread.
pub(in crate::ui) fn unread_badge(anchor: AnyElement, count: i32, dot: bool) -> AnyElement {
    let badge = if dot {
        Badge::new().dot()
    } else {
        Badge::new().count(count.max(0) as usize).max(99)
    };
    badge
        .color(accent_strong())
        .child(anchor)
        .into_any_element()
}

/// Slice CL3 / kit Phase 4: the @ mention badge (TGX `TGChat.mentionCounter`
/// — shown when `unread_mention_count > 0`) as a kit `Badge` (Icon variant)
/// of its own size.
pub(super) fn mention_badge(ink: BadgeInk, size: f32) -> impl IntoElement {
    // Telegram Desktop: a bare "@" in the accent color, no badge.
    div().id("row-mention").test_support().flex_none().child(
        Icon::new(IconName::AtSign)
            .size(px(size))
            .text_color(ink.on_fill().unwrap_or(accent_strong().into())),
    )
}

/// The unread-reaction mark: Telegram Desktop draws a bare filled heart,
/// red, or grey when the chat is muted (`dialogsUnreadReaction`).
pub(super) fn reaction_badge(muted: bool, ink: BadgeInk) -> Div {
    div()
        .text_base()
        .line_height(px(16.))
        .text_color(match (ink.on_fill(), muted) {
            (Some(text), true) => text.opacity(0.7),
            (Some(text), false) => text,
            (None, true) => bg_badge_muted().into(),
            (None, false) => danger_bright().into(),
        })
        .child("\u{2665}")
}

/// [`reaction_badge`] at a size of its own, as the narrow list scales it.
pub(super) fn reaction_mark(muted: bool, ink: BadgeInk, size: f32) -> AnyElement {
    reaction_badge(muted, ink)
        .text_size(px(size))
        .line_height(px(size))
        .into_any_element()
}

/// Slice CL3: the select-mode check circle shown on every row while
/// multi-select is active (TGX select mode shows checkboxes over the
/// rows).
pub(super) fn select_check(chat_id: ChatId, checked: bool, ink: BadgeInk) -> impl IntoElement {
    let (disc, tick): (Hsla, Hsla) = match ink {
        BadgeInk::Own => (accent_strong().into(), text_on_fill().into()),
        BadgeInk::OnFill { fill, text } => (text, fill),
    };
    div()
        .id(("select-check", chat_id.0 as u64))
        .test_support()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(disc)
        .bg(if checked { disc } else { disc.opacity(0.) })
        .text_color(tick)
        .text_xs()
        .font_semibold()
        .w(px(20.))
        .h(px(20.))
        .child(if checked { "✓" } else { "" })
}
