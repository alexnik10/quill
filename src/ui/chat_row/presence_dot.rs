//! The green dot of someone who is online, on their picture.
#![deny(clippy::indexing_slicing)]

use super::*;

/// An avatar with a green "online" dot at its bottom-right, ringed in the
/// sidebar color (chat list and contacts).
pub(in crate::ui) fn with_presence_dot(
    avatar: impl IntoElement,
    online: bool,
    dot: f32,
    cx: &App,
) -> impl IntoElement {
    with_presence_dot_scaled(
        avatar,
        if online { 1. } else { 0. },
        dot,
        cx.theme().sidebar,
        cx,
    )
}

/// [`with_presence_dot`] with the dot at `scale` (0 hidden, 1 full): the
/// 150 ms grow / shrink Telegram Desktop plays when a user goes online or
/// offline. The dot scales about its centre inside a fixed box, so the
/// avatar's layout never moves.
pub(in crate::ui) fn with_presence_dot_scaled(
    avatar: impl IntoElement,
    scale: f32,
    dot: f32,
    // The ring between dot and photo: the row's fill.
    ring: Hsla,
    cx: &App,
) -> impl IntoElement {
    const RING: f32 = 2.;
    div()
        .relative()
        .flex_none()
        .child(avatar)
        .when(scale > 0., |this| {
            this.child(
                div()
                    .absolute()
                    .right(px(0.))
                    .bottom(px(1.))
                    .size(px(dot))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(dot * scale))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(ring)
                            .child(
                                div()
                                    .size(px((dot - 2. * RING) * scale))
                                    .rounded_full()
                                    .bg(cx.theme().success),
                            ),
                    ),
            )
        })
}
