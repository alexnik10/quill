//! The chat list's elastic overscroll and the pull that expands the stories
//! strip (tdesktop `dialogs_widget.cpp`, `quill::stories_pull`).
//!
//! The list is wrapped in the kit's `ScrollBounce`, which stretches either
//! end while a trackpad drags past it and springs back. The strip rests
//! collapsed; pulling the list down at its top reveals the strip in the gap,
//! and a pull past tdesktop's threshold expands it: `v_virtual_list` inserts
//! an empty `StoryStrip` spacer row while `#story-tray` rides as a sibling
//! overlay via `ScrollFollowTop` and slides into view. Everything here reads
//! the kit's reported displacement and the list's scroll offset; nothing owns
//! physics.
#![deny(clippy::indexing_slicing)]

use super::app::{ChatListFilter, QuillApp};
use gpui_base::{ScrollBounce, ScrollBounceMotion};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::stories_pull::{collapse_due, pull_expands, pull_progress};
use quill::stories_strip as metrics;

/// How far a fling may throw the edge: the kit's normal limit.
const FLING_LIMIT: f32 = 36.;

/// While the list rests at its top with a strip to pull open, the edge
/// follows the finger closely (tdesktop's pull side, `kPullBandStiffness`
/// 2.5 against 20 for a plain bounce) and a finger may stretch it past the
/// strip's height, so the pull can cross the expand threshold. A fling
/// still throws it only as far as a normal bounce.
fn pull_motion() -> ScrollBounceMotion {
    ScrollBounceMotion::default()
        .with_tracking(0.5)
        .with_max_stretch(metrics::FULL_HEIGHT * 1.25)
        .with_max_throw(FLING_LIMIT)
}

/// What tdesktop's `storiesToggleExplicitExpand(false)` listens for: a chat
/// chosen (a forum opening is one), the folder or filter changing, search
/// starting.
pub(super) type PullContext = (
    Option<i32>,
    ChatListFilter,
    Option<quill::ids::ChatId>,
    bool,
);

impl QuillApp {
    /// Settle the strip before the list is built: slide it in, expand it for
    /// a finished pull, or drop it once it has scrolled out of sight.
    ///
    /// This runs while the list is built, not from an event. The strip row
    /// must enter or leave the list's items in the very frame the scroll
    /// offset shifts by its height, or the rows would jump; and the kit
    /// reports the pull only after painting, so render is the first place
    /// both are in hand.
    pub(super) fn follow_story_pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let context: PullContext = (
            self.chat_list.view.folder(),
            self.chat_list.view.filter(),
            self.open_chat_id(),
            self.search_is_open(),
        );
        let changed = self.stories.strip.context.replace(context) != Some(context);
        let scroll_top = self.chat_list_scroll_top();
        if !self.story_strip_available() || changed {
            if self.stories.strip.pull.expanded() {
                let had_focus = self.stories.strip.focus_story_tray.is_focused(window);
                self.stories.strip.pull.collapse();
                self.set_chat_list_scroll_top((scroll_top - metrics::FULL_HEIGHT).max(0.));
                if had_focus {
                    self.focus_chat_list(window, cx);
                }
            }
            if !self.story_strip_available()
                && !self.search_is_open()
                && self.stories.strip.story_compact_focus.is_focused(window)
            {
                self.focus_chat_list(window, cx);
            }
            return;
        }
        let now = cx.background_executor().now();
        if let Some(top) = self.stories.strip.pull.reveal_scroll_top(now, scroll_top) {
            self.set_chat_list_scroll_top(top);
        } else if self.stories.strip.pull.expanded() {
            if collapse_due(scroll_top, self.stories.strip.pull.revealing()) {
                let had_focus = self.stories.strip.focus_story_tray.is_focused(window);
                self.stories.strip.pull.collapse();
                self.set_chat_list_scroll_top(scroll_top - metrics::FULL_HEIGHT);
                if had_focus {
                    self.chat_list.keys.request_preserve_scroll_on_focus();
                    self.focus_chat_list(window, cx);
                }
            }
        } else {
            let pulled = self.stories.strip.bounce.get();
            if pull_expands(pulled.offset, pulled.held) {
                if cx.reduce_motion() {
                    self.stories.strip.pull.expand_in_place();
                } else {
                    let start = self.stories.strip.pull.expand(now);
                    self.set_chat_list_scroll_top(start);
                }
            }
        }
        // A keyboard or screen-reader open moves into the tray itself
        // (`expand_story_strip_keyboard`), and a mouse press never takes the
        // keyboard to the stack. What is left is a stack that was tabbed to
        // and then faded under the pointer: hand it to the list.
        if self.stories.strip.story_compact_focus.is_focused(window)
            && !self.search_is_open()
            && self.story_stack_opacity() <= 0.0
        {
            self.focus_chat_list(window, cx);
        }
        if self.stories.strip.pull.revealing() {
            self.request_animation_tick(60, cx);
        }
    }

    pub(super) fn set_chat_list_scroll_top(&self, top: f32) {
        let mut offset = self.chat_list.scroll.offset();
        offset.y = px(-top.max(0.));
        self.chat_list.scroll.set_offset(offset);
    }

    /// There is a strip to show: stories exist, and the list is not the
    /// archive (tdesktop shows the archive's hidden stories there; Quill
    /// shows none).
    pub(super) fn story_strip_available(&self) -> bool {
        !self.stories.strip.tiles.is_empty()
            && self.chat_list.view.filter() != ChatListFilter::Archived
    }

    /// The compact stack's opacity: full while the strip is collapsed (fading
    /// as a pull grows the strip), and following the scroll once the strip is
    /// a row of the list.
    pub(super) fn story_stack_opacity(&self) -> f32 {
        if self.stories.strip.pull.expanded() {
            metrics::compact_opacity(metrics::collapse_progress(self.chat_list_scroll_top()))
        } else {
            1.0 - pull_progress(self.stories.strip.bounce.get().offset)
        }
    }

    /// A tap on the compact stack: bring the strip back, from the top of the
    /// list (tdesktop `toggleExpandedRequests`).
    pub(super) fn expand_story_strip(&mut self, cx: &mut Context<Self>) {
        if self.stories.strip.pull.expanded() {
            self.set_chat_list_scroll_top(0.);
        } else if cx.reduce_motion() {
            self.stories.strip.pull.expand_in_place();
            self.set_chat_list_scroll_top(0.);
        } else {
            let start = self
                .stories
                .strip
                .pull
                .expand(cx.background_executor().now());
            self.set_chat_list_scroll_top(start);
        }
        self.notify_sidebar(cx);
    }

    /// The expanded stories strip positioned as a sibling before `#chat-rows`
    /// inside `ScrollBounce`, tracking the chat list's vertical scroll offset
    /// over the virtual list's empty `StoryStrip` spacer row.
    pub(super) fn story_tray_overlay(
        &mut self,
        content_height: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.stories.strip.pull.expanded() || !self.story_strip_available() {
            return None;
        }
        Some(
            ScrollFollowTop {
                scroll: self.chat_list.scroll.clone(),
                content_height,
                revealing: self.stories.strip.pull.revealing(),
                focus_story_tray: self.stories.strip.focus_story_tray.clone(),
                child: div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .child(self.story_strip_element(true, window, cx))
                    .into_any_element(),
            }
            .into_any_element(),
        )
    }

    /// The strip drawn into the gap a pull opens above the list. It sits
    /// just above the list's top, so the list's own displacement reveals it.
    pub(super) fn story_pull_gap(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.stories.strip.pull.expanded()
            || !self.story_strip_available()
            || self.stories.strip.bounce.get().offset <= 0.
        {
            return None;
        }
        Some(
            div()
                .absolute()
                .top(-px(metrics::FULL_HEIGHT))
                .left_0()
                .w_full()
                .child(self.story_strip_element(false, window, cx))
                .into_any_element(),
        )
    }

    /// Wrap the chat list in the kit's bounce. `content` is the list and
    /// whatever rides with it.
    pub(super) fn chat_list_bounce(&self, content: impl IntoElement) -> ScrollBounce {
        let has_strip = self.story_strip_available();
        let at_top = self.chat_list_scroll_top() <= 0.5 || self.stories.strip.pull.revealing();
        ScrollBounce::new("chat-list-bounce", &self.chat_list.scroll, content)
            .enabled(true)
            .displacement(self.stories.strip.bounce.clone())
            .when(has_strip && at_top, |bounce| bounce.motion(pull_motion()))
    }
}

