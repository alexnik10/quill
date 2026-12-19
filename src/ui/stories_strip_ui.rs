//! The stories strip at the top of the chat list and its collapsed stack
//! (tdesktop `Dialogs::Stories::List`). Metrics and the scroll mapping are
//! in `quill::stories_strip`.
//!
//! The strip is the first item of the chat list's virtual list, so it
//! scrolls away with the rows; the collapse is a pure function of the
//! list's scroll offset (no timer). As it leaves, a compact stack of up
//! to three small avatars fades in beside the search field; tapping it
//! scrolls back to the top, which expands the strip again.
#![deny(clippy::indexing_slicing)]

use super::actions::CancelSearch;
use super::app::QuillApp;
use super::chat_list_a11y::on_context_menu_shortcut;
use super::chat_row::chat_avatar;
use super::pressable::PressableDiv;
use gpui_base::ScrollBounceDisplacement;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chat_row_a11y::{
    StoryTileA11yInput, StoryTileUploadView, format_story_compact_label, format_story_tile_label,
};
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::local_path::sandboxed_display_path;
use quill::state::UploadStage;
use quill::stories_pull::StripPull;
use quill::stories_strip as metrics;
use quill::stories_strip::{Axis, AxisLock};
use quill::story_ring::StoryRing;
use quill::story_tray_walk::story_to_open;
use quill::story_viewer::StoryOpenScope;
use std::cell::Cell;
use std::rc::Rc;

/// Key context active while `#story-tray` holds focus.
pub(super) const STORY_TRAY_CONTEXT: &str = "QuillStoryTray";

actions!(
    quill_ui,
    [
        StoryTrayLeft,
        StoryTrayRight,
        StoryTrayHome,
        StoryTrayEnd,
        StoryTrayOpen,
    ]
);

/// Keybindings scoped to `#story-tray` (`STORY_TRAY_CONTEXT`).
pub(super) fn story_tray_bindings() -> Vec<KeyBinding> {
    let ctx = Some(STORY_TRAY_CONTEXT);
    vec![
        KeyBinding::new("left", StoryTrayLeft, ctx),
        KeyBinding::new("right", StoryTrayRight, ctx),
        KeyBinding::new("home", StoryTrayHome, ctx),
        KeyBinding::new("end", StoryTrayEnd, ctx),
        KeyBinding::new("enter", StoryTrayOpen, ctx),
        KeyBinding::new("space", StoryTrayOpen, ctx),
    ]
}

/// One entry of the strip: a poster with active stories.
#[derive(Clone)]
pub(super) struct StoryTile {
    pub chat_id: i64,
    pub title: String,
    pub photo: Option<std::path::PathBuf>,
    pub ring: Option<StoryRing>,
    /// tdesktop `toOpen`; `None` for a poster with no active story.
    pub open_story: Option<i32>,
    /// Number of active stories newer than `max_read_story_id`.
    pub unread_count: usize,
    /// Whether any active story is restricted to close friends.
    pub has_close_friends: bool,
    /// Whether any active story is a live story.
    pub has_live: bool,
    /// The user's own stories (or the "My Story" placeholder): first in
    /// the strip, with the "+" badge.
    pub own: bool,
}

/// Cache key for the tile list: rebuilt only when the session changed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct StoryTilesKey {
    revision: u64,
    demo: bool,
}

/// Sideways scroll and keyboard-focus state of the expanded strip.
pub(super) struct StoryStripState {
    pub tiles: Vec<StoryTile>,
    pub tiles_key: Option<StoryTilesKey>,
    /// Sideways offset of the expanded cells, px.
    pub scroll: f32,
    pub axis: AxisLock,
    /// Whether the strip is a row of the chat list, and its slide-in
    /// (`quill::stories_pull`).
    pub pull: StripPull,
    /// What the chat list's bounce reports each frame: how far the list is
    /// pulled past its edge, and whether a finger holds it.
    pub bounce: Rc<Cell<ScrollBounceDisplacement>>,
    /// The list context the strip was last settled for.
    pub context: Option<super::stories_pull_ui::PullContext>,
    /// Focus handle for the collapsed `story-compact` stack button.
    pub story_compact_focus: FocusHandle,
    /// Focus handle for the expanded `#story-tray` horizontal listbox.
    pub focus_story_tray: FocusHandle,
    /// Active tile's `chat_id` inside `#story-tray` for keyboard navigation
    /// and `aria_active_descendant_for`.
    pub active_tile: Option<i64>,
    /// Last laid-out window bounds of `#story-tray`, for keyboard context-menu
    /// anchoring without `RefCell`.
    pub tray_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Focus-in / focus-out subscriptions on `focus_story_tray` so cached
    /// `AppSlice::Sidebar` invalidates cleanly and never replays a stale
    /// `ActiveDescendant`.
    _focus_story_tray_subs: [Subscription; 2],
}

