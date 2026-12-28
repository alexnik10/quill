//! The strip of tabs under the global search field (tdesktop
//! `Suggestions::setupTabs`): Chats, Channels, Apps, Posts, the media tabs
//! and, while the download list has entries, Downloads. One row that
//! scrolls sideways (the vertical wheel too, as tdesktop's
//! `setCustomWheelProcess` does). Picking a tab moves the search filters
//! onto it ([`SearchTab::apply`]) and the driver reruns the query.

use super::*;
use crate::ui::chat_list_a11y::block_tabs_key_under_overlay;
use gpui_kit::base::{LayoutDirection, Tab as BaseTab, Tabs as BaseTabs};

/// Key context over the search category tabs, so history shortcuts (`Home`/`End`)
/// let the focused tab strip handle those keys itself.
pub(in crate::ui) const SEARCH_TABS_CONTEXT: &str = "QuillSearchTabs";

/// Map a logical tab index (`0..count`) to the physical child index inside the
/// horizontal scroll strip (`count - 1 - ix` in RTL where tabs are rendered
/// right-to-left).
fn search_tab_child_index(ix: usize, count: usize, rtl: bool) -> usize {
    if rtl {
        count.saturating_sub(1).saturating_sub(ix)
    } else {
        ix
    }
}

/// Shared pill palette for `#search-tabs` and inline search action buttons.
#[derive(Clone, Copy)]
pub(super) struct SearchPillColors {
    pub(super) rounding: Pixels,
    pub(super) fg: Hsla,
    pub(super) hover_bg: Hsla,
    pub(super) hover_fg: Hsla,
    pub(super) active_bg: Hsla,
    pub(super) selected_bg: Hsla,
}

/// Apply the kit `Button`'s height, horizontal padding, and text sizing for
/// `size` (including style `theme.shape.button` overrides on `Size::Medium`) so
/// `#search-tabs` and `chat_search_nav_button` follow Compact and Standard
/// density as the other buttons do.
pub(super) fn apply_search_button_size<E: Styled + FluentBuilder>(
    el: E,
    size: gpui_kit::component::Size,
    theme: &Theme,
) -> E {
    use gpui_kit::component::Size as KitSize;

    let shape = &theme.shape.button;
    let el = match size {
        KitSize::XSmall => el.h_5().px_1().text_xs(),
        KitSize::Small => el.h_6().px_2().text_sm(),
        KitSize::Medium => el
            .h_8()
            .px_2p5()
            .text_sm()
            .when_some(shape.height, |this, height| this.h(height))
            .when_some(shape.side_padding, |this, side| this.px(side))
            .when_some(shape.text_size, |this, text| this.text_size(text)),
        KitSize::Large => el.h_8().px_3().text_base(),
        KitSize::Size(size) => el.px(size * 0.2).text_size(size * 0.875),
    };
    el.when_some(shape.text_weight, |this, weight| this.font_weight(weight))
        .line_height(relative(1.25))
}

impl QuillApp {
    pub(super) fn search_pill_colors(&self, cx: &App) -> SearchPillColors {
        let theme = cx.theme();
        let rounding = match crate::ui::chrome::bars::action_rounding(&self.shape()) {
            ButtonRounded::Size(radius) => radius,
            _ => theme.radius,
        };
        let hover_bg = if theme.mode.is_dark() {
            theme.accent.opacity(0.5)
        } else {
            theme.accent
        };
        SearchPillColors {
            rounding,
            fg: theme.secondary_foreground,
            hover_bg,
            hover_fg: theme.accent_foreground,
            active_bg: theme.button_active,
            selected_bg: theme.secondary_active,
        }
    }