/// Positions an absolutely-positioned child at the top of a scroll container,
/// following its vertical scroll offset in `prepaint` and checking the live
/// offset again in `paint` (after the sibling virtual list resolves any
/// pending `scroll_to_item`) so the overlay neither bleeds over scrolled rows
/// nor drops `focus_story_tray` before `follow_story_pull` transfers focus on
/// the next frame.
struct ScrollFollowTop {
    scroll: gpui_base::VirtualListScrollHandle,
    content_height: Pixels,
    revealing: bool,
    focus_story_tray: FocusHandle,
    child: AnyElement,
}

struct ScrollFollowTopState {
    offset_y: Pixels,
    visible: bool,
}

impl Element for ScrollFollowTop {
    type RequestLayoutState = ();
    type PrepaintState = ScrollFollowTopState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let viewport_h = self.scroll.bounds().size.height;
        let max_y = if viewport_h > px(0.) {
            (self.content_height - viewport_h).max(px(0.))
        } else {
            self.scroll.max_offset().y.max(px(0.))
        };
        let offset_y = self.scroll.offset().y.clamp(-max_y, px(0.));
        let collapsed = collapse_due(-f32::from(offset_y), self.revealing);
        if collapsed {
            let view = window.current_view();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        // When `#story-tray` currently holds focus, keep prepainting it on
        // this frame (without painting) so GPUI does not fire `on_focus_lost`
        // before Frame 1 `follow_story_pull` hands focus to `#chat-rows`.
        if !collapsed || self.focus_story_tray.is_focused(window) {
            window.with_element_offset(point(px(0.), offset_y), |window| {
                self.child.prepaint(window, cx);
            });
        }
        ScrollFollowTopState {
            offset_y,
            visible: !collapsed,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !state.visible {
            return;
        }
        let live_offset_y = self.scroll.offset().y;
        if live_offset_y != state.offset_y {
            let view = window.current_view();
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        if !collapse_due(-f32::from(live_offset_y), self.revealing) {
            self.child.paint(window, cx);
        }
    }
}
