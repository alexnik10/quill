//! Going back from a view inside a settings page returns to the row the
//! reader opened it from. Watched once per frame, like the focus return of
//! the Escape layers, so the arrow, Escape, a Cancel and a pick all do it.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use super::views::SettingsView;
use gpui_kit::{Pixels, Point};
use quill::settings_catalog::Page;

#[derive(Default)]
pub(in crate::ui) struct ViewScroll {
    page: Option<Page>,
    /// Where the page stood at the last frame: before what this one opened.
    last: Point<Pixels>,
    /// The open views, oldest first, each with where the page stood when it
    /// was opened.
    opened: Vec<(SettingsView, Point<Pixels>)>,
}

impl ViewScroll {
    /// A frame of `page`, standing at `offset` with `open` inside it: where
    /// to scroll it back to, if something was closed. A view replaced by
    /// another leaves the page where the reader is.
    fn frame(
        &mut self,
        page: Page,
        open: &[SettingsView],
        offset: Point<Pixels>,
    ) -> Option<Point<Pixels>> {
        if self.page != Some(page) {
            self.page = Some(page);
            self.last = offset;
            self.opened.clear();
        }
        let new: Vec<SettingsView> = open
            .iter()
            .rev()
            .filter(|view| self.opened.iter().all(|(held, _)| held != *view))
            .copied()
            .collect();
        let back = new
            .is_empty()
            .then(|| self.opened.iter().find(|(held, _)| !open.contains(held)))
            .flatten()
            .map(|(_, at)| *at);
        self.opened.retain(|(held, _)| open.contains(held));
        let last = self.last;
        self.opened.extend(new.into_iter().map(|view| (view, last)));
        self.last = back.unwrap_or(offset);
        back
    }
}

impl QuillApp {
    /// Before `page` is drawn.
    pub(super) fn restore_view_scroll(&mut self, page: Page) {
        let open = self.settings_views();
        let offset = self.settings_scroll(page).offset();
        if let Some(back) = self.settings.view_scroll.frame(page, &open, offset) {
            self.settings_scroll(page).set_offset(back);
        }
    }
}