    pub(in crate::ui) fn search_tab_strip(
        &self,
        active: SearchTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let handle = self.search_ui.tabs_scroll.clone();
        let tab_list = SearchTab::strip(self.has_downloads());
        let tab_count = tab_list.len();
        let rtl = LayoutDirection::global(cx).is_rtl();
        let control_size = self.control_size();
        let reveal_key = (
            active,
            tab_count,
            rtl,
            f32::from(self.list_width()) as i32,
            control_size,
        );
        if self.search_ui.tabs_revealed.get() != Some(reveal_key) {
            self.search_ui.tabs_revealed.set(Some(reveal_key));
            if let Some(active_ix) = tab_list.iter().position(|shown| *shown == active) {
                handle.scroll_to_item(search_tab_child_index(active_ix, tab_count, rtl));
            }
        }
        let pill = self.search_pill_colors(cx);
        let theme = cx.theme();
        let transparent = theme.transparent;
        let epoch = self.screen_epoch();
        let mut tabs: Vec<BaseTab> = tab_list
            .into_iter()
            .enumerate()
            .map(|(ix, tab)| {
                let is_active = tab == active;
                let label = tab.label();
                let click_app = cx.weak_entity();
                let scroll_app = cx.weak_entity();
                let scroll_handle = handle.clone();
                apply_search_button_size(
                    BaseTab::new(("search-tab", tab as u64)).flex_none(),
                    control_size,
                    theme,
                )
                .rounded(pill.rounding)
                .whitespace_nowrap()
                .cursor_default()
                .bg(transparent)
                .text_color(pill.fg)
                .hover(move |style| {
                    if is_active {
                        style
                    } else {
                        style.bg(pill.hover_bg).text_color(pill.hover_fg)
                    }
                })
                .active(move |style| {
                    if is_active {
                        style
                    } else {
                        style.bg(pill.active_bg).text_color(pill.fg)
                    }
                })
                .styles(move |styles| {
                    styles.selected(move |style| style.bg(pill.selected_bg).text_color(pill.fg))
                })
                .focus_ring_visible(theme)
                .selected(is_active)
                .set_position(ix + 1, tab_count)
                .accessibility_label(label)
                .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                    let _ = click_app.update(cx, |this, cx| {
                        if this.account.passcode.is_locked() {
                            return;
                        }
                        this.in_screen_scope(epoch, cx, |this, cx| {
                            if !this.sidebar_overlay_blocked(window, cx) && this.search_is_open() {
                                this.pick_search_tab(tab, cx);
                            }
                        });
                    });
                })
                .on_a11y_action(AccessibleAction::ScrollIntoView, move |_, window, cx| {
                    let _ = scroll_app.update(cx, |this, cx| {
                        if this.account.passcode.is_locked() {
                            return;
                        }
                        this.in_screen_scope(epoch, cx, |this, cx| {
                            if !this.sidebar_overlay_blocked(window, cx) && this.search_is_open() {
                                let child_ix = search_tab_child_index(
                                    ix,
                                    tab_count,
                                    LayoutDirection::global(cx).is_rtl(),
                                );
                                scroll_handle.scroll_to_item(child_ix);
                                this.notify_sidebar(cx);
                            }
                        });
                    });
                })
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
        if rtl {
            tabs.reverse();
        }
        let wheel_handle = handle.clone();
        // Edge fades say "more this way": a clipped strip with no cue reads
        // as a bug (Design Guides, scroll regions need a deliberate edge).
        let offset = handle.offset().x;
        let max = handle.max_offset().x;
        // Before the first layout the strip's size is unknown: assume it
        // overflows (six or more tabs) toward the logical end and re-render
        // once measured.
        let measured = handle.bounds().size.width > px(0.);
        let (fade_left, fade_right) = if measured {
            (offset < px(-1.), max > px(1.) && offset > -max + px(1.))
        } else {
            let entity = cx.entity();
            cx.defer(move |cx| entity.update(cx, |_, cx| cx.notify()));
            let overflow = tab_count >= 6;
            if rtl {
                (overflow, false)
            } else {
                (false, overflow)
            }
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
            .capture_key_down(cx.listener(block_tabs_key_under_overlay))
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                // A vertical wheel moves the strip sideways.
                let delta = event.delta.pixel_delta(window.line_height());
                if delta.y.abs() > delta.x.abs() {
                    let offset = wheel_handle.offset();
                    let max = wheel_handle.max_offset().x;
                    let step = if LayoutDirection::global(cx).is_rtl() {
                        -delta.y
                    } else {
                        delta.y
                    };
                    let x = (offset.x + step).clamp(-max, px(0.));
                    wheel_handle.set_offset(point(x, offset.y));
                    this.notify_sidebar(cx);
                    cx.stop_propagation();
                } else {
                    this.notify_sidebar(cx);
                }
            }))
            .on_focus_tab({
                let scroll = handle.clone();
                let weak = cx.weak_entity();
                move |ix, _, cx| {
                    let child_ix =
                        search_tab_child_index(ix, tab_count, LayoutDirection::global(cx).is_rtl());
                    scroll.scroll_to_item(child_ix);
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
        let strip = SearchTab::strip(self.has_downloads());
        if let Some(index) = strip.iter().position(|shown| *shown == tab) {
            let child_ix =
                search_tab_child_index(index, strip.len(), LayoutDirection::global(cx).is_rtl());
            self.search_ui.tabs_scroll.scroll_to_item(child_ix);
        }
        self.set_search_filters(tab.apply(current), cx);
    }
}
