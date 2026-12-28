//! The time in a message's corner, with what stands beside it.
#![deny(clippy::indexing_slicing)]

use super::bubble_ink::MetaInk;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::state::{OutboxReceiptView, message_time_hhmm};

/// The delivery mark after the time, and the gap between them.
pub(super) const TIME_MARK: f32 = 14.;
pub(super) const TIME_MARK_GAP: f32 = 3.;
/// The pin and the eye before the time, and the gap between the parts.
pub(super) const META_ICON: f32 = 12.;
pub(super) const META_GAP: f32 = 8.;
/// The widest a signature before the time is drawn.
pub(super) const SIGNATURE_MAX: f32 = 200.;

/// kit Phase 4: in-bubble footer — `HH:MM` plus the outgoing delivery
/// state as Telegram Desktop draws it: a clock while sending, one check
/// when sent, the joined double check when read. Incoming rows show just
/// the time. `None` when the message carries no date (nothing to stamp) —
/// the footer hides instead of inventing a time.
pub(in crate::ui) fn message_footer(
    date: i32,
    delivery: DeliveryView,
    size: f32,
    drag: Option<quill::forward_drag::ForwardDrag>,
    ink: MetaInk,
) -> Option<AnyElement> {
    use gpui_kit::assets::IconName;
    let time = message_time_hhmm(date)?;
    let mark = match delivery {
        DeliveryView::Sending => Some(IconName::Clock),
        DeliveryView::Read => Some(IconName::CheckCheck),
        DeliveryView::Sent => Some(IconName::Check),
        DeliveryView::Incoming => None,
    };
    let status = match delivery {
        DeliveryView::Sending => "sending",
        DeliveryView::Read => "read",
        DeliveryView::Sent => "sent",
        DeliveryView::Incoming => "",
    };
    let outgoing = delivery.is_outgoing();
    let accessible = format!("{time} {status}");
    let footer = div()
        .id("message-time")
        .debug_selector(|| "message-footer-time".into())
        .role(Role::Label)
        .aria_label(accessible)
        .flex()
        .items_center()
        .gap(px(TIME_MARK_GAP))
        .text_size(px(size))
        .opacity(ink.alpha(outgoing))
        .when_some(ink.time, |this, color| this.text_color(color))
        .child(time)
        .when_some(mark, |this, icon| {
            this.child(
                Icon::new(icon)
                    .size(px(TIME_MARK))
                    .flex_none()
                    .when_some(ink.checks, |this, color| this.text_color(color)),
            )
        });
    // Pressing the time and moving picks the message up for a chat row.
    Some(crate::ui::forward_drag_source::draggable(footer, drag).into_any_element())
}

/// Where an outgoing message stands as the footer draws it (a view derived
/// from the message each time, never stored): one value for
/// what was a `pending` flag beside the server's receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum DeliveryView {
    /// Incoming, or an outgoing message with no receipt yet.
    Incoming,
    /// Not yet accepted by the server.
    Sending,
    /// Reached the server.
    Sent,
    /// The peer has read it.
    Read,
}

impl DeliveryView {
    /// A message still pending is sending whatever its receipt says.
    pub(in crate::ui) fn of(pending: bool, receipt: OutboxReceiptView) -> Self {
        if pending {
            return Self::Sending;
        }
        match receipt {
            OutboxReceiptView::Read => Self::Read,
            OutboxReceiptView::Sent => Self::Sent,
            OutboxReceiptView::None => Self::Incoming,
        }
    }

    pub(in crate::ui) fn is_outgoing(self) -> bool {
        self != Self::Incoming
    }
}