impl StoryStripState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<QuillApp>) -> Self {
        let story_compact_focus = cx.focus_handle().tab_stop(true);
        let focus_story_tray = cx.focus_handle().tab_stop(true);
        let focus_story_tray_subs = install_story_tray_focus(&focus_story_tray, window, cx);
        Self {
            tiles: Vec::new(),
            tiles_key: None,
            scroll: 0.,
            axis: AxisLock::default(),
            pull: StripPull::default(),
            bounce: Rc::new(Cell::new(ScrollBounceDisplacement::default())),
            context: None,
            story_compact_focus,
            focus_story_tray,
            active_tile: None,
            tray_bounds: Rc::new(Cell::new(Bounds::default())),
            _focus_story_tray_subs: focus_story_tray_subs,
        }
    }
}

fn install_story_tray_focus(
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) -> [Subscription; 2] {
    let on_in = cx.on_focus_in(handle, window, |this, window, cx| {
        this.defer_screen_in(window, cx, |this, window, cx| {
            this.in_window_scope(None, cx, |this, cx| {
                this.story_tray_focus_in(window, cx);
            });
        });
    });
    let on_out = cx.on_focus_out(handle, window, |this, _, window, cx| {
        this.defer_screen_in(window, cx, |this, _, cx| {
            this.notify_sidebar(cx);
        });
    });
    [on_in, on_out]
}

impl QuillApp {
    /// Rebuild the tile list when the session changed (every render would
    /// clone every title).
    pub(super) fn refresh_story_tiles(&mut self) {
        let key = self.session().map(|s| StoryTilesKey {
            revision: s.revision,
            demo: self.demo_session.is_some(),
        });
        if key.is_some() && key == self.stories.strip.tiles_key {
            return;
        }
        self.stories.strip.tiles_key = key;
        let roots = self.media_display_roots();
        let Some(session) = self.session() else {
            self.stories.strip.tiles = Vec::new();
            return;
        };
        let me = session.my_user_id;
        let tile = |chat_id: i64, own: bool| {
            let entry = session.stories.tray.get(&chat_id);
            let unread_count = entry.map_or(0, |active| {
                active
                    .stories
                    .iter()
                    .filter(|story| story.story_id > active.max_read_story_id)
                    .count()
            });
            let has_close_friends = entry.is_some_and(|active| {
                active
                    .stories
                    .iter()
                    .any(|story| story.is_for_close_friends)
            });
            let has_live =
                entry.is_some_and(|active| active.stories.iter().any(|story| story.is_live));
            StoryTile {
                chat_id,
                title: if own {
                    tr(keys::STORY_MY_STORY).to_string()
                } else {
                    session
                        .chats
                        .get(&chat_id)
                        .map(|chat| chat.title.clone())
                        .unwrap_or_else(|| {
                            tr_with(keys::Q_MEDIA_CHAT_2, &[("chat_id", &chat_id.to_string())])
                        })
                },
                photo: if own {
                    session.user_photo_path(chat_id)
                } else {
                    session.chat_photo_path(ChatId(chat_id))
                }
                .and_then(|path| sandboxed_display_path(path, &roots)),
                ring: entry.and_then(StoryRing::from_active),
                open_story: entry.and_then(story_to_open),
                unread_count,
                has_close_friends,
                has_live,
                own,
            }
        };
        let mut tiles: Vec<StoryTile> = session
            .ordered_story_tray()
            .into_iter()
            .filter(|entry| Some(entry.chat_id) != me)
            .map(|entry| tile(entry.chat_id, false))
            .collect();
        // tdesktop `placeMyStoryFirst`: the user's own come first, and a
        // strip with others' stories keeps a "My Story" place to post from.
        let mine = me.filter(|me| {
            session.stories.tray.get(me).is_some_and(|entry| {
                entry.list == Some(quill::telegram::envelope::StoryListView::Main)
            }) || !tiles.is_empty()
        });
        if let Some(me) = mine {
            tiles.insert(0, tile(me, true));
        }
        self.stories.strip.tiles = tiles;
    }

