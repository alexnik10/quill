//! The composer's emoji / sticker / GIF panel, after Telegram Desktop's
//! tabbed selector: one popover above the composer with three tabs, each a
//! virtualized list of sections (set header + grid rows), a footer strip of
//! section icons to jump between them, and a search field. Set contents load
//! lazily as their sections scroll into view; cells show static images and
//! only the hovered sticker animates.
#![deny(clippy::indexing_slicing)]
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "list_wheel_tests.rs"]
mod list_wheel_tests;

use super::app::QuillApp;
use crate::ui::recording_leave::MoveTo;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::emoji_catalog::{CATEGORIES, catalog};
use quill::ids::{ChatId, FileId, MessageId};
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::telegram::envelope::StickerItem;

pub(super) const PANEL_WIDTH: f32 = 404.;
const PANEL_HEIGHT: f32 = 452.;
const EMOJI_CELL: f32 = 40.;
const EMOJI_COLS: usize = 9;
const STICKER_CELL: f32 = 72.;
const STICKER_COLS: usize = 5;
const CUSTOM_EMOJI_SIZE: f32 = 30.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PanelTab {
    #[default]
    Emoji,
    Stickers,
    Gifs,
}

/// Where a sticker cell's item lives (rows keep references, not clones).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StickerSource {
    /// `Session::media_library` set contents.
    Set(i64),
    Recent,
    Favorites,
    Found,
    /// `Session::emoji.custom_emoji_stickers` (resolved custom emoji).
    CustomEmoji,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PanelCell {
    Emoji(SharedString),
    /// A standard reaction in a reaction selector, by TDLib's name for it:
    /// it draws Telegram's picture.
    Reaction(SharedString),
    /// A custom emoji from a pack (or recent custom emoji).
    Custom {
        source: StickerSource,
        ix: usize,
    },
    Sticker {
        source: StickerSource,
        ix: usize,
    },
    /// The emoji status selector's first cell: removes the status.
    StatusRemove,
    /// A set whose contents haven't loaded yet.
    Placeholder {
        set_id: i64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PanelRow {
    Header {
        label: SharedString,
        set_id: Option<i64>,
    },
    Cells {
        cells: Vec<PanelCell>,
        sticker: bool,
    },
}

#[derive(Clone, Debug)]
pub(super) enum SectionIcon {
    Emoji(&'static str),
    Glyph(gpui_kit::assets::IconName),
    /// A set's first item (once loaded).
    Set(i64),
}

#[derive(Clone, Debug)]
pub(super) struct PanelSection {
    pub label: SharedString,
    pub icon: SectionIcon,
    pub first_row: usize,
}

/// What the rows were built from; a change rebuilds them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PanelKey {
    tab: PanelTab,
    usage: PanelUse,
    query: String,
    session_revision: u64,
    recent_emoji: usize,
    premium: bool,
    category: Option<quill::telegram::EmojiCategorySource>,
    unicode_only: bool,
    /// The cells in a row of emoji, which the panel's width decides.
    emoji_cells: usize,
}

/// The message the panel is choosing a reaction for (Telegram Desktop's
/// expanded reaction selector), and where its menu was.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ReactionTarget {
    pub chat_id: ChatId,
    pub message_id: MessageId,
    pub position: Point<Pixels>,
}

pub(super) struct MediaPanel {
    /// Closed, composing, or a selector; written through
    /// [`QuillApp::set_media_panel_mode`] only. Private to `media_panel`, so
    /// no other module can write it (scripts/single-writers.txt checks the
    /// module itself).
    panel_mode: PanelMode,
    /// The "Set Status for..." box, once a status asked for a custom time.
    pub until: Option<status_time_box::StatusUntil>,
    tab: PanelTab,
    pub list: ListState,
    /// Rows that touched the viewport at the list's last layout, read
    /// before it lays out again (see [`on_screen_rows`]).
    pub on_screen: OnScreenRows,
    pub rows: Vec<PanelRow>,
    pub sections: Vec<PanelSection>,
    pub key: Option<PanelKey>,
    active_section: usize,
    pub hovered: Option<FileId>,
    /// The sticker category chosen in the strip under the search field,
    /// by what it searches: a reload of the category list cannot make it
    /// name another one.
    category: Option<quill::telegram::EmojiCategorySource>,
}

impl MediaPanel {
    /// The one writer of what the panel lists: `tab` with `category` chosen,
    /// from the first section and with its rows rebuilt. Every change of
    /// tab, category or selector starts the view over through here, so a
    /// writer cannot leave the rows or section of the one before.
    pub(in crate::ui) fn show(
        &mut self,
        tab: PanelTab,
        category: Option<quill::telegram::EmojiCategorySource>,
    ) {
        self.tab = tab;
        self.category = category;
        self.key = None;
        self.active_section = 0;
    }

    pub(in crate::ui) fn tab(&self) -> PanelTab {
        self.tab
    }
}

impl Default for MediaPanel {
    fn default() -> Self {
        Self {
            panel_mode: PanelMode::Closed,
            until: None,
            tab: PanelTab::default(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            on_screen: OnScreenRows::default(),
            rows: Vec::new(),
            sections: Vec::new(),
            key: None,
            active_section: 0,
            hovered: None,
            category: None,
        }
    }
}

/// Skin-tone variants are offered from the base emoji, not as grid cells.
fn has_skin_tone(emoji: &str) -> bool {
    emoji
        .chars()
        .any(|c| ('\u{1F3FB}'..='\u{1F3FF}').contains(&c))
}

/// One representative glyph per emoji category for the footer strip.
fn category_glyph(category: &str) -> &'static str {
    match category {
        "Smileys & Emotion" => "😀",
        "People & Body" => "👋",
        "Animals & Nature" => "🐻",
        "Food & Drink" => "🍔",
        "Travel & Places" => "🚗",
        "Activities" => "⚽",
        "Objects" => "💡",
        "Symbols" => "🔣",
        "Flags" => "🏁",
        _ => "😀",
    }
}

fn push_grid(
    rows: &mut Vec<PanelRow>,
    cells: impl IntoIterator<Item = PanelCell>,
    cols: usize,
    sticker: bool,
) {
    let mut row = Vec::with_capacity(cols);
    for cell in cells {
        row.push(cell);
        if row.len() == cols {
            rows.push(PanelRow::Cells {
                cells: std::mem::take(&mut row),
                sticker,
            });
        }
    }
    if !row.is_empty() {
        rows.push(PanelRow::Cells {
            cells: row,
            sticker,
        });
    }
}

/// One section per installed custom emoji pack. With `matches` (a search),
/// only emoji whose associated emoji matched, and only loaded packs.
fn push_custom_packs(
    // Cells in a row.
    in_row: usize,
    rows: &mut Vec<PanelRow>,
    sections: &mut Vec<PanelSection>,
    session: &quill::state::Session,
    matches: Option<&std::collections::HashSet<String>>,
) {
    for set in session.stickers.emoji.lists.installed.items() {
        let title: SharedString = if set.title.is_empty() {
            set.name.clone().into()
        } else {
            set.title.clone().into()
        };
        let items = session.media.media_library.get(&set.id);
        let cells: Vec<PanelCell> = match (items, matches) {
            (Some(items), matches) => items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    matches.is_none_or(|set| set.contains(&item.emoji.replace('\u{fe0f}', "")))
                })
                .map(|(ix, _)| PanelCell::Custom {
                    source: StickerSource::Set(set.id),
                    ix,
                })
                .collect(),
            (None, Some(_)) => Vec::new(),
            (None, None) => (0..set.size.max(1) as usize)
                .map(|_| PanelCell::Placeholder { set_id: set.id })
                .collect(),
        };
        if cells.is_empty() {
            continue;
        }
        sections.push(PanelSection {
            label: title.clone(),
            icon: SectionIcon::Set(set.id),
            first_row: rows.len(),
        });
        rows.push(PanelRow::Header {
            label: title,
            set_id: Some(set.id),
        });
        push_grid(rows, cells, in_row, false);
    }
}

