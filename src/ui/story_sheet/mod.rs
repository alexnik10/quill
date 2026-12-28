//! The New Story sheet: the story composer's window. The story's media
//! stands large on the leading side, at the 9:16 it is posted at, and the
//! choices that go with it sit beside it: who it is posted as, the caption,
//! who can see it, how long it stays and the switches. Post stays in view
//! at the bottom whatever the sheet holds; only the choices scroll, and
//! only when the window is too short for them.
//!
//! A window too narrow for the two sides stacks them: a small preview with
//! its buttons on top, the choices under it (`SheetShape::Stacked`).
//!
//! The state is the composer's (`quill::story_composer`); this module only
//! draws it. Opening, posting and closing live in `ui/story_composer.rs`.
#![deny(clippy::indexing_slicing)]

mod controls;
#[cfg(feature = "demo-capture")]
mod demo;
mod media;
mod post_as;

use super::app::QuillApp;
use super::dismiss_layer::DismissLayer;
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::Size;
use gpui_kit::TestSupportExt;
use gpui_kit::component::button::*;
use gpui_kit::component::popover_shape::popover_shape;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};

/// The window margin the sheet keeps clear on every side.
const MARGIN: f32 = 24.;
/// The sheet's tallest: more height only adds empty space around the media.
const MAX_HEIGHT: f32 = 820.;
/// The choices column: narrowest at which its rows still read, and widest
/// before they stretch.
const SIDE_MIN: f32 = 340.;
const SIDE_MAX: f32 = 400.;
/// The media's inset in its pane, and the room its buttons take under it.
const MEDIA_INSET: f32 = 16.;
const MEDIA_ACTIONS: f32 = 44.;
/// A preview narrower than this is too small to judge the story by: the
/// sheet stacks instead.
const MEDIA_MIN_WIDTH: f32 = 220.;
/// The stacked sheet's widest.
const STACKED_MAX: f32 = 520.;

/// How the sheet lays out in this window.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SheetShape {
    /// Media pane and choices side by side; `media` is the 9:16 frame.
    Split { media: Size<Pixels>, side: Pixels },
    /// One column: a small preview row over the choices.
    Stacked { width: Pixels },
}

impl SheetShape {
    /// The shape for a window of `viewport`: side by side while a 9:16
    /// preview of a useful size and the narrowest choices column fit.
    fn of(viewport: Size<Pixels>) -> (Self, Pixels) {
        let room_w = f32::from(viewport.width) - MARGIN * 2.;
        let height = (f32::from(viewport.height) - MARGIN * 2.).clamp(0., MAX_HEIGHT);
        let frame_h = (height - MEDIA_INSET * 2. - MEDIA_ACTIONS).max(0.);
        let frame_w = frame_h * 9. / 16.;
        let side = (room_w - frame_w - MEDIA_INSET * 2.).clamp(0., SIDE_MAX);
        if frame_w >= MEDIA_MIN_WIDTH && side >= SIDE_MIN {
            (
                Self::Split {
                    media: size(px(frame_w), px(frame_h)),
                    side: px(side),
                },
                px(height),
            )
        } else {
            (
                Self::Stacked {
                    width: px(room_w.clamp(0., STACKED_MAX)),
                },
                px(height),
            )
        }
    }
}

impl QuillApp {
    /// The New Story sheet over the window (or over the story editor, once
    /// its edit is rendered). A click outside or Escape closes it as Close
    /// does (`close_story_composer`).
    pub(super) fn story_composer_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (shape, height) = SheetShape::of(window.viewport_size());
        let theme = cx.theme();
        let radius = popover_shape(window, cx).map_or(theme.radius_lg, |shape| shape.dialog_radius);
        let (surface, border) = (theme.background, theme.border);
        let side = div()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(self.story_sheet_header(cx))
            .child(
                div()
                    .id("story-sheet-choices")
                    .debug_selector(|| "story-sheet-choices".to_string())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .with_scrollbar()
                    .px_4()
                    .pb_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(matches!(shape, SheetShape::Stacked { .. }), |this| {
                        this.child(self.story_sheet_media_row(cx))
                    })
                    .children(self.story_sheet_choices(cx)),
            )
            .child(self.story_sheet_footer(cx));
        let sheet = div()
            .id("story-composer-panel")
            .test_support()
            .debug_selector(|| "story-composer-panel".to_string())
            .flex()
            .h(height)
            .max_h_full()
            .overflow_hidden()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(surface)
            .shadow_2xl()
            .map(|sheet| match shape {
                SheetShape::Split { media, side: width } => sheet
                    .child(self.story_sheet_media_pane(media, radius, cx))
                    .child(side.w(width).flex_none()),
                SheetShape::Stacked { width } => sheet.w(width).child(side.flex_1()),
            });
        DismissLayer::new(
            "story-composer-overlay",
            cx.listener(|this, _, _, cx| this.close_story_composer(cx)),
        )
        .layer(|layer| {
            layer
                .flex()
                .items_center()
                .justify_center()
                .bg(super::scrim())
        })
        .content(sheet)
    }

    /// The title and the close button.
    fn story_sheet_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let composer = &self.stories.composer;
        let title = if composer.is_edit() {
            tr(keys::Q_MEDIA_EDIT_STORY)
        } else if composer.repost_source().is_some() {
            tr(keys::Q_MEDIA_REPOST_STORY)
        } else {
            tr(keys::STORY_POST_TITLE)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap_2()
            .pl_4()
            .pr_3()
            .py_3()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(title),
            )
            .child(
                Button::new("story-composer-close")
                    .ghost()
                    .small()
                    .icon(gpui_kit::assets::IconName::X)
                    .accessibility_label(tr(keys::Q_MEDIA_CLOSE_STORY_COMPOSER))
                    .on_click(cx.listener(|this, _, _, cx| this.close_story_composer(cx))),
            )
            .into_any_element()
    }

    /// What the last press came to, and Post (or Save), always in view.
    fn story_sheet_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let composer = &self.stories.composer;
        let busy = composer.stage.busy();
        let failed = composer.error().is_some();
        let label = if busy {
            tr(keys::Q_MEDIA_WORKING)
        } else if composer.is_edit() {
            tr(keys::Q_MEDIA_SAVE_STORY)
        } else if composer.repost_source().is_some() {
            tr(keys::Q_MEDIA_REPOST_STORY)
        } else {
            tr(keys::STORY_POST_BUTTON)
        };
        let theme = cx.theme();
        let status_color = if failed {
            theme.danger
        } else {
            theme.muted_foreground
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("story-composer-status")
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(status_color)
                    .line_clamp(2)
                    .children(self.story_composer_status()),
            )
            .child(
                Button::new("story-composer-post")
                    .primary()
                    .label(label)
                    .loading(busy)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.story_composer_post(cx))),
            )
            .into_any_element()
    }
}

/// A section's heading over its control.
fn section(label: &'static str, body: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_medium()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(body)
}

#[cfg(test)]
mod tests;
