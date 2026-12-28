//! The Media, Photos, Videos and GIFs tabs as a thumbnail grid under month
//! headers (tdesktop `Info::Media` with `Overview::Layout::{Photo, Video,
//! Gif}`): the minithumbnail blur shows at once, the downloaded thumbnail
//! replaces it, and videos carry their length. The grid is a virtual list of
//! rows (month header, row of tiles, loading or retry), so only the tiles on
//! screen are built; `shared_media_upkeep` asks for their pictures.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::mini_image::mini_image;
use super::scroll_load::watch_scroll;
use super::shared_media_grid_state::PageKey;
use super::shared_media_upkeep::has_last_row;
use crate::ui::scroll_bar::scroll_bar;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::*;
use gpui_kit::gpui::Size as ItemSize;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::local_path::sandboxed_display_path;
use quill::message_a11y::format_duration_text;
use quill::state::{
    GRID_GAP, GRID_PAD, GridLayout, GridRow, SharedMediaAction, SharedMediaItem, SharedMediaTab,
    SharedMediaTile, TileBadge, grid_rows, month_sections,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The shared-media panel's width (`shell_layout`).
const PANEL_WIDTH: f32 = super::shell_layout::SHARED_MEDIA_PANEL_WIDTH;

impl QuillApp {
    /// The `Ready` body of a photo, video or GIF tab.
    pub(super) fn shared_media_tile_grid(
        &self,
        tab: SharedMediaTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(session) = self.session() else {
            return div().into_any_element();
        };
        let Some(state) = session.media.shared_media.tab_at(tab) else {
            return div().into_any_element();
        };
        let layout = GridLayout::for_width(PANEL_WIDTH);
        let rows = Rc::new(grid_rows(
            &month_sections(&state.items),
            layout.per_row,
            has_last_row(state),
        ));
        let sizes: Rc<Vec<ItemSize<Pixels>>> = Rc::new(
            rows.iter()
                .map(|row| ItemSize::new(px(0.), px(row.height(&layout))))
                .collect(),
        );
        let mut list = v_virtual_list(
            cx.entity(),
            ("shared-media-items", tab.index() as u64),
            sizes,
            move |this: &mut QuillApp, range, _window, cx| {
                let roots = this.media_display_roots();
                range
                    .filter_map(|ix| rows.get(ix).copied().map(|row| (ix, row)))
                    .map(|(ix, row)| this.shared_media_grid_row(tab, ix, row, &layout, &roots, cx))
                    .collect::<Vec<_>>()
            },
        )
        .flex_1()
        .min_h_0()
        .w_full();
        let key = PageKey::of(session.media.shared_media.chat_id(), state);
        let handle = self.shared_media_grid.scroll(tab, key);
        if let Some(handle) = handle {
            list = list.track_scroll(handle);
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(self.shared_media_date_bar(tab, cx))
            .child(list)
            .children(handle.map(scroll_bar))
            .on_scroll(watch_scroll(cx, Self::shared_media_upkeep))
            .into_any_element()
    }

    fn shared_media_grid_row(
        &self,
        tab: SharedMediaTab,
        ix: usize,
        row: GridRow,
        layout: &GridLayout,
        roots: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match row {
            GridRow::Header(month) => div()
                .id(("shared-media-month", ix as u64))
                .role(gpui_kit::Role::Heading)
                .aria_label(month.title())
                .h(px(row.height(layout)))
                .flex()
                .items_end()
                .px_3()
                .pb_1()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(month.title())
                .into_any_element(),
            GridRow::Tiles { start, end } => {
                let items = self
                    .session()
                    .and_then(|session| session.media.shared_media.tab_at(tab))
                    .and_then(|state| state.items.get(start..end))
                    .unwrap_or(&[]);
                div()
                    .id(("shared-media-tiles", ix as u64))
                    .flex()
                    .gap(px(GRID_GAP))
                    .px(px(GRID_PAD))
                    .h(px(row.height(layout)))
                    .children(
                        items
                            .iter()
                            .map(|item| self.shared_media_tile_view(item, layout.tile, roots, cx)),
                    )
                    .into_any_element()
            }
            GridRow::More => div()
                .h(px(row.height(layout)))
                .w_full()
                .children(self.shared_media_last_row(tab, cx))
                .into_any_element(),
        }
    }

    fn shared_media_tile_view(
        &self,
        item: &SharedMediaItem,
        side: f32,
        roots: &[PathBuf],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let message_id = item.message_id;
        let action = item.action;
        let tile = item.meta.tile();
        let is_message = action == SharedMediaAction::Message;
        let selected = self.shared_media_is_selected(message_id);
        let selecting = self.shared_media_selecting();
        let files = self.session().map(|session| &session.media.files);
        let path = tile.and_then(|tile| {
            tile.thumbs.iter().find_map(|id| {
                let file = files.and_then(|files| files.get(&id.0))?;
                sandboxed_display_path(file.usable_path()?, roots)
            })
        });
        let base = div()
            .id(("shared-media-tile", message_id.0 as u64))
            .debug_selector(move || format!("shared-media-tile-{}", message_id.0))
            .relative()
            .size(px(side))
            .flex_none()
            .overflow_hidden()
            .bg(cx.theme().secondary)
            .role(gpui_kit::Role::Button)
            .aria_label(tile_label(item, tile))
            .tab_index(0)
            .cursor_pointer();
        let (blur, picture) = tile.map_or((None, None), |tile| {
            tile_pictures(tile, path.as_deref(), side)
        });
        let badge = tile.and_then(|tile| badge_text(tile.badge));
        let tile_view = base
            .children(blur)
            .children(picture)
            .when_some(badge, |this, text| {
                this.child(
                    div()
                        .absolute()
                        .left_1()
                        .bottom_1()
                        .px_1()
                        .rounded_md()
                        .bg(gpui_kit::black().opacity(0.55))
                        .text_xs()
                        .text_color(gpui_kit::white())
                        .child(text),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.shared_media_selecting() && is_message {
                    this.toggle_shared_media_selection(message_id, cx);
                } else {
                    this.activate_shared_media_item(action, message_id, cx);
                }
            }))
            .when(is_message, |this| {
                this.on_hover(self.shared_media_hover_listener(message_id, cx))
                    .when(selecting, |this| {
                        let mark = crate::ui::select_check::Mark::settled(selected);
                        this.children(crate::ui::select_check::picked_tile(
                            mark,
                            Corners::default(),
                            cx,
                        ))
                        .children(crate::ui::select_check::tile_check(mark, cx))
                    })
            });
        if is_message {
            tile_view
                .context_menu(self.shared_media_context_menu(item, cx))
                .occlude(true)
                .into_any_element()
        } else {
            tile_view.into_any_element()
        }
    }
}

/// The blur and the picture of a tile `side` wide. The blur lies under the
/// picture, so a tile that scrolled back in shows it while the picture
/// decodes.
pub(super) fn tile_pictures(
    tile: &SharedMediaTile,
    path: Option<&Path>,
    side: f32,
) -> (Option<AnyElement>, Option<AnyElement>) {
    let blur = tile
        .mini
        .as_ref()
        .filter(|mini| !mini.data.is_empty())
        .map(|mini| {
            img(mini_image(mini))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        });
    let picture = path.map(|path| {
        img(super::image_budget::sized_media(
            path,
            (px(side), px(side)),
            Some((tile.width, tile.height)).filter(|(w, h)| *w > 0 && *h > 0),
            super::image_budget::Fit::Cover,
        ))
        .absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
        .into_any_element()
    });
    (blur, picture)
}

fn badge_text(badge: TileBadge) -> Option<String> {
    match badge {
        TileBadge::None => None,
        TileBadge::Duration(secs) => Some(format_duration_text(i64::from(secs))),
    }
}

/// The accessible name of a tile: its kind and, for a video, its length.
fn tile_label(item: &SharedMediaItem, tile: Option<&SharedMediaTile>) -> String {
    match tile.and_then(|tile| badge_text(tile.badge)) {
        Some(badge) => format!("{}, {badge}", item.label),
        None => item.label.clone(),
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "shared_media_grid_tests.rs"]
mod tests;
