//! A folder in the column beside the chat list: its picture over its name,
//! its counter, and the mark of the open one.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_theme::{accent, high_contrast};
use super::folder_rail_indicator::RailIndicatorTrack;
use super::folder_tabs::{
    FolderSlot, folder_badge_pill, folder_menu_action, folder_tab_menu_target,
};
use super::folder_tabs_drag::folder_tab_drag;
use super::pressable::PressableDiv;
use crate::ui::line_room::LineRoom;
use gpui_kit::base::Tab as BaseTab;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chat_row_a11y::format_folder_tab_label;
use quill::style::{CounterSizes, RailMark, RailSizes};

/// The open folder as a tile: a tint of the accent, and in high contrast a
/// line around it, so that it is not told by its color alone.
fn open_tile<E: Styled>(this: E) -> E {
    let this = this.bg(accent().opacity(TILE_TINT));
    match high_contrast() {
        true => this.border_1().border_color(accent()),
        false => this,
    }
}

/// The accent over the column behind the open folder.
const TILE_TINT: f32 = 0.12;

/// The ring around a counter: the color it stands on. On glass there is none.
fn rail_ring(on_tile: bool, cx: &App) -> Hsla {
    let column = cx.theme().sidebar;
    match (
        super::glass::draws(super::glass::GlassRole::Bar, cx),
        on_tile,
    ) {
        (true, _) => transparent_black(),
        (false, false) => column,
        (false, true) => column.blend(accent().opacity(TILE_TINT).into()),
    }
}

/// One vertical folder-rail tab inside `#folder-rail-scroll`.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(super) fn folder_rail_item(
    slot: &FolderSlot,
    ix: usize,
    slot_count: usize,
    active: bool,
    sizes: RailSizes,
    counter: CounterSizes,
    show_icon: bool,
    show_text: bool,
    premium: bool,
    use_layered_indicator: bool,
    indicator: &RailIndicatorTrack,
    weak: &WeakEntity<QuillApp>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let color = if active {
        Hsla::from(accent())
    } else {
        cx.theme().muted_foreground
    };
    let tile = sizes.mark == RailMark::Tile;
    let kind = slot.kind;
    let name = slot.name.clone();
    let a11y_label = format_folder_tab_label(&slot.name, slot.badge);
    let menu_target = folder_tab_menu_target(kind);
    let item = BaseTab::new(("folder-rail-item", ix))
        .selected(active)
        .set_position(ix + 1, slot_count)
        .accessibility_label(a11y_label)
        .relative()
        .flex_col()
        .flex_none()
        .w_full()
        .py(px(8.))
        .gap(px(4.))
        .when_some(sizes.item_height, |this, height| {
            this.min_h(px(height)).justify_center()
        })
        .when(active && tile, open_tile)
        .cursor_pointer()
        .pressable(cx.theme())
        .on_click(cx.listener(move |this, _, window, cx| {
            if this.sidebar_overlay_blocked(window, cx) {
                return;
            }
            this.select_folder_slot(kind, cx);
        }))
        .when_some(menu_target, |this, target| {
            this.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.open_folder_tab_menu(target, event.position, cx);
                }),
            )
        })
        .when(show_icon, |this| {
            this.child(Icon::new(slot.glyph).size(px(22.)).text_color(color))
        })
        .when(show_text, |this| {
            this.child(
                div()
                    .w(px(sizes.name_width()))
                    .text_size(px(sizes.text.size))
                    .line_height(px(sizes.line()))
                    .font_weight(FontWeight(sizes.text.weight))
                    .text_center()
                    .line_clamp(2)
                    .line_room(sizes.text.size, Some(sizes.line()))
                    .text_ellipsis()
                    .text_color(match active && tile {
                        // The accent on its own tint is too faint for text.
                        true => cx.theme().foreground,
                        false => color,
                    })
                    .child(name),
            )
        })
        .when_some(slot.badge, |this, badge| {
            this.child(
                div()
                    .absolute()
                    .top(px(2. - sizes.ring))
                    .right(px(6. - sizes.ring))
                    .when(sizes.ring > 0., |this| {
                        this.p(px(sizes.ring))
                            .rounded_full()
                            .bg(rail_ring(active && tile, cx))
                    })
                    .child(folder_badge_pill(badge, false, counter, cx)),
            )
        })
        .when(active && !tile, |this| {
            if use_layered_indicator {
                let indicator = indicator.clone();
                this.child(
                    canvas(
                        move |bounds, _window, cx| {
                            let animate = super::motion::ui_motion_enabled(cx);
                            indicator.record_selected(
                                ix,
                                bounds,
                                animate,
                                cx.background_executor().now(),
                            );
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            } else {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(8.))
                        .bottom(px(8.))
                        .w(px(4.))
                        .rounded_r(px(2.))
                        .bg(accent()),
                )
            }
        });
    let item = folder_menu_action(
        item,
        menu_target,
        move |this, _| {
            this.folders.rail_scroll.scroll_to_item(ix);
            this.folder_rail_menu_anchor(ix)
        },
        cx,
    );
    folder_tab_drag(item, kind, slot.name.clone().into(), premium, weak).into_any_element()
}