    /// Pixel width of the strip (the chat list inside the sidebar's
    /// horizontal padding and border).
    fn story_strip_width(&self) -> f32 {
        (f32::from(self.list_width()) - 25.).max(120.)
    }

    /// How far the chat list is scrolled down, px.
    pub(super) fn chat_list_scroll_top(&self) -> f32 {
        -f32::from(self.chat_list.scroll.offset().y)
    }

    fn resolve_active_story_index(&self) -> Option<usize> {
        let tiles = &self.stories.strip.tiles;
        if tiles.is_empty() {
            return None;
        }
        self.stories
            .strip
            .active_tile
            .and_then(|id| tiles.iter().position(|tile| tile.chat_id == id))
            .or(Some(0))
    }

    /// Adjust `stories.strip.scroll` BEFORE render so `index` lies inside the
    /// visible horizontal viewport and stays rendered (keeping its AccessKit
    /// `active_descendant` node alive).
    fn reveal_story_tile(&mut self, index: usize) {
        let width = self.story_strip_width();
        let count = self.stories.strip.tiles.len();
        if count == 0 || index >= count {
            return;
        }
        let max = metrics::max_scroll(width, count);
        let (first, pitch) = metrics::expanded_layout(width, count);
        let tile_left = first + pitch * index as f32;
        let tile_right = tile_left + metrics::CELL_WIDTH;
        let mut scroll = self.stories.strip.scroll.clamp(0., max);
        if index == 0 {
            scroll = 0.;
        } else if tile_left < scroll {
            scroll = tile_left;
        } else if tile_right > scroll + width {
            scroll = tile_right - width;
        }
        self.stories.strip.scroll = scroll.clamp(0., max);
    }