impl QuillApp {
    pub(super) fn media_panel_open(&self) -> bool {
        self.pickers.media_panel.is_open()
    }

    /// Whether the panel floats over the composer: open, and neither a
    /// selector nor hosted by the story viewer, a title box or the send box.
    pub(super) fn media_panel_over_composer(&self) -> bool {
        self.pickers.media_panel.panel_mode == PanelMode::Compose
            && !self.story_reply_panel_active()
            && !(self.group_title_emoji_active() || self.send_box_shown())
    }

    fn notify_panel(&self, cx: &mut Context<Self>) {
        if self.media_panel_over_composer() {
            self.notify_tick(crate::ui::app_slice::SliceKind::Composer, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn toggle_media_panel(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        if self.pickers.media_panel.panel_mode == PanelMode::Compose
            && self.pickers.media_panel.tab == tab
        {
            self.close_media_panel(cx);
        } else {
            self.open_media_panel(tab, cx);
        }
    }

    pub(super) fn open_media_panel(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        // The panel ends a recording: that is asked as a move away is.
        if self.hold_move(MoveTo::Elsewhere, cx, move |this, _, cx| {
            this.open_media_panel(tab, cx)
        }) {
            return;
        }
        // A camera or microphone still starting has nothing to lose.
        self.cancel_recording_here(cx);
        self.set_media_panel_mode(PanelMode::Compose);
        self.set_media_panel_tab(tab, true, cx);
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.open_media_panel();
        }
        self.sync_gif_downloads();
        cx.notify();
    }

    pub(super) fn close_media_panel(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.pickers.media_panel.is_open() {
            return false;
        }
        self.set_media_panel_mode(PanelMode::Closed);
        // A GIF search waiting on typing is for a panel that is gone.
        self.pickers.gif_tab.stop_typing();
        self.pickers.media_panel.hovered = None;
        self.sync_gif_downloads();
        cx.notify();
        true
    }

    /// Show `tab`. Another tab always starts over; `start_over` does so for
    /// the tab already showing too (opening the panel: no chosen category,
    /// the first section).
    fn set_media_panel_tab(&mut self, tab: PanelTab, start_over: bool, cx: &mut Context<Self>) {
        let changed = self.pickers.media_panel.tab != tab;
        if changed || start_over {
            self.pickers.media_panel.show(tab, None);
        }
        if changed {
            self.pickers.gif_tab.stop_typing();
            // GIFs download and play only while their tab shows.
            self.sync_gif_downloads();
        }
        if tab == PanelTab::Gifs {
            self.follow_gif_field(cx);
        }
        cx.notify();
    }

    /// The item a sticker / custom-emoji cell refers to.
    pub(super) fn panel_item(&self, source: StickerSource, ix: usize) -> Option<&StickerItem> {
        let session = self.session()?;
        match source {
            StickerSource::Set(id) => session.media.media_library.get(&id)?.get(ix),
            StickerSource::Recent => session.stickers.stickers.recent.get(ix),
            StickerSource::Favorites => session.stickers.stickers.favorites.get(ix),
            StickerSource::Found => session.stickers.stickers.search.stickers.get(ix),
            StickerSource::CustomEmoji => session.stickers.emoji.custom_emoji_stickers.get(ix),
        }
    }

    pub(super) fn panel_query(&self, cx: &App) -> String {
        let usage = self.pickers.media_panel.usage();
        match self.pickers.media_panel.tab {
            PanelTab::Emoji if usage == PanelUse::Status => self
                .pickers
                .status_search_input
                .read(cx)
                .value()
                .trim()
                .to_string(),
            PanelTab::Emoji if matches!(usage, PanelUse::Reaction | PanelUse::QuickReaction) => {
                self.pickers
                    .reaction_search_input
                    .read(cx)
                    .value()
                    .trim()
                    .to_string()
            }
            PanelTab::Emoji => self
                .pickers
                .emoji_search_input
                .read(cx)
                .value()
                .trim()
                .to_string(),
            PanelTab::Stickers => self
                .pickers
                .sticker_search_input
                .read(cx)
                .value()
                .trim()
                .to_string(),
            PanelTab::Gifs => String::new(),
        }
    }

    /// Rebuild the rows when what they're made of changed; keeps the
    /// scroll position across rebuilds of the same tab and query.
    fn sync_media_panel_rows(&mut self, cx: &mut Context<Self>) {
        let query = self.panel_query(cx);
        // Typing leaves the chosen category (tdesktop hides the strip
        // while the field has text).
        if !query.is_empty() && self.pickers.media_panel.category.is_some() {
            let tab = self.pickers.media_panel.tab;
            self.pickers.media_panel.show(tab, None);
        }
        let key = PanelKey {
            tab: self.pickers.media_panel.tab,
            usage: self.pickers.media_panel.usage(),
            query: query.clone(),
            session_revision: self.session().map_or(0, |s| s.revision),
            recent_emoji: self
                .session()
                .map_or(0, |s| s.settings.media_prefs.recent_emoji.len()),
            premium: self.session().is_some_and(|s| s.my_is_premium()),
            category: self.pickers.media_panel.category.clone(),
            unicode_only: self.group_title_emoji_active(),
            emoji_cells: self.emoji_cells(),
        };
        self.sync_media_panel_search(&query);
        if self.pickers.media_panel.key.as_ref() == Some(&key) {
            return;
        }
        let same_view = self.pickers.media_panel.key.as_ref().is_some_and(|old| {
            old.tab == key.tab
                && old.query == key.query
                && old.usage == key.usage
                && old.category == key.category
                && old.unicode_only == key.unicode_only
        });
        let (rows, sections) = match key.tab {
            PanelTab::Emoji if key.usage == PanelUse::Reaction => self.build_reaction_rows(&query),
            PanelTab::Emoji if key.usage == PanelUse::Status => self.build_status_rows(&query),
            PanelTab::Emoji if key.usage == PanelUse::QuickReaction => {
                self.build_quick_reaction_rows(&query)
            }
            PanelTab::Emoji => self.build_emoji_rows(&query),
            PanelTab::Stickers => self.build_sticker_rows(&query),
            PanelTab::Gifs => (Vec::new(), Vec::new()),
        };
        let rows_compatible = same_view
            && rows.len() == self.pickers.media_panel.rows.len()
            && rows
                .iter()
                .zip(&self.pickers.media_panel.rows)
                .all(|(a, b)| std::mem::discriminant(a) == std::mem::discriminant(b));
        if !rows_compatible {
            let top = self.pickers.media_panel.list.logical_scroll_top();
            self.pickers.media_panel.list.reset(rows.len());
            if same_view && top.item_ix < rows.len() {
                self.pickers.media_panel.list.scroll_to(top);
            }
        }
        self.pickers.media_panel.rows = rows;
        self.pickers.media_panel.sections = sections;
        self.pickers.media_panel.key = Some(key);
    }

    /// The panel's searches go to TDLib for the query this window's field
    /// holds, or the sticker category it chose. The answers are one list
    /// per session (sticker search, keyword emoji), each with what it is
    /// for, so "already asked" is read from there, not from a mark of this
    /// window's: a second window's search replaces the list, and this
    /// window asks again once it is the window of the last press or key
    /// (only that one asks, so two windows do not take turns asking).
    fn sync_media_panel_search(&mut self, query: &str) {
        if !self.windows.pressed_here() {
            return;
        }
        let Some(session) = self.session() else {
            return;
        };
        let tab = self.pickers.media_panel.tab;
        // Emoji search adds TDLib's keyword matches (all typed languages).
        let keywords =
            tab == PanelTab::Emoji && !session.stickers.emoji.keyword_emojis.knows(query);
        // Sticker search goes to TDLib (by emoji or keyword, or for a
        // category).
        let stickers = (tab == PanelTab::Stickers)
            .then(|| self.wanted_sticker_search(query))
            .flatten()
            .filter(|wanted| session.stickers.stickers.search.query != *wanted);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if keywords {
            let _ = live.driver.search_keyword_emojis(query);
        }
        match stickers {
            Some(quill::state::StickerSearch::Typed(query)) => {
                let _ = live.driver.search_sticker_picker(&query);
            }
            Some(quill::state::StickerSearch::Category(source)) => {
                let _ = live.driver.search_sticker_category(&source);
            }
            None => {}
        }
    }

    fn build_emoji_rows(&self, query: &str) -> (Vec<PanelRow>, Vec<PanelSection>) {
        let mut rows = Vec::new();
        let mut sections = Vec::new();
        if !query.is_empty() {
            rows.push(PanelRow::Header {
                label: tr(keys::Q_MISC_SEARCH_RESULTS).into(),
                set_id: None,
            });
            // Catalog matches first, then `getKeywordEmojis` matches the
            // catalog's names missed (other languages, synonyms).
            let mut cells: Vec<PanelCell> = quill::emoji_catalog::search(None, query)
                .filter(|entry| !has_skin_tone(entry.emoji))
                .map(|entry| PanelCell::Emoji(SharedString::new_static(entry.emoji)))
                .collect();
            if let Some(session) = self.session() {
                let mut seen: std::collections::HashSet<String> =
                    quill::emoji_catalog::search(None, query)
                        .map(|entry| entry.emoji.replace('\u{fe0f}', ""))
                        .collect();
                for emoji in session.stickers.emoji.keyword_emojis.for_query(query) {
                    if !has_skin_tone(emoji) && seen.insert(emoji.replace('\u{fe0f}', "")) {
                        cells.push(PanelCell::Emoji(SharedString::from(emoji.clone())));
                    }
                }
            }
            push_grid(&mut rows, cells, self.emoji_cells(), false);
            return (rows, sections);
        }
        // A chat title takes standard emoji only (tdesktop `PeerTitle`).
        let unicode_only = self.group_title_emoji_active();
        let session = self.session();
        // Recent: plain emoji, then recently used custom emoji.
        let recent: Vec<PanelCell> = session
            .map(|s| {
                let custom = s
                    .settings
                    .media_prefs
                    .recent_custom_emoji_ids
                    .iter()
                    .filter_map(|id| {
                        s.stickers
                            .emoji
                            .custom_emoji_stickers
                            .iter()
                            .position(|item| item.custom_emoji_id == Some(*id))
                            .map(|ix| PanelCell::Custom {
                                source: StickerSource::CustomEmoji,
                                ix,
                            })
                    });
                s.settings
                    .media_prefs
                    .recent_emoji
                    .iter()
                    .take(quill::emoji_catalog::RECENT_LIMIT)
                    .map(|emoji| PanelCell::Emoji(SharedString::from(emoji.clone())))
                    .chain(custom.take(if unicode_only {
                        0
                    } else {
                        self.emoji_cells() * 2
                    }))
                    .collect()
            })
            .unwrap_or_default();
        if !recent.is_empty() {
            sections.push(PanelSection {
                label: tr(keys::Q_MISC_RECENTLY_USED).into(),
                icon: SectionIcon::Glyph(gpui_kit::assets::IconName::Clock),
                first_row: rows.len(),
            });
            rows.push(PanelRow::Header {
                label: tr(keys::Q_MISC_RECENTLY_USED).into(),
                set_id: None,
            });
            push_grid(&mut rows, recent, self.emoji_cells(), false);
        }
        for category in CATEGORIES {
            sections.push(PanelSection {
                label: SharedString::new_static(category),
                icon: SectionIcon::Emoji(category_glyph(category)),
                first_row: rows.len(),
            });
            rows.push(PanelRow::Header {
                label: SharedString::new_static(category),
                set_id: None,
            });
            push_grid(
                &mut rows,
                catalog()
                    .filter(|entry| entry.category == *category && !has_skin_tone(entry.emoji))
                    .map(|entry| PanelCell::Emoji(SharedString::new_static(entry.emoji))),
                self.emoji_cells(),
                false,
            );
        }
        // Custom emoji packs after the standard emoji.
        if let Some(session) = session.filter(|_| !unicode_only) {
            push_custom_packs(self.emoji_cells(), &mut rows, &mut sections, session, None);
        }
        (rows, sections)
    }

    fn build_sticker_rows(&self, query: &str) -> (Vec<PanelRow>, Vec<PanelSection>) {
        let mut rows = Vec::new();
        let mut sections = Vec::new();
        let Some(session) = self.session() else {
            return (rows, sections);
        };
        let category = self.chosen_category_name();
        if !query.is_empty() || category.is_some() {
            rows.push(PanelRow::Header {
                label: category.unwrap_or_else(|| tr(keys::Q_MISC_SEARCH_RESULTS).into()),
                set_id: None,
            });
            // The session's results only while they are for this query or
            // category (another window may have searched since).
            let found = if self.wanted_sticker_search(query).as_ref()
                == Some(&session.stickers.stickers.search.query)
            {
                session.stickers.stickers.search.stickers.len()
            } else {
                0
            };
            push_grid(
                &mut rows,
                (0..found)
                    .filter(|ix| self.sticker_listed(StickerSource::Found, *ix))
                    .map(|ix| PanelCell::Sticker {
                        source: StickerSource::Found,
                        ix,
                    }),
                self.sticker_cells(),
                true,
            );
            return (rows, sections);
        }
        for (source, label, icon, len) in [
            (
                StickerSource::Favorites,
                tr(keys::Q_MISC_FAVORITES),
                gpui_kit::assets::IconName::Star,
                session.stickers.stickers.favorites.len(),
            ),
            (
                StickerSource::Recent,
                tr(keys::Q_MISC_RECENTLY_USED),
                gpui_kit::assets::IconName::Clock,
                session.stickers.stickers.recent.len(),
            ),
        ] {
            if len == 0 {
                continue;
            }
            sections.push(PanelSection {
                label: label.into(),
                icon: SectionIcon::Glyph(icon),
                first_row: rows.len(),
            });
            rows.push(PanelRow::Header {
                label: label.into(),
                set_id: None,
            });
            push_grid(
                &mut rows,
                (0..len)
                    .filter(|ix| self.sticker_listed(source, *ix))
                    .take(self.sticker_cells() * 4)
                    .map(|ix| PanelCell::Sticker { source, ix }),
                self.sticker_cells(),
                true,
            );
        }
        for set in &session.stickers.stickers.sets {
            let title: SharedString = if set.title.is_empty() {
                set.name.clone().into()
            } else {
                set.title.clone().into()
            };
            sections.push(PanelSection {
                label: title.clone(),
                icon: SectionIcon::Set(set.id),
                first_row: rows.len(),
            });
            rows.push(PanelRow::Header {
                label: title,
                set_id: Some(set.id),
            });
            match session.media.media_library.get(&set.id) {
                Some(items) => push_grid(
                    &mut rows,
                    (0..items.len())
                        .filter(|ix| self.sticker_listed(StickerSource::Set(set.id), *ix))
                        .map(|ix| PanelCell::Sticker {
                            source: StickerSource::Set(set.id),
                            ix,
                        }),
                    self.sticker_cells(),
                    true,
                ),
                None => push_grid(
                    &mut rows,
                    (0..set.size.max(1) as usize)
                        .map(|_| PanelCell::Placeholder { set_id: set.id }),
                    self.sticker_cells(),
                    true,
                ),
            }
        }
        (rows, sections)
    }

    /// The static image for a sticker / custom emoji cell, when local.
    pub(super) fn panel_still(&self, item: &StickerItem) -> Option<std::path::PathBuf> {
        let roots = self.media_display_roots();
        let session = self.session()?;
        [item.display_file_id(), item.thumb_file_id]
            .into_iter()
            .flatten()
            .filter_map(|id| session.media.files.get(&id.0)?.usable_path())
            .find_map(|path| sandboxed_display_path(path, &roots))
    }

    /// One virtualized row; also asks for what it needs to show (set
    /// contents, cell files).
    pub(super) fn render_panel_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.pickers.media_panel.rows.get(ix).cloned() else {
            return div().into_any_element();
        };
        let mut need_sets: Vec<i64> = Vec::new();
        let mut need_files: Vec<FileId> = Vec::new();
        let element = match row {
            PanelRow::Header { label, set_id } => {
                need_sets.extend(set_id);
                self.render_panel_header_row(label, set_id, cx)
            }
            PanelRow::Cells { cells, sticker } => {
                let mut line = div().flex().px_2();
                for (col, cell) in cells.into_iter().enumerate() {
                    let id = (ix * 16 + col) as u64;
                    line = line.child(match cell {
                        PanelCell::Emoji(emoji) => self.emoji_cell(id, emoji, cx),
                        PanelCell::Reaction(name) => {
                            // Before a layout only the rows that fit count,
                            // so that no other asks for its file.
                            let fits = (PANEL_HEIGHT / EMOJI_CELL) as usize;
                            let on_screen = self.pickers.media_panel.on_screen.shows(ix, fits);
                            self.reaction_emoji_cell(id, &name, on_screen, cx)
                        }
                        PanelCell::Custom {
                            source,
                            ix: item_ix,
                        } => match self.panel_item(source, item_ix).cloned() {
                            Some(item) => {
                                if let Some(file) = item.display_file_id() {
                                    need_files.push(file);
                                }
                                let on_screen = self.pickers.media_panel.on_screen.contains(ix);
                                self.custom_emoji_cell(id, item, on_screen, cx)
                            }
                            None => placeholder_cell(EMOJI_CELL, cx),
                        },
                        PanelCell::Sticker {
                            source,
                            ix: item_ix,
                        } => match self.panel_item(source, item_ix).cloned() {
                            Some(item) => {
                                if let Some(file) = item.display_file_id() {
                                    need_files.push(file);
                                }
                                self.panel_sticker_cell(
                                    id,
                                    item,
                                    matches!(source, StickerSource::Recent),
                                    cx,
                                )
                            }
                            None => placeholder_cell(STICKER_CELL, cx),
                        },
                        PanelCell::StatusRemove => self.status_remove_cell(id, cx),
                        PanelCell::Placeholder { set_id } => {
                            need_sets.push(set_id);
                            placeholder_cell(if sticker { STICKER_CELL } else { EMOJI_CELL }, cx)
                        }
                    });
                }
                line.into_any_element()
            }
        };
        if !need_sets.is_empty() || !need_files.is_empty() {
            self.defer_screen(cx, move |this, _| {
                if let Some(live) = this.live.as_mut() {
                    let _ = live.driver.ensure_library_sets(&need_sets);
                    let _ = live.driver.ensure_media_files(&need_files);
                }
            });
        }
        element
    }

    fn emoji_cell(&self, id: u64, emoji: SharedString, cx: &mut Context<Self>) -> AnyElement {
        // A recently used emoji offers "Reset recent emoji" (the list is
        // local; tdesktop clears it from the same section).
        let in_recent = !self.pickers.media_panel.picks_reaction()
            && self.session().is_some_and(|s| {
                s.settings
                    .media_prefs
                    .recent_emoji
                    .iter()
                    .any(|e| *e == *emoji)
            });
        let owner = cx.entity().downgrade();
        let this_emoji = emoji.to_string();
        let pressed = crate::ui::history::PressedCell::default();
        let probe = crate::ui::history::press_probe(&pressed);
        let cell = div()
            .id(("panel-emoji", id))
            .debug_selector({
                let emoji = emoji.replace('\u{fe0f}', "");
                move || format!("panel-emoji-{emoji}")
            })
            .relative()
            .size(px(EMOJI_CELL))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_size(px(26.))
            .hover(|style| style.bg(cx.theme().accent))
            .role(gpui_kit::Role::Button)
            .aria_label(emoji.clone())
            .on_click(cx.listener({
                let emoji = emoji.clone();
                move |this, _, window, cx| {
                    let from = pressed.get().unwrap_or_else(|| window.mouse_position());
                    this.insert_panel_emoji(emoji.clone(), from, window, cx)
                }
            }))
            .child(probe)
            .child(
                super::emoji_sprites::glyph(&emoji, super::emoji_sprites::edge_for(px(26.)))
                    .unwrap_or_else(|| emoji.clone().into_any_element()),
            );
        if !in_recent {
            return cell.into_any_element();
        }
        cell.context_menu(move |menu, _, _| {
            let reset_owner = owner.clone();
            let remove_owner = owner.clone();
            let emoji = this_emoji.clone();
            menu.item(
                PopupMenuItem::new(tr(keys::Q_MISC_REMOVE_FROM_RECENT)).on_click(
                    move |_, _, cx| {
                        let emoji = emoji.clone();
                        let _ = remove_owner.update(cx, |this, cx| {
                            this.set_media_pref(
                                move |prefs| prefs.recent_emoji.retain(|e| *e != emoji),
                                cx,
                            );
                            this.pickers.media_panel.key = None;
                            cx.notify();
                        });
                    },
                ),
            )
            .item(
                PopupMenuItem::new(tr(keys::Q_MISC_RESET_RECENT_EMOJI)).on_click(
                    move |_, _, cx| {
                        let _ = reset_owner.update(cx, |this, cx| this.reset_recent_emoji(cx));
                    },
                ),
            )
        })
        .occlude(true)
        .into_any_element()
    }
}

/// Which panel rows touched the viewport at the list's last layout. Rows
/// render inside the list's layout, while it holds its state mutably
/// borrowed, so a row must never query the `ListState` itself (that
/// aborted the app as soon as a custom emoji row was drawn); the panel
/// reads this snapshot before the list lays out instead.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum OnScreenRows {
    /// Not laid out yet: every row counts as visible so the first frame
    /// still animates.
    #[default]
    Unknown,
    /// As `Unknown`, after the list was scrolled to a row, `first`, that it
    /// has not laid out yet.
    Unlaid { first: usize },
    /// Rows from `first` up to (not including) `end`; `None` when the
    /// list stopped laying out before reaching the viewport's bottom.
    Range { first: usize, end: Option<usize> },
}

