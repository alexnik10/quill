//! The chat-list column under a glass header: with Glass effects on, the
//! header, folder tabs and search field are one frosted bar
//! (`GlassRole::Bar`) fixed above the column's body (the chat rows, the
//! search results, contacts or calls). The body starts below the bar and
//! never scrolls under it, and every sidebar tab gets the same bar. With
//! the switch off this module draws nothing and the column is built as
//! before.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::glass::GlassRole;

/// How far the bar's glass reaches past the column's top and sides: past
/// the rim of the Bar recipe, so the column's clip hides it.
const BAR_REACH: f32 = 24.0;

impl QuillApp {
    /// The bar's look while the look is glass. Where the list is a glass
    /// card (Floating) the card is the glass and the bar draws none of its
    /// own: glass over glass would double it.
    pub(super) fn chat_list_bar_glass(&self, cx: &App) -> Option<LensStyle> {
        self.card_glass(cx)
            .is_none()
            .then(|| crate::ui::glass::lens(GlassRole::Bar, cx))
            .flatten()
    }

    /// The column `header` (built with every header part as before) with
    /// `body` below it: the body as its last child, or, with glass on, the
    /// header turned into a glass bar fixed above the body. `sidebar()` tracks
    /// `focus_sidebar` and the shared key handlers on the outer root wrapping
    /// both parts, so keyboard actions and focus containment cover the bar and
    /// the body alike.
    #[inline(never)]
    pub(super) fn chat_list_header_over(
        &self,
        header: Stateful<Div>,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(lens) = self.chat_list_bar_glass(cx) else {
            return header.child(body);
        };
        let m = self.shape();
        // The glass reaches past the column's top and sides, where the
        // column clips it: only its lower edge shows, the line between the
        // bar and the body.
        let reach = px(BAR_REACH);
        let backing = div()
            .absolute()
            .top(-reach)
            .left(-reach)
            .right(-reach)
            .bottom_0()
            .backdrop_glass(Some(lens));
        let bar = div()
            .debug_selector(|| "chat-list-glass-bar".into())
            .relative()
            .flex_none()
            .w_full()
            .child(backing)
            .child(
                header
                    .relative()
                    .w_full()
                    .h_auto()
                    .px_0()
                    .pb(px(m.sidebar_gap))
                    .border_r_0()
                    .bg(gpui_kit::transparent_black()),
            );
        let chrome = self.chrome();
        div()
            .id("sidebar-glass")
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .w(self.list_width())
            .flex_none()
            .h_full()
            .px(px(m.sidebar_side_padding))
            .pb(px(m.sidebar_bottom_padding))
            .map(|this| {
                crate::ui::chrome::frames::list_frame(
                    this,
                    &chrome,
                    cx.theme(),
                    self.card_glass(cx).as_ref(),
                )
            })
            .when(self.folder_rail_active(), |this| {
                crate::ui::chrome::frames::joined_to_rail(this, &chrome)
            })
            .child(bar)
            .child(
                // The gap the solid column keeps between header and body.
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .pt(px(m.sidebar_gap))
                    .child(body),
            )
    }
}