    fn story_tray_focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notify_sidebar(cx);
        if !self.stories.strip.focus_story_tray.is_focused(window)
            || self.context_menu_open()
            || !(window.last_input_was_keyboard() || self.screen_reader_on(window))
        {
            return;
        }
        if let Some(index) = self.resolve_active_story_index()
            && let Some(tile) = self.stories.strip.tiles.get(index)
        {
            self.stories.strip.active_tile = Some(tile.chat_id);
            self.reveal_story_tile(index);
        }
    }

    fn story_tray_move(
        &mut self,
        target: impl FnOnce(usize, usize) -> usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shortcut_blocked(window, cx)
            || self.context_menu_open()
            || !self.stories.strip.focus_story_tray.is_focused(window)
        {
            cx.propagate();
            return;
        }
        let count = self.stories.strip.tiles.len();
        let Some(current) = self.resolve_active_story_index() else {
            return;
        };
        let next = target(current, count).min(count.saturating_sub(1));
        if let Some(tile) = self.stories.strip.tiles.get(next) {
            self.stories.strip.active_tile = Some(tile.chat_id);
            self.reveal_story_tile(next);
            self.notify_sidebar(cx);
        }
    }

    fn activate_story_tile(
        &mut self,
        chat_id: i64,
        open_story: Option<i32>,
        own: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stories.strip.active_tile = Some(chat_id);
        match open_story {
            Some(story) => {
                self.open_story_viewer(ChatId(chat_id), story, StoryOpenScope::Tray, cx);
            }
            // tdesktop `canAddFirstStory`: your own place with no story posts one.
            None if own => self.start_new_story(ChatId(chat_id), None, window, cx),
            None => {}
        }
    }

    fn story_tray_open_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_blocked(window, cx)
            || self.context_menu_open()
            || !self.stories.strip.focus_story_tray.is_focused(window)
        {
            cx.propagate();
            return;
        }
        let Some(index) = self.resolve_active_story_index() else {
            return;
        };
        if let Some(tile) = self.stories.strip.tiles.get(index) {
            let (chat_id, open_story, own) = (tile.chat_id, tile.open_story, tile.own);
            self.activate_story_tile(chat_id, open_story, own, window, cx);
        }
    }

    /// Keyboard/AccessKit expand from `story-compact`: expand in place at
    /// `scroll_top = 0.` so `#story-tray` renders on frame 0 and receives
    /// focus without racing a 200ms slide animation.
    pub(super) fn expand_story_strip_keyboard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.story_strip_available() {
            self.focus_chat_list(window, cx);
            return;
        }
        self.stories.strip.pull.expand_in_place();
        self.set_chat_list_scroll_top(0.);
        if let Some(index) = self.resolve_active_story_index()
            && let Some(tile) = self.stories.strip.tiles.get(index)
        {
            self.stories.strip.active_tile = Some(tile.chat_id);
            self.reveal_story_tile(index);
        } else {
            self.stories.strip.scroll = 0.;
        }
        self.stories.strip.focus_story_tray =
            self.stories.strip.focus_story_tray.clone().tab_stop(true);
        window.focus(&self.stories.strip.focus_story_tray, cx);
        self.notify_sidebar(cx);
    }

    /// Collapse `#story-tray` on `Escape` and restore focus to `story-compact`
    /// (or `focus_chat_list` if the compact button is unavailable).
    fn collapse_story_tray_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcut_blocked(window, cx)
            || self.context_menu_open()
            || !self.stories.strip.focus_story_tray.is_focused(window)
        {
            cx.propagate();
            return;
        }
        self.stories.strip.pull.collapse();
        self.set_chat_list_scroll_top(0.);
        if self.story_strip_available() {
            window.focus(&self.stories.strip.story_compact_focus, cx);
            self.notify_sidebar(cx);
        } else {
            self.focus_chat_list(window, cx);
        }
    }

    fn open_active_story_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.stories.strip.focus_story_tray.is_focused(window)
            || self.shortcut_blocked(window, cx)
            || self.context_menu_open()
        {
            return false;
        }
        let Some(index) = self.resolve_active_story_index() else {
            return true;
        };
        let Some(chat_id) = self.stories.strip.tiles.get(index).map(|t| t.chat_id) else {
            return true;
        };
        self.stories.strip.active_tile = Some(chat_id);
        self.reveal_story_tile(index);
        let anchor = self.story_tile_menu_anchor(index);
        self.open_story_menu(chat_id, anchor, cx);
        true
    }

    fn story_tile_menu_anchor(&self, index: usize) -> Point<Pixels> {
        let bounds = self.stories.strip.tray_bounds.get();
        let bounds = if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
            bounds
        } else {
            self.chat_list.scroll.bounds()
        };
        if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
            return point(px(40.), px(120.));
        }
        let width = self.story_strip_width();
        let count = self.stories.strip.tiles.len();
        let (first, pitch) = metrics::expanded_layout(width, count);
        let tile_left = first + pitch * index as f32 - self.stories.strip.scroll;
        let min_x = bounds.left() + px(8.);
        let max_x = (bounds.right() - px(8.)).max(min_x);
        let x = (bounds.origin.x + px(tile_left + metrics::CELL_WIDTH * 0.5)).clamp(min_x, max_x);
        point(x, bounds.bottom())
    }

    fn story_tile_upload_status(&self, chat_id: i64) -> StoryTileUploadView {
        let Some(upload) = self
            .session()
            .and_then(|s| s.stories.uploads.latest_for(ChatId(chat_id)))
        else {
            return StoryTileUploadView::None;
        };
        if upload.is_active() {
            StoryTileUploadView::Uploading
        } else if matches!(upload.stage, UploadStage::Failed { .. }) {
            StoryTileUploadView::Failed
        } else {
            StoryTileUploadView::None
        }
    }

    /// The first list item: tdesktop's expanded strip, a row of 42 px
    /// avatars with names (`dialogsStoriesFull`). The "+" tile that opens
    /// the story composer comes first.
    ///
    /// Pass `interactive = true` when mounted as `ChatListItem::StoryStrip`
    /// and `false` for the elastic `story_pull_gap` preview so the pull preview
    /// never claims `focus_story_tray`, `Role::ListBox`, or `ActiveDescendant`.
    pub(super) fn story_strip_element(
        &mut self,
        interactive: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.settle_story_uploads(cx) {
            self.request_animation_tick(60, cx);
        }
        let width = self.story_strip_width();
        let count = self.stories.strip.tiles.len();
        let max = metrics::max_scroll(width, count);
        self.stories.strip.scroll = self.stories.strip.scroll.clamp(0., max);
        let (first, pitch) = metrics::expanded_layout(width, count);

        let active_tray = interactive && self.stories.strip.pull.expanded() && count > 0;
        if interactive {
            // GPUI reads `FocusHandle::tab_stop` directly on tracked handles.
            self.stories.strip.focus_story_tray = self
                .stories
                .strip
                .focus_story_tray
                .clone()
                .tab_stop(active_tray);
        }
        let tray_focused = active_tray && self.stories.strip.focus_story_tray.is_focused(window);
        let tray_focus_visible = tray_focused && window.last_input_was_keyboard();
        let prev_active = self.stories.strip.active_tile;
        let active_index = if active_tray {
            self.resolve_active_story_index()
        } else {
            None
        };
        if let Some(index) = active_index
            && let Some(chat_id) = self.stories.strip.tiles.get(index).map(|t| t.chat_id)
        {
            self.stories.strip.active_tile = Some(chat_id);
            // Only reveal during render when a previously active tile vanished
            // and fell back to index 0; never fight manual wheel scrolling or
            // `AccessibleAction::ScrollIntoView`.
            if tray_focused && prev_active.is_some_and(|id| id != chat_id) {
                self.reveal_story_tile(index);
            }
        }
        let scroll = self.stories.strip.scroll;
        let muted = cx.theme().muted_foreground;
        let focus_story_tray = self.stories.strip.focus_story_tray.clone();
        let name = |label: String| {
            div()
                .mt(px(metrics::FULL_NAME_TOP
                    - metrics::FULL_PHOTO_TOP
                    - metrics::FULL_PHOTO))
                .w(px(metrics::CELL_WIDTH))
                .px_1()
                .text_center()
                .text_size(px(metrics::FULL_NAME_FONT))
                .truncate()
                .child(label)
        };
        let cell = |index: usize| {
            div()
                .absolute()
                .top_0()
                .left(px(first + pitch * index as f32 - scroll))
                .w(px(metrics::CELL_WIDTH))
                .h(px(metrics::FULL_HEIGHT))
                .pt(px(metrics::FULL_PHOTO_TOP))
                .flex()
                .flex_col()
                .items_center()
                .cursor_pointer()
        };
        let visible = |index: usize| {
            let left = first + pitch * index as f32 - scroll;
            left + metrics::CELL_WIDTH > 0. && left < width
        };
        let tray_id = if interactive {
            "story-tray"
        } else {
            "story-tray-preview"
        };
        let mut strip = div()
            .id(tray_id)
            .relative()
            .w_full()
            .h(px(metrics::FULL_HEIGHT))
            .overflow_hidden()
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                this.story_strip_wheel(event, max, cx);
            }))
            // A gesture the pointer left is over: no axis stays decided.
            .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                if !*hovered {
                    this.stories.strip.axis.end();
                }
            }));
        if active_tray {
            let tray_bounds = self.stories.strip.tray_bounds.clone();
            strip = strip
                .role(gpui_kit::Role::ListBox)
                .aria_orientation(gpui_kit::accesskit::Orientation::Horizontal)
                .aria_label(tr(keys::Q_MEDIA_STORIES))
                .aria_size_of_set(count)
                .track_focus(&focus_story_tray)
                .key_context(STORY_TRAY_CONTEXT)
                .on_action(cx.listener(|this, _: &StoryTrayLeft, window, cx| {
                    this.story_tray_move(|ix, _| ix.saturating_sub(1), window, cx);
                }))
                .on_action(cx.listener(|this, _: &StoryTrayRight, window, cx| {
                    this.story_tray_move(|ix, len| (ix + 1).min(len.saturating_sub(1)), window, cx);
                }))
                .on_action(cx.listener(|this, _: &StoryTrayHome, window, cx| {
                    this.story_tray_move(|_, _| 0, window, cx);
                }))
                .on_action(cx.listener(|this, _: &StoryTrayEnd, window, cx| {
                    this.story_tray_move(|_, len| len.saturating_sub(1), window, cx);
                }))
                .on_action(cx.listener(|this, _: &StoryTrayOpen, window, cx| {
                    this.story_tray_open_active(window, cx);
                }))
                .on_action(cx.listener(|this, _: &CancelSearch, window, cx| {
                    this.collapse_story_tray_escape(window, cx);
                }))
                .map(|el| {
                    on_context_menu_shortcut(el, QuillApp::open_active_story_context_menu, cx)
                })
                .child(
                    canvas(
                        move |bounds, _window, _cx| {
                            tray_bounds.set(bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
        }
        let tiles = self.stories.strip.tiles.clone();
        for (index, tile) in tiles.iter().enumerate() {
            if !visible(index) {
                continue;
            }
            let chat_id = tile.chat_id;
            let open_story = tile.open_story;
            let own = tile.own;
            let is_active = active_index == Some(index);
            let title = tile.title.clone();
            let photo = tile.photo.clone();
            let face =
                move |size: f32| chat_avatar(&title, photo.as_deref(), size).into_any_element();
            let avatar = match (self.upload_ring_of(ChatId(chat_id)), tile.ring) {
                (Some(frame), _) => super::story_ring::with_upload_ring(
                    face,
                    frame,
                    metrics::FULL_PHOTO,
                    cx.theme().danger,
                ),
                (None, Some(ring)) => {
                    super::story_ring::with_story_ring(face, ring, metrics::FULL_PHOTO, muted)
                }
                (None, None) => face(metrics::FULL_PHOTO),
            };
            let avatar = self.story_tile_avatar(chat_id, own, avatar, cx);
            let title = tile.title.clone();
            let a11y_label = format_story_tile_label(&StoryTileA11yInput {
                title: &tile.title,
                own,
                has_active_story: open_story.is_some(),
                unread_count: tile.unread_count,
                has_close_friends: tile.has_close_friends,
                has_live: tile.has_live,
                upload: self.story_tile_upload_status(chat_id),
            });
            let mut item = cell(index)
                .id((
                    if interactive {
                        "story-tray-item"
                    } else {
                        "story-tray-preview-item"
                    },
                    chat_id as u64,
                ))
                .pressable(cx.theme())
                .when(tray_focus_visible && is_active, |this| {
                    this.rounded_md()
                        .bg(super::pressable::hover_fill(cx.theme()))
                        .shadow(vec![super::pressable::focus_ring(cx.theme())])
                })
                .child(avatar)
                .child(name(title));
            if active_tray {
                let click_app = cx.weak_entity();
                let focus_app = cx.weak_entity();
                let scroll_app = cx.weak_entity();
                // Gate `aria_active_descendant_for` strictly on `tray_focused`
                // so `#story-tray` (a descendant of `#chat-rows`) never double-
                // claims `ActiveDescendant` when `#chat-rows` has focus.
                item = item
                    .role(gpui_kit::Role::ListBoxOption)
                    .aria_position_in_set(index + 1)
                    .aria_label(a11y_label)
                    .when(tray_focused && is_active, |this| {
                        this.aria_active_descendant_for(&focus_story_tray)
                    })
                    .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                        let _ = click_app.update(cx, |this, cx| {
                            this.activate_story_tile(chat_id, open_story, own, window, cx);
                        });
                    })
                    .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
                        let _ = focus_app.update(cx, |this, cx| {
                            this.stories.strip.active_tile = Some(chat_id);
                            this.reveal_story_tile(index);
                            window.focus(&this.stories.strip.focus_story_tray, cx);
                            this.notify_sidebar(cx);
                        });
                    })
                    .on_a11y_action(AccessibleAction::ScrollIntoView, move |_, _, cx| {
                        let _ = scroll_app.update(cx, |this, cx| {
                            this.reveal_story_tile(index);
                            this.notify_sidebar(cx);
                        });
                    });
            }
            strip = strip.child(
                item.when(own, |this| {
                    this.drag_over::<ExternalPaths>(|style, _, _, _| style.opacity(0.7))
                        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                            let paths = paths.paths().to_vec();
                            this.start_new_story(ChatId(chat_id), Some(paths), window, cx);
                        }))
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.stories.strip.active_tile = Some(chat_id);
                        this.open_story_menu(chat_id, event.position, cx);
                    }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_story_tile(chat_id, open_story, own, window, cx);
                })),
            );
        }
        strip.into_any_element()
    }

    /// Wheel over the strip: sideways motion scrolls the strip, vertical
    /// motion falls through to the chat list (`verticalScrollEvents`).
    /// The axis locks for a whole gesture.
    fn story_strip_wheel(&mut self, event: &ScrollEvent, max: f32, cx: &mut Context<Self>) {
        let (dx, dy) = match event.delta {
            ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
            ScrollDelta::Lines(l) => (l.x * 20., l.y * 20.),
        };
        let restart = event.touch_phase == TouchPhase::Started;
        let axis = self
            .stories
            .strip
            .axis
            .feed(restart, event.delta.precise(), dx, dy);
        if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.stories.strip.axis.end();
        }
        if axis != Axis::Horizontal {
            return;
        }
        cx.stop_propagation();
        let next = (self.stories.strip.scroll - dx).clamp(0., max);
        if next != self.stories.strip.scroll {
            self.stories.strip.scroll = next;
            self.notify_sidebar(cx);
        }
    }

    /// The collapsed strip: up to three overlapping avatars beside the
    /// search field, fading in as the expanded strip scrolls away.
    /// `None` while expanded or with no stories. Width follows the
    /// opacity, so the search field gives way smoothly.
    pub(super) fn story_compact_stack(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tiles = &self.stories.strip.tiles;
        if !self.story_strip_available() {
            return None;
        }
        let opacity = self.story_stack_opacity();
        if opacity <= 0.0 {
            return None;
        }
        let shown = metrics::compact_count(tiles.len());
        let width = metrics::compact_width(shown);
        let muted = cx.theme().muted_foreground;
        let total = tiles
            .iter()
            .filter(|t| t.ring.is_some() || t.open_story.is_some())
            .count();
        let unseen = tiles
            .iter()
            .filter(|t| t.ring.is_some_and(|ring| ring.has_unread()))
            .count();
        let a11y_label = format_story_compact_label(total, unseen);
        let ring = super::pressable::focus_ring(cx.theme());
        let mut stack = div().flex().flex_none().items_center().h(px(40.));
        for (i, tile) in tiles.iter().take(shown).enumerate() {
            let avatar = match tile.ring {
                Some(ring) => super::story_ring::with_story_ring(
                    |size| chat_avatar(&tile.title, tile.photo.as_deref(), size).into_any_element(),
                    ring,
                    metrics::SMALL_PHOTO,
                    muted,
                ),
                None => chat_avatar(&tile.title, tile.photo.as_deref(), metrics::SMALL_PHOTO)
                    .into_any_element(),
            };
            stack = stack.child(
                div()
                    .flex_none()
                    .size(px(metrics::SMALL_PHOTO))
                    .when(i > 0, |this| {
                        this.ml(px(metrics::SMALL_SHIFT - metrics::SMALL_PHOTO))
                    })
                    .child(avatar),
            );
        }
        let compact_click = cx.weak_entity();
        Some(
            div()
                .id("story-compact")
                .role(gpui_kit::Role::Button)
                .aria_label(a11y_label)
                .track_focus(&self.stories.strip.story_compact_focus)
                .focus_visible(move |style| style.rounded_md().shadow(vec![ring]))
                .cursor_pointer()
                .flex_none()
                .overflow_hidden()
                .w(px((width + 4.) * opacity))
                .opacity(opacity)
                .child(stack)
                .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                    let _ = compact_click.update(cx, |this, cx| {
                        this.expand_story_strip_keyboard(window, cx);
                    });
                })
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        this.expand_story_strip_keyboard(window, cx);
                    } else {
                        this.expand_story_strip(cx);
                    }
                }))
                .into_any_element(),
        )
    }
}