impl OnScreenRows {
    /// Overdraw rows the list built beyond the viewport do not count.
    pub(super) fn contains(&self, ix: usize) -> bool {
        match *self {
            OnScreenRows::Unknown | OnScreenRows::Unlaid { .. } => true,
            OnScreenRows::Range { first, end } => ix >= first && end.is_none_or(|end| ix < end),
        }
    }

    /// [`Self::contains`], counting only the `fits` rows from the list's top
    /// while nothing is laid out.
    pub(super) fn shows(&self, ix: usize, fits: usize) -> bool {
        match *self {
            OnScreenRows::Unknown => ix < fits,
            OnScreenRows::Unlaid { first } => ix >= first && ix - first < fits,
            OnScreenRows::Range { .. } => self.contains(ix),
        }
    }
}

/// Reads the visible rows from the list's last layout. Call it only
/// outside the list's own layout (it borrows the `ListState`).
pub(super) fn on_screen_rows(list: &ListState, rows: usize) -> OnScreenRows {
    let first = list.logical_scroll_top().item_ix;
    let mut ix = first;
    while ix < rows {
        match list.item_is_below_viewport(ix) {
            Some(true) => {
                return OnScreenRows::Range {
                    first,
                    end: Some(ix),
                };
            }
            Some(false) => ix += 1,
            // Not laid out: unknown from here on, so visible.
            None if ix == first && first == 0 => return OnScreenRows::Unknown,
            None if ix == first => return OnScreenRows::Unlaid { first },
            None => break,
        }
    }
    OnScreenRows::Range { first, end: None }
}

