//! The main window's title bar: Quill's frame (`window_frame::FrameTitleBar`)
//! with the caption, the update button, Search, and in the offline demos the
//! auth-cycling button.
#![deny(clippy::indexing_slicing)]
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use super::app::{PaneMode, QuillApp};
use super::window_frame::FrameTitleBar;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::{ActiveTheme, Sizable, Size, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::layout_style::Look;

/// State for the title bar's search button.
#[derive(Clone, Copy)]
pub(super) struct TitleBarSearch {
    pub(super) open: bool,
    /// Only put the title-bar button in the Tab order when search is closed and
    /// the sidebar's own search field is hidden; otherwise `#sidebar-search-field`
    /// and its adjacent `search-clear` already own keyboard access.
    pub(super) tab_stop: bool,
}

/// `control` sizes the bar's buttons with the density
/// (`QuillApp::control_size`); the bar's own height follows it through the
/// kit theme (`Theme::title_bar_height`).
pub(super) fn main_title_bar(
    mode: PaneMode,
    control: Size,
    search: TitleBarSearch,
    update: Option<AnyElement>,
    menu_bar: Option<Entity<AppMenuBar>>,
    strip: Look,
    actions: super::chrome::frames::StripActions,
    cx: &mut Context<QuillApp>,
) -> impl IntoElement {
    let title = "Quill";
    let show_cycle = mode == PaneMode::Synthetic;
    // kit Phase 7: kit `TitleBar` — native-feel chrome (drag, double-click
    // zoom, Linux min/max/close, macOS traffic-light inset) in theme tokens.
    // The caption + action buttons ride as its children.
    FrameTitleBar::new()
        .strip(strip)
        // The same close as the window manager's and Close Window: "When
        // the window is closed" decides (issue #1576).
        .on_close_window(cx.listener(|this, _, window, cx| {
            if this.close_main_window(window, cx) {
                window.remove_window();
            }
        }))
        .caption(super::chrome::frames::app_caption(
            div()
                .font_semibold()
                .text_sm()
                .child(title)
                .into_any_element(),
            strip,
        ))
        .when_some(menu_bar, |bar, menu| bar.menu(menu))
        .child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .flex_none()
                // The update button is a pill of its own: Floating's pill
                // frames only the strip's buttons beside it.
                .children(update)
                .when(mode == PaneMode::Ready || show_cycle, |row| {
                    row.child(strip_buttons(
                        mode, search, show_cycle, actions, control, cx,
                    ))
                }),
        )
}

/// Slim menu bar strip temporarily revealed by `Alt`/`F10` when "Show title
/// bar" is off (Linux and Windows). No window title, search button or window
/// controls: only the menus, dismissed as soon as the bar deactivates.
pub(super) fn menu_bar_peek_strip(
    menu_bar: Entity<AppMenuBar>,
    strip: Look,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    super::chrome::frames::title_strip(
        div()
            .flex_shrink_0()
            .h(theme.title_bar_height)
            .px_3()
            .flex()
            .items_center()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border),
        strip,
    )
    .id("window-chrome-menu-peek")
    .a11y_tag(quill::agent::ui_driver::redact::WINDOW_CHROME_CONTENT)
    .child(menu_bar)
}

/// Search (and in the offline demos the auth-cycling button), in
/// Floating's pill (`StripActions::frame`), a size down there
/// (`frames::strip_action_fit`).
fn strip_buttons(
    mode: PaneMode,
    search: TitleBarSearch,
    show_cycle: bool,
    actions: super::chrome::frames::StripActions,
    control: Size,
    cx: &mut Context<QuillApp>,
) -> Div {
    let button = actions.button_size(control);
    actions
        .frame(
            div()
                .flex()
                .gap_2()
                .items_center()
                .flex_none()
                .debug_selector(|| "title-strip-buttons".into()),
            control,
            cx.theme(),
        )
        .when(mode == PaneMode::Ready, |this| {
            let label = if search.open {
                tr(keys::Q_MISC_CLOSE_SEARCH)
            } else {
                tr(keys::Q_MISC_SEARCH)
            };
            this.child(
                Button::new("search")
                    .icon(if search.open {
                        IconName::X
                    } else {
                        IconName::Search
                    })
                    .ghost()
                    .with_size(button)
                    .tab_stop(search.tab_stop)
                    .tooltip(label)
                    .accessibility_label(label)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.search_is_open() {
                            this.close_search_ui(window, cx);
                        } else {
                            this.open_search_ui(window, cx);
                        }
                    })),
            )
        })
        .when(show_cycle, |this| {
            this.child(
                Button::new("cycle-auth")
                    .icon(IconName::RotateCcw)
                    .ghost()
                    .with_size(button)
                    .tooltip(tr(keys::Q_MISC_CYCLE_AUTH_STATE))
                    .accessibility_label(tr(keys::Q_MISC_CYCLE_AUTH_STATE))
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_auth(cx))),
            )
        })
}
