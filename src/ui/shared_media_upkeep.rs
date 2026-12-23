//! What the shared-media list does as it is drawn and scrolled: asks for the
//! next older page before the reader reaches the end (tdesktop
//! `Info::Media::ListWidget::checkMoveToOtherViewer`), and for the pictures of
//! the items on screen and near it (`clearHeavyItems` keeps one screen each
//! way). Only the main window draws the panel.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::scroll_load::{after_layout, load_due, loading_row, scrolled_within};
use super::shared_media_grid_state::PageKey;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::FileId;
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::state::{
    GridLayout, GridRow, SharedMediaItem, SharedMediaTab, SharedMediaTabState,
    SharedMediaTabStatus, SharedMediaTile, SharedMediaVisual, grid_rows, month_sections,
};
use std::path::PathBuf;

/// The next page is asked for with this many screens still unread (tdesktop
/// `kPreloadIfLessThanScreens`).
const PRELOAD_SCREENS: f32 = 2.;

/// Whether the list ends in a row of its own: an older page on its way, or
/// one that failed.
pub(super) fn has_last_row(state: &SharedMediaTabState) -> bool {
    state.loading_more() || state.more_error().is_some()
}

fn is_tile_grid(tab: SharedMediaTab) -> bool {
    matches!(
        tab,
        SharedMediaTab::Media
            | SharedMediaTab::Photos
            | SharedMediaTab::Videos
            | SharedMediaTab::Gifs
    )
}

/// The pictures an item can draw, the size to ask for first.
fn picture_files(item: &SharedMediaItem) -> &[FileId] {
    match &item.visual {
        SharedMediaVisual::Story { thumbs, .. } => thumbs,
        _ => item.meta.picture().map_or(&[], |picture| &picture.thumbs),
    }
}

impl QuillApp {
    /// The panel is being drawn: look at it once it is laid out. A closed
    /// gallery is looked at until its pictures are cancelled.
    pub(super) fn schedule_shared_media_upkeep(&self, cx: &mut Context<Self>) {
        let busy = self.session().is_some_and(|session| {
            let gallery = &session.media.shared_media;
            gallery.open() || !gallery.asked_thumbs.is_empty()
        });
        if busy {
            after_layout(cx, |this, cx| this.shared_media_upkeep(cx, false));
        }
    }

    /// The open tab, once it is laid out or scrolled. A failed page is not
    /// retried on its own.
    pub(super) fn shared_media_upkeep(&mut self, cx: &mut Context<Self>, _scrolled: bool) {
        // Paging and downloads need a live connection; a demo session has
        // nothing to ask, and neither has one logging out or closing (an ask
        // would fail and redraw, frame after frame).
        if !self
            .live
            .as_ref()
            .is_some_and(|live| live.driver.chats_path_active())
        {
            return;
        }
        let wanted = self.shared_media_wanted_pictures();
        if let Some(live) = self.live.as_mut() {
            // Not connected: the next look asks again.
            let _ = live.driver.sync_shared_media_thumbs(&wanted);
        }
        if let Some(tab) = self.shared_media_page_due() {
            self.load_more_shared_media_ui(tab, cx);
        }
    }

    /// The open tab of the open gallery, when its list is showing.
    fn shared_media_listed(&self) -> Option<(SharedMediaTab, &SharedMediaTabState, ScrollHandle)> {
        let media = &self.session()?.media.shared_media;
        if !media.open() || media.playlist_user().is_some() {
            return None;
        }
        let tab = media.active_tab;
        let state = media.tab_at(tab)?;
        if !matches!(state.status, SharedMediaTabStatus::Ready { .. }) {
            return None;
        }
        let key = PageKey::of(media.chat_id(), state);
        let scroll = if is_tile_grid(tab) {
            let grid: &ScrollHandle = self.shared_media_grid.scroll(tab, key)?;
            grid.clone()
        } else {
            self.shared_media_grid.list_scroll(tab, key)?.clone()
        };
        Some((tab, state, scroll))
    }

    fn shared_media_page_due(&self) -> Option<SharedMediaTab> {
        let (tab, state, scroll) = self.shared_media_listed()?;
        let near = scrolled_within(&scroll, scroll.bounds().size.height * PRELOAD_SCREENS);
        load_due(near, state.can_load_more(), state.loading_more()).then_some(tab)
    }