fn placeholder_cell(size: f32, cx: &App) -> AnyElement {
    div()
        .size(px(size))
        .p_1()
        .child(
            div()
                .size_full()
                .rounded_md()
                .bg(cx.theme().muted.opacity(0.4)),
        )
        .into_any_element()
}

mod categories;
mod custom_emoji_cell;
mod gif_gate;
mod mode;
mod react;
pub(in crate::ui) use mode::PanelMode;
use mode::PanelUse;
mod reaction_packs_demo;
mod reaction_rows;
mod reveal;
mod status;
#[cfg(feature = "demo-capture")]
mod status_demo;
mod status_menu;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod status_tests;
pub(in crate::ui) use status_menu::with_status_item;
mod status_time_box;
mod width;
pub(in crate::ui) use custom_emoji_cell::section_chip;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod layer_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod panel_tests;

#[cfg(test)]
mod tests {
    use super::OnScreenRows;

    #[test]
    fn overdraw_rows_do_not_count_as_on_screen() {
        let rows = OnScreenRows::Range {
            first: 2,
            end: Some(5),
        };
        assert!(!rows.contains(1));
        assert!(rows.contains(2));
        assert!(rows.contains(4));
        assert!(!rows.contains(5));
        // The list stopped short of the viewport's bottom: later rows
        // are not known to be off screen.
        let open = OnScreenRows::Range {
            first: 2,
            end: None,
        };
        assert!(!open.contains(1));
        assert!(open.contains(40));
        // Not laid out yet: animate rather than flash a still.
        assert!(OnScreenRows::Unknown.contains(0));
    }
}