/// What the in-bubble footer shows besides the time and the receipt.
#[derive(Clone)]
pub(in crate::ui) struct FooterMeta {
    /// Size of its text.
    pub(in crate::ui) size: f32,
    pub(in crate::ui) date: i32,
    pub(in crate::ui) delivery: DeliveryView,
    pub(in crate::ui) views: Option<i32>,
    pub(in crate::ui) signature: Option<String>,
    /// "edited" before the time (`lng_edited`).
    pub(in crate::ui) edited: bool,
    /// The pin glyph of a pinned message.
    pub(in crate::ui) pinned: bool,
    /// "imported" before the time (`lng_imported`).
    pub(in crate::ui) imported: bool,
    /// Hover text with the full sent / edited / original dates.
    pub(in crate::ui) tooltip: Option<String>,
    /// The badge of a message sent with an effect, at the left end.
    pub(in crate::ui) effect: Option<crate::ui::message_effect_badge::FooterEffect>,
    /// What pressing the time and moving carries to a chat row.
    pub(in crate::ui) forward_drag: Option<quill::forward_drag::ForwardDrag>,
    /// The style's colors for it in this bubble.
    pub(in crate::ui) ink: MetaInk,
}

/// The time footer of a message: author signature, pin, view count (eye
/// icon), "edited" / "imported" and the time/receipt, on one row.
pub(in crate::ui) fn message_footer_meta(meta: &FooterMeta) -> Option<AnyElement> {
    let time = message_footer(
        meta.date,
        meta.delivery,
        meta.size,
        meta.forward_drag.clone(),
        meta.ink,
    );
    if meta.plain() {
        return time;
    }
    let tooltip = meta.tooltip.clone();
    let alpha = meta.ink.alpha(meta.delivery.is_outgoing());
    let label = meta.label();
    Some(
        div()
            .id("message-footer")
            .flex()
            .items_center()
            .gap(px(META_GAP))
            .text_size(px(meta.size))
            .when_some(meta.ink.time, |this, color| this.text_color(color))
            .when_some(tooltip, |this, text| {
                this.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                })
            })
            .children(
                meta.effect
                    .as_ref()
                    .map(crate::ui::message_effect_badge::badge),
            )
            .when_some(meta.signature.clone(), |this, signature| {
                this.child(
                    div()
                        .opacity(alpha)
                        .max_w(px(SIGNATURE_MAX))
                        .truncate()
                        .child(signature),
                )
            })
            .when(meta.pinned, |this| {
                this.child(
                    div()
                        .id("message-pinned")
                        .role(Role::Label)
                        .aria_label(tr(keys::PINNED_MESSAGE))
                        .opacity(alpha)
                        .child(Icon::new(gpui_kit::assets::IconName::Pin).size(px(META_ICON))),
                )
            })
            .when_some(meta.views, |this, views| {
                this.child(
                    div()
                        .id("message-views")
                        .role(Role::Label)
                        .aria_label(format!(
                            "{} views",
                            crate::ui::statistics::format_view_count(views)
                        ))
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .opacity(alpha)
                        .child(Icon::new(gpui_kit::assets::IconName::Eye).size(px(META_ICON)))
                        .child(crate::ui::statistics::format_view_count(views)),
                )
            })
            .when_some(label, |this, label| {
                this.child(div().opacity(alpha).child(label))
            })
            .children(time)
            .into_any_element(),
    )
}

impl MetaInk {
    /// A color of the style's own is as strong as it is.
    fn alpha(self, outgoing: bool) -> f32 {
        match self.time {
            Some(_) => 1.,
            None => footer_alpha(outgoing),
        }
    }
}

/// Opacity of the in-bubble time row (time, receipt ticks, views, edited).
/// Incoming bubbles keep it quiet (0.7); on an outgoing bubble the text is
/// light on the accent fill and anything below full opacity falls under
/// WCAG AA (3.3:1 light, 3.1:1 dark at 0.7; the dark accent only reaches
/// 4.6:1 with full white).
fn footer_alpha(outgoing: bool) -> f32 {
    if outgoing { 1.0 } else { 0.7 }
}

#[cfg(test)]
mod footer_alpha_tests {
    /// Outgoing meta is full opacity (AA on the accent fill); incoming
    /// stays quiet.
    #[test]
    fn outgoing_meta_is_opaque() {
        assert_eq!(super::footer_alpha(true), 1.0);
        assert!(super::footer_alpha(false) < 1.0);
    }
}