    /// The missing thumbnails of the items on screen and one screen around.
    fn shared_media_wanted_pictures(&self) -> Vec<FileId> {
        let Some((tab, state, scroll)) = self.shared_media_listed() else {
            return Vec::new();
        };
        let view = scroll.bounds();
        let height = view.size.height;
        if height <= px(0.) {
            return Vec::new();
        }
        // In the list's own coordinates: what the scroll offset moves.
        let offset = scroll.offset().y;
        let near = |top: Pixels, bottom: Pixels| bottom >= -height && top <= height * 2.;
        let items: Vec<&SharedMediaItem> = if is_tile_grid(tab) {
            let layout = GridLayout::for_width(super::shell_layout::SHARED_MEDIA_PANEL_WIDTH);
            let rows = grid_rows(&month_sections(&state.items), layout.per_row, false);
            let mut top = offset;
            let mut items = Vec::new();
            for row in rows {
                let bottom = top + px(row.height(&layout));
                if let GridRow::Tiles { start, end } = row
                    && near(top, bottom)
                {
                    items.extend(state.items.get(start..end).into_iter().flatten());
                }
                top = bottom;
            }
            items
        } else {
            let children = self.shared_media_item_children(tab, state);
            state
                .items
                .iter()
                .zip(children)
                .filter(|(_, child)| {
                    scroll.bounds_for_item(*child).is_some_and(|bounds| {
                        near(
                            bounds.top() - view.top() + offset,
                            bounds.bottom() - view.top() + offset,
                        )
                    })
                })
                .map(|(item, _)| item)
                .collect()
        };
        let Some(files) = self.session().map(|session| &session.media.files) else {
            return Vec::new();
        };
        let mut wanted = Vec::new();
        for item in items {
            let pictures = picture_files(item);
            let here = pictures.iter().any(|id| {
                files
                    .get(&id.0)
                    .is_some_and(|file| file.usable_path().is_some())
            });
            if let Some(first) = pictures.first().filter(|_| !here)
                && !wanted.contains(first)
            {
                wanted.push(*first);
            }
        }
        wanted
    }

    /// Where each item sits among the children of its tab's scroll
    /// container.
    fn shared_media_item_children(
        &self,
        tab: SharedMediaTab,
        state: &SharedMediaTabState,
    ) -> Vec<usize> {
        if matches!(tab, SharedMediaTab::Stories | SharedMediaTab::Gifts) {
            return (0..state.items.len()).collect();
        }
        // The list: the date bar, then each month's header before its rows.
        let mut child = usize::from(state.anchor_day.is_some());
        let sections = month_sections(&state.items);
        (0..state.items.len())
            .map(|index| {
                child += usize::from(sections.iter().any(|s| s.start == index));
                child += 1;
                child - 1
            })
            .collect()
    }

    /// The downloaded file a picture draws.
    pub(super) fn shared_media_picture_path(&self, picture: &SharedMediaTile) -> Option<PathBuf> {
        let files = &self.session()?.media.files;
        let roots = self.media_display_roots();
        picture
            .thumbs
            .iter()
            .find_map(|id| sandboxed_display_path(files.get(&id.0)?.usable_path()?, &roots))
    }

    /// The end of the list: a spinner while the older page loads, the error
    /// and Retry after it failed.
    pub(super) fn shared_media_last_row(
        &self,
        tab: SharedMediaTab,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.session()?.media.shared_media.tab_at(tab)?;
        if state.loading_more() {
            return Some(
                loading_row(("shared-media-loading", tab.index() as u64), cx).into_any_element(),
            );
        }
        let error = state.more_error()?.to_string();
        Some(
            div()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(error),
                )
                .child(
                    Button::new(("shared-media-retry-more", tab.index() as u64))
                        .debug_selector(|| "shared-media-retry-more".to_string())
                        .ghost()
                        .small()
                        .label(tr(keys::Q_OPS_RETRY))
                        .accessibility_label(tr(keys::Q_OPS_RETRY))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.load_more_shared_media_ui(tab, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}
