//! The strip of tabs under the global search field (tdesktop
//! `Suggestions::setupTabs`): Chats, Channels, Apps, Posts, the media tabs
//! and, while the download list has entries, Downloads. One row that
//! scrolls sideways (the vertical wheel too, as tdesktop's
//! `setCustomWheelProcess` does). Picking a tab moves the search filters
//! onto it ([`SearchTab::apply`]) and the driver reruns the query.

use super::*;
use gpui_kit::base::{Tab as BaseTab, Tabs as BaseTabs};

/// Key context over the search category tabs, so history shortcuts (`Home`/`End`)
/// let the focused tab strip handle those keys itself.
pub(in crate::ui) const SEARCH_TABS_CONTEXT: &str = "QuillSearchTabs";

/// Block roving tab navigation and keyboard activation while an overlay,
/// viewer, menu, or Settings covers the sidebar (mirrors `folder_tabs.rs`).
fn block_search_tabs_key_under_overlay(
    this: &mut QuillApp,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) {
    if !event.keystroke.modifiers.modified()
        && matches!(
            event.keystroke.key.as_str(),
            "left" | "right" | "up" | "down" | "home" | "end" | "enter" | "space"
        )
        && this.sidebar_overlay_blocked(window, cx)
    {
        window.prevent_default();
        cx.stop_propagation();
    }
}

impl QuillApp {
    pub(in crate::ui) fn search_tab_strip(
        &self,
        active: SearchTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let handle = self.search_ui.tabs_scroll.clone();
        let tab_list = SearchTab::strip(self.has_downloads());
        let tab_count = tab_list.len();
        let theme = cx.theme();
        let rounding = match crate::ui::chrome::bars::action_rounding(self.chrome_metrics()) {
            ButtonRounded::Size(radius) => radius,
            _ => theme.radius,
        };
        let fg = theme.secondary_foreground;
        let hover_bg = if theme.mode.is_dark() {
            theme.accent.opacity(0.5)
        } else {
            theme.accent
        };
        let hover_fg = theme.accent_foreground;
        let active_bg = theme.button_active;
        let selected_bg = theme.secondary_active;
        let transparent = theme.transparent;
        let tabs: Vec<BaseTab> = tab_list
            .into_iter()
            .enumerate()
            .map(|(ix, tab)| {
                let is_active = tab == active;
                let label = tab.label();
                BaseTab::new(("search-tab", tab as u64))
                    .flex_none()
                    .h_5()
                    .px_1()
                    .rounded(rounding)
                    .text_xs()
                    .line_height(relative(1.25))
                    .whitespace_nowrap()
                    .cursor_default()
                    .bg(transparent)
                    .text_color(fg)
                    .hover(move |style| {
                        if is_active {
                            style
                        } else {
                            style.bg(hover_bg).text_color(hover_fg)
                        }
                    })
                    .active(move |style| {
                        if is_active {
                            style
                        } else {
                            style.bg(active_bg).text_color(fg)
                        }
                    })
                    .styles(move |styles| {
                        styles.selected(move |style| style.bg(selected_bg).text_color(fg))
                    })
                    .focus_ring_visible(theme)
                    .selected(is_active)
                    .set_position(ix + 1, tab_count)
                    .accessibility_label(label)
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.prevent_default();
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if this.sidebar_overlay_blocked(window, cx) {
                            return;
                        }
                        this.pick_search_tab(tab, cx);
                        if matches!(event, ClickEvent::Mouse(_)) {
                            this.search_ui
                                .input
                                .update(cx, |input, cx| input.focus(window, cx));
                        }
                    }))
                    .child(label)
            })
            .collect();
        let wheel_handle = handle.clone();
        // Edge fades say "more this way": a clipped strip with no cue reads
        // as a bug (Design Guides, scroll regions need a deliberate edge).
        let offset = handle.offset().x;
        let max = handle.max_offset().x;
        let fade_left = offset < px(-1.);
        // Before the first layout the strip's size is unknown: assume it
        // overflows (six or more tabs) and re-render once measured.
        let measured = handle.bounds().size.width > px(0.);
        let fade_right = if measured {
            max > px(1.) && offset > -max + px(1.)
        } else {
            let entity = cx.entity();
            cx.defer(move |cx| entity.update(cx, |_, cx| cx.notify()));
            tab_count >= 6
        };
        // The fades are the list's own fill; on a glass card there is no
        // fill to fade into, and the clipped edge is the cue.
        let bg = self.list_row_fill(cx);
        let fades = !bg.is_transparent();
        let fade_left = fade_left && fades;
        let fade_right = fade_right && fades;
        let fade = |id: &'static str, toward_right: bool| {
            let (from, to) = if toward_right {
                (bg.opacity(0.), bg)
            } else {
                (bg, bg.opacity(0.))
            };
            div()
                .id(id)
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(40.))
                .map(|this| {
                    if toward_right {
                        this.right_0()
                    } else {
                        this.left_0()
                    }
                })
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(from, 0.),
                    linear_color_stop(to, 1.),
                ))
        };
        let strip = BaseTabs::new("search-tabs")
            .key_context(SEARCH_TABS_CONTEXT)
            .axis(Axis::Horizontal)
            .aria_label(tr(keys::Q_SEARCH_A11Y_TABS))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            .overflow_x_scroll()
            .track_scroll(&handle)
            .capture_key_down(cx.listener(block_search_tabs_key_under_overlay))
            .on_scroll(move |event, window, cx| {
                // A vertical wheel moves the strip sideways.
                let delta = event.delta.pixel_delta(window.line_height());
                if delta.y.abs() > delta.x.abs() {
                    let offset = wheel_handle.offset();
                    let max = wheel_handle.max_offset().x;
                    let x = (offset.x + delta.y).clamp(-max, px(0.));
                    wheel_handle.set_offset(point(x, offset.y));
                    window.refresh();
                    cx.stop_propagation();
                }
            })
            .on_focus_tab({
                let scroll = handle.clone();
                let weak = cx.weak_entity();
                move |ix, _, cx| {
                    scroll.scroll_to_item(ix);
                    let _ = weak.update(cx, |this, cx| this.notify_sidebar(cx));
                }
            })
            .children(tabs);
        div()
            .id("search-tabs-frame")
            .relative()
            .w_full()
            .child(strip)
            .when(fade_left, |this| {
                this.child(fade("search-tabs-fade-left", false))
            })
            .when(fade_right, |this| {
                this.child(fade("search-tabs-fade-right", true))
            })
            .into_any_element()
    }

    /// Move the global search onto `tab`, keeping the query, the date
    /// window and the archive toggle, and bring its chip into view.
    pub(in crate::ui) fn pick_search_tab(&mut self, tab: SearchTab, cx: &mut Context<Self>) {
        let current = self
            .session()
            .map(|s| s.search.search.filters)
            .unwrap_or_default();
        if SearchTab::of(&current) == tab {
            return;
        }
        if let Some(index) = SearchTab::strip(self.has_downloads())
            .iter()
            .position(|shown| *shown == tab)
        {
            self.search_ui.tabs_scroll.scroll_to_item(index);
        }
        self.set_search_filters(tab.apply(current), cx);
    }
}
