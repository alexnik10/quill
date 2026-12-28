//! The chat-list column: header, folder tabs, search field, the chat rows
//! or the search results, and the sign-in steps until the account is
//! ready.
//!
//! Each part is built in its own function. A debug build gives every
//! by-value builder step its own stack slot for the life of the function
//! (`Div` is 1.4 KB, `Button` 7 KB), and the whole column in one function
//! took 187 KB of the main thread's stack on every frame
//! (docs/decisions/main-thread-stack.md).

use super::*;
use crate::ui::chat_list::pictures::ListForm;
use crate::ui::chat_list_state::SidebarTab;
use crate::ui::chat_row::picture_skeleton_row;
use crate::ui::empty_state::EmptyState;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::scroll_bar::kept_bar;
use crate::ui::section_swipe_ui::SwipeSurface;
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use quill::community_row::{GroupedEntry, ListedChat, group_main_list};
use quill::lang::{keys, tr};

impl QuillApp {
    pub(in crate::ui) fn sidebar(
        &mut self,
        auth: &AuthView,
        show_phone: bool,
        show_code: bool,
        show_password: bool,
        show_qr: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mode = self.pane_mode();
        // The list (or the search results) rings while it has the keyboard.
        let focus_visible = self.chat_list_focus_visible(window);
        let list = self.sidebar_column(mode, cx);
        let list = match mode {
            PaneMode::Synthetic => sidebar_synthetic_rows(list, cx),
            PaneMode::Connecting => list.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_CHATLIST_NO_CHAT_LIST_UNTIL_READY)),
            ),
            PaneMode::Ready => self.sidebar_ready(list, focus_visible, window, cx),
        };
        let list = if mode == PaneMode::Ready {
            list.children(match self.list_is_pictures() {
                true => self.agent_connected_mark(cx),
                false => self.agent_connected_strip(cx),
            })
        } else {
            list
        };
        let root = if mode == PaneMode::Ready {
            if self.folder_rail_active() {
                div()
                    .id("sidebar-with-folder-rail")
                    .flex()
                    .w(self.list_width() + px(self.folder_rail_width()))
                    .flex_none()
                    .h_full()
                    .child(self.folder_rail(cx))
                    .child(list)
            } else {
                list
            }
        } else {
            self.sidebar_auth(
                list,
                auth,
                show_phone,
                show_code,
                show_password,
                show_qr,
                cx,
            )
        };
        let root = root
            .track_focus(&self.focus_sidebar)
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if !window.default_prevented()
                    && this.search_is_open()
                    && this.chat_list.tab == SidebarTab::Chats
                {
                    window.prevent_default();
                    if event.button == MouseButton::Left
                        && !this.sidebar_overlay_blocked(window, cx)
                        && !this
                            .search_ui
                            .input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window)
                    {
                        this.search_ui
                            .input
                            .update(cx, |input, cx| input.focus(window, cx));
                    }
                }
            }))
            .map(|this| self.chat_list_key_handlers(this, cx));
        // Signing in, the whole column scrolls.
        if mode == PaneMode::Ready {
            root.into_any_element()
        } else {
            root.with_scrollbar().into_any_element()
        }
    }

    /// The column itself: its frame, the header and the list caption.
    #[inline(never)]
    fn sidebar_column(&self, mode: PaneMode, cx: &mut Context<Self>) -> Stateful<Div> {
        let m = self.shape();
        let chrome = self.chrome();
        div()
            .id("sidebar")
            .when(mode != PaneMode::Ready, |this| this.overflow_y_scroll())
            .w(self.list_width())
            .flex_none()
            .h_full()
            .px(px(m.sidebar_side_padding))
            .pt(px(m.sidebar_vertical_padding))
            .pb(px(m.sidebar_bottom_padding))
            .map(|this| {
                crate::ui::chrome::frames::list_frame(
                    this,
                    &chrome,
                    cx.theme(),
                    self.card_glass(cx).as_ref(),
                )
            })
            .when(self.folder_rail_active(), |this| {
                crate::ui::chrome::frames::joined_to_rail(this, &chrome)
            })
            .flex()
            .flex_col()
            .gap(px(m.sidebar_gap))
            .child(if self.list_is_pictures() {
                self.pictures_header(cx)
            } else {
                self.sidebar_header(mode, cx)
            })
            .when_some(
                (self.chat_list.tab == SidebarTab::Chats && !self.list_is_pictures())
                    .then(|| chat_list_caption(mode, self.session()))
                    .flatten(),
                |this, caption| {
                    this.child(
                        div()
                            .px_1()
                            .text_xs()
                            .font_medium()
                            .text_color(cx.theme().muted_foreground)
                            .child(caption),
                    )
                },
            )
    }

    /// The Ready column: contacts, calls, or the chats with the folder
    /// tabs, stories and search field above them.
    #[inline(never)]
    fn sidebar_ready(
        &mut self,
        mut list: Stateful<Div>,
        focus_visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if (self.chat_list.tab != SidebarTab::Chats
            || self.newsfeed.is_open()
            || self.list_is_pictures())
            && (self.stories.strip.focus_story_tray.is_focused(window)
                || self.stories.strip.story_compact_focus.is_focused(window))
        {
            self.focus_chat_list(window, cx);
        }
        if self.chat_list.tab == SidebarTab::Contacts {
            let contacts = self.contacts_panel(cx);
            return self.chat_list_header_over(list, contacts, cx);
        }
        if self.chat_list.tab == SidebarTab::Calls {
            let calls = div()
                .id("calls-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .scrollbar_for(&self.call_boxes.history_scroll)
                .on_scroll(crate::ui::scroll_load::watch_scroll(
                    cx,
                    Self::calls_history_more,
                ))
                .child(self.calls_list(cx))
                .into_any_element();
            return self.chat_list_header_over(list, calls, cx);
        }
        // When Newsfeed is active, keep the top chrome and folder strip intact
        // and replace the unrelated DM chat list with the Newsfeed Navigator.
        if self.newsfeed.is_open() {
            list = list.child(self.folder_tabs_with_community_banner(cx));
            let navigator = self.newsfeed_sidebar(cx);
            return self.chat_list_header_over(list, navigator, cx);
        }
        // Searching spans every chat: the folder tabs fold away.
        let motion = self.search_field_frame(window, cx);
        // The narrow list is the rows alone under its header.
        if self.list_is_pictures() {
            self.refresh_story_tiles();
            return self.sidebar_chats(list, focus_visible, window, cx);
        }
        if motion.open < 1. {
            let strip = div()
                .flex()
                .flex_col()
                .gap(px(self.shape().sidebar_gap))
                .children(self.suggestion_card(cx))
                .child(self.folder_tabs_with_community_banner(cx))
                // A shared folder whose owner added chats.
                .children(self.folder_new_chats_bar(cx));
            list = list.children(self.folding_folder_strip(strip, motion));
        }
        // Stories strip: its tiles, and the collapsed stack that takes its
        // place beside the search field once the list scrolls the strip
        // away.
        self.refresh_story_tiles();
        self.follow_story_pull(window, cx);
        let story_stack = if self.search_is_open() {
            None
        } else {
            self.story_compact_stack(cx)
                .or_else(|| self.add_story_search_button(cx))
        };
        list = list.child(self.sidebar_search_field(story_stack, motion, cx));
        if self.search_is_open() {
            let results = self.search_results(window, cx);
            // The results fade in as the folder strip folds away.
            let results = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .when(motion.open < 1., |this| this.opacity(motion.open))
                .child(results)
                .into_any_element();
            return self.chat_list_header_over(list, results, cx);
        }
        self.search_ui.tabs_revealed.set(None);
        self.sidebar_chats(list, focus_visible, window, cx)
    }

    /// The rows' own space at the sides: they may reach further out than the
    /// header and search field over them, or less far.
    fn chat_list_inset(&self, body: Div) -> Div {
        let m = self.shape();
        if m.chat_list_side_padding == m.sidebar_side_padding {
            return body;
        }
        // Without a width the column stretches it over the margins.
        body.w_auto()
            .mx(px(m.chat_list_side_padding - m.sidebar_side_padding))
    }

    /// The chat rows: the select bar, the empty state, and the main list
    /// and archive section in one virtual list.
    #[inline(never)]
    fn sidebar_chats(
        &mut self,
        mut list: Stateful<Div>,
        focus_visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // The empty state and the rows: the body below the header.
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap(px(self.shape().sidebar_gap))
            .map(|body| self.chat_list_inset(body));
        let folder = self.chat_list.view.folder();
        let filter = self.chat_list.view.filter();
        // Parity slice: folder names + tags flag for chat-row chips.
        let folder_tags = self.folder_tag_context();
        let mut chats: Vec<&ChatSummary> = self.listed_main_chats();
        // Slice CL2: the Archived category shows only the archive section.
        let show_main_list = filter != ChatListFilter::Archived;
        let m = self.shape();
        // Slice CL3: multi-select mode — rows toggle the check instead of
        // opening the chat. Defined once here so the select bar, the main
        // loop, and the archive loop all see it.
        let mut archived: Vec<&ChatSummary> = self.listed_archived_chats();
        let selected_chats = self.selected_among_listed(&chats, &archived);
        let selecting = !selected_chats.is_empty();
        // Slice CL3: multi-select action bar (TGX `ChatsController`
        // selection header): the selected count, the bulk actions, and
        // cancel.
        if selecting {
            let count = selected_chats.len();
            list = list.child(self.chat_select_bar(count, cx));
        }
        let mut empty_state: Option<EmptyState> = None;
        if show_main_list && chats.is_empty() {
            let loading = self
                .session()
                .is_some_and(|s| !s.chat_list.main_paging.is_exhausted());
            if loading && folder.is_none() {
                // kit Phase 9: skeleton rows while the first chat batch is
                // still loading.
                for i in 0..4 {
                    body = body.child(match folder_tags.form {
                        ListForm::Full => chat_list_skeleton_row(i, &m).into_any_element(),
                        ListForm::Pictures => picture_skeleton_row(i, &m),
                    });
                }
            } else if !(filter == ChatListFilter::Unread && !archived.is_empty()) {
                empty_state = Some(self.chat_list_empty(filter, folder, cx));
            }
        }
        // kit Phase 3: the chat rows (main list + archive section) render
        // through a kit `VirtualList` — only the visible window builds
        // elements. `open`, photos, pin-drag and multi-select state resolve
        // per visible row in `chat_list_item_element`. Rebuilt every
        // render; the list below only reads it.
        let pictures = folder_tags.form == ListForm::Pictures;
        let row_height = |chat: &ChatSummary| self.listed_row_height(chat, &folder_tags);
        let default_height = chat_row_height(false, self.appearance.preview_lines, &m);
        let mut items: Vec<ChatListItem> = Vec::with_capacity(chats.len() + 2);
        // tdesktop: "Archived chats" is a pinned-top entry of the
        // unfiltered main list, a full row or (with `archiveCollapsed`) a
        // slim bar, and absent when `archiveInMainMenu` moved it to the
        // menu. Opening it shows the archive (here: the Archived category).
        // The archived chats themselves never sit inside the main list.
        let has_archived = self.session().is_some_and(|s| s.has_archived_chats());
        // tdesktop's stories strip: collapsed at rest, pulled open at the
        // top of the list, then the first row (it scrolls away with the
        // list and collapses).
        if self.stories.strip.pull.expanded() && !pictures {
            items.push(ChatListItem::StoryStrip);
        }
        match quill::chatlist_archive::row_mode(
            has_archived,
            self.appearance.archive_collapsed,
            self.appearance.archive_in_main_menu,
            filter == ChatListFilter::All && folder.is_none() && !self.search_is_open(),
        ) {
            quill::chatlist_archive::ArchiveRowMode::Row => {
                items.push(ChatListItem::ArchiveRow {
                    height: default_height,
                });
            }
            quill::chatlist_archive::ArchiveRowMode::Collapsed => {
                items.push(ChatListItem::ArchiveBar);
            }
            quill::chatlist_archive::ArchiveRowMode::Hidden => {}
        }
        if show_main_list {
            // A file drag over the list freezes its order.
            self.keep_frozen_order(&mut chats, |chat| chat.id.0);
            // A live pinned drag shows its swapped order (tdesktop moves
            // rows while dragging); stable, so unpinned rows keep their
            // place.
            if let Some(drag) = self.chat_list.pin.held()
                && !drag.archived
                && let reorder = &drag.reorder
            {
                chats.sort_by_key(|chat| reorder.position(chat.id.0).unwrap_or(usize::MAX));
            }
            let communities = if filter == ChatListFilter::All && folder.is_none() {
                self.session()
                    .map(|s| s.collapsed_community_rows())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let listed: Vec<ListedChat> = chats
                .iter()
                .map(|chat| ListedChat {
                    chat_id: chat.id.0,
                    pinned: chat.is_pinned(),
                    date: chat.last_message().as_ref().map_or(0, |m| m.date),
                })
                .collect();
            for entry in group_main_list(&listed, &communities) {
                match entry {
                    GroupedEntry::Chat(index) => {
                        if let Some(chat) = chats.get(index) {
                            items.push(ChatListItem::Chat {
                                id: chat.id,
                                archived: false,
                                height: row_height(chat),
                            });
                        }
                    }
                    GroupedEntry::Community(index) => {
                        if let Some(row) = communities.get(index) {
                            items.push(ChatListItem::Community {
                                community_id: row.community_id,
                                height: default_height,
                            });
                        }
                    }
                }
            }
        }
        // Parity slice: folder chats page eagerly — the driver re-requests
        // `loadChats(chatListFolder)` after each `ok` until a 404 marks the
        // folder exhausted, the same pattern as the main list. No "Load
        // more" button: paging is automatic, not user-triggered.
        if folder.is_none() && matches!(filter, ChatListFilter::Archived | ChatListFilter::Unread) {
            if filter != ChatListFilter::Unread
                && let Some(drag) = self.chat_list.pin.held()
                && drag.archived
                && let reorder = &drag.reorder
            {
                archived.sort_by_key(|chat| reorder.position(chat.id.0).unwrap_or(usize::MAX));
            }
            self.keep_frozen_order(&mut archived, |chat| chat.id.0);
            if archived.is_empty() && filter == ChatListFilter::Archived {
                empty_state = Some(
                    EmptyState::new("chat-list-empty", IconName::Archive)
                        .title(tr(keys::Q_CHATLIST_NO_ARCHIVED_CHATS))
                        .hint(tr(keys::Q_CHATLIST_CHATS_YOU_ARCHIVE_STAY_HERE)),
                );
            }
            let main_ids: Option<std::collections::HashSet<ChatId>> = (filter
                == ChatListFilter::Unread)
                .then(|| chats.iter().map(|chat| chat.id).collect());
            for chat in archived {
                if main_ids.as_ref().is_some_and(|ids| ids.contains(&chat.id)) {
                    continue;
                }
                items.push(ChatListItem::Chat {
                    id: chat.id,
                    archived: true,
                    height: row_height(chat),
                });
            }
        }
        // Pinned-drag animation: keep frames coming while rows slide. The
        // drag ends itself when its window lost focus, and settles when the
        // slide is done.
        let active = self.frame.window_active.get();
        if self
            .chat_list
            .pin
            .advance(quill::clock::Instant::now(), active)
        {
            self.request_animation_tick(60, cx);
        }
        // kit Phase 3: hand the flat item list to the kit `VirtualList`.
        // Item heights are fixed by construction (see `chat_row_height`),
        // so declared sizes always match the rendered rows.
        let sizes: Rc<Vec<ItemSize<Pixels>>> = Rc::new(
            items
                .iter()
                .map(|item| ItemSize::new(px(0.), item.height()))
                .collect(),
        );
        let items_height: Pixels = items
            .iter()
            .map(ChatListItem::height)
            .fold(px(0.), |acc, h| acc + h);
        self.keep_top_over_form(folder_tags.form);
        self.restore_chat_list_top(&items);
        self.chat_list.begin_row_pass();
        self.chat_list.items = items;
        let total_selectable_rows = self.reconcile_list_highlight(window);
        let rows_selecting = self.rows_selecting();
        self.chat_list.folder_tags = folder_tags;
        let (empty_description, empty_overlay) = match empty_state {
            Some(state) if total_selectable_rows == 0 => {
                let summary = state.summary_text();
                (
                    (!summary.is_empty()).then_some(summary),
                    Some(state.presentational()),
                )
            }
            Some(state) => (None, Some(state)),
            None => (None, None),
        };
        let empty_mark = empty_description
            .clone()
            .filter(|_| pictures && total_selectable_rows == 0);
        let rows = self.chat_list_rows(
            sizes,
            focus_visible,
            rows_selecting,
            total_selectable_rows,
            empty_description,
            window,
            cx,
        );
        let rows = self.folder_slide_rows(rows, window, cx);
        // Over the empty state too: an empty folder can be swiped away.
        let swipe = self.section_swipe_layer(SwipeSurface::ChatList, cx);
        let body = body
            .relative()
            .child(self.section_swipe_listener(SwipeSurface::ChatList, cx))
            .child(rows)
            // No text in the narrow list: a mark, with the reason on it.
            .when_some(empty_mark, |body, reason| {
                body.child(empty_mark_under(items_height, reason, cx))
            })
            .when_some(empty_overlay.filter(|_| !pictures), |body, state| {
                body.child(
                    div()
                        .absolute()
                        .top(items_height)
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .flex()
                        .flex_col()
                        .child(state),
                )
            })
            .child(swipe);
        self.chat_list_header_over(list, body.into_any_element(), cx)
    }

    /// The empty main list: the reason it is empty and what to do.
    #[inline(never)]
    fn chat_list_empty(
        &self,
        filter: ChatListFilter,
        folder: Option<i32>,
        cx: &mut Context<Self>,
    ) -> EmptyState {
        let id = "chat-list-empty";
        if let ChatListFilter::Community(community_id) = filter {
            // Parity slice `parity:communities-chatlist-mode`: a missing
            // pack means the fetch hasn't landed yet (entering the mode
            // fires `getCommunityFullInfo` when live), so it spins like the
            // community info panel. An empty pack / no matching loaded
            // chats is the genuine empty state, never a crash.
            let pack = self.session().map(|s| {
                let infos = &s.groups.community_full_infos;
                (
                    infos.contains_key(&community_id),
                    infos
                        .fetch(community_id)
                        .is_some_and(|fetch| fetch.error().is_some()),
                )
            });
            if let Some((false, true)) = pack {
                EmptyState::new(id, IconName::Users).title(tr(keys::Q_NOTES_FAILED_COMMUNITY_INFO))
            } else if let Some((false, false)) = pack {
                EmptyState::loading(id)
                    .title(tr(keys::Q_CHATLIST_LOADING_COMMUNITY))
                    .hint(tr(keys::Q_CHATLIST_FETCHING_THE_COMMUNITYS_CHATS))
            } else {
                EmptyState::new(id, IconName::Users)
                    .title(tr(keys::Q_CHATLIST_NO_CHATS_IN_THIS_COMMUNITY))
                    .hint(tr(keys::Q_CHATLIST_CHATS_ADDED_TO_THE_COMMUNITY))
            }
        } else if filter == ChatListFilter::Unread {
            EmptyState::new(id, IconName::CheckCheck)
                .title(tr(keys::Q_CHATLIST_NO_UNREAD_CHATS))
                .hint(tr(keys::Q_CHATLIST_YOU_ARE_ALL_CAUGHT_UP))
        } else if let Some(folder_id) = folder {
            // tdesktop puts "Edit folder" under an empty folder.
            EmptyState::new(id, IconName::Folder)
                .title(tr(keys::Q_CHATLIST_NO_CHATS_IN_THIS_FOLDER))
                .hint(tr(keys::Q_CHATLIST_ADD_CHATS_TO_THE_FOLDER))
                .action(
                    Button::new("chat-list-empty-edit-folder")
                        .label(tr(keys::FILTERS_CONTEXT_EDIT))
                        .outline()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_folder_edit(folder_id, window, cx);
                        })),
                )
        } else {
            // tdesktop's empty account shows New Message, which opens the
            // contacts.
            EmptyState::new(id, IconName::MessagesSquare)
                .title(tr(keys::Q_CHATLIST_NO_CHATS_YET))
                .hint(tr(keys::Q_CHATLIST_START_A_CONVERSATION_TO_SEE))
                .action(
                    Button::new("chat-list-empty-new-message")
                        .label(tr(keys::NO_CONVERSATIONS_BUTTON))
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.open_contacts_tab(cx))),
                )
        }
    }

    /// The virtual list of chat rows with its pointer handlers and the
    /// stories pull.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn chat_list_rows(
        &mut self,
        sizes: Rc<Vec<ItemSize<Pixels>>>,
        focus_visible: bool,
        selecting: bool,
        total_selectable_rows: usize,
        empty_description: Option<SharedString>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content_height = sizes.iter().fold(px(0.), |acc, s| acc + s.height);
        let pictures = self.chat_list.folder_tags.form == ListForm::Pictures;
        let story_tray_overlay = (!pictures)
            .then(|| self.story_tray_overlay(content_height, window, cx))
            .flatten();
        let stories_height = match story_tray_overlay {
            Some(_) => px(quill::stories_strip::FULL_HEIGHT),
            None => px(0.),
        };
        let pull_gap = (!pictures)
            .then(|| self.story_pull_gap(window, cx))
            .flatten();
        self.players.userpic_videos.begin_render(
            super::userpic_videos::Surface::ChatList,
            self.slices.current(),
            cx,
        );
        let rows = v_virtual_list(
            cx.entity(),
            "chat-list",
            sizes,
            move |this: &mut QuillApp, range, _window, cx| {
                this.chat_list.keys.note_rendered_items(&range);
                let mut pos_in_set = this
                    .chat_list
                    .items
                    .iter()
                    .take(range.start)
                    .filter(|item| item.list_row().is_some())
                    .count();
                range
                    .map(|ix| {
                        if this
                            .chat_list
                            .items
                            .get(ix)
                            .is_some_and(|item| item.list_row().is_some())
                        {
                            pos_in_set += 1;
                        }
                        this.chat_list_item_element(ix, selecting, pos_in_set, cx)
                    })
                    .collect::<Vec<_>>()
            },
        )
        // The app-owned handle keeps scroll position across re-renders
        // (scroll restoration).
        .track_scroll(&self.chat_list.scroll)
        .flex_1()
        .min_h_0()
        .w_full();
        let list_role = if selecting {
            gpui_kit::Role::List
        } else {
            gpui_kit::Role::ListBox
        };
        let chat_rows = div()
            .id("chat-rows")
            .debug_selector(|| "chat-list-rows".into())
            .role(list_role)
            .aria_size_of_set(total_selectable_rows)
            .when_some(empty_description, |el, desc| el.aria_description(desc))
            .a11y_tag(quill::agent::ui_driver::redact::PART_ROWS)
            .track_focus(&self.chat_list.focus_chat_list)
            .key_context(crate::ui::chat_list_keys::CHAT_LIST_CONTEXT)
            .on_action(cx.listener(
                |this, _: &gpui_kit::component::menu::ShowContextMenu, window, cx| {
                    if !this.open_highlighted_row_context_menu(window, cx) {
                        cx.propagate();
                    }
                },
            ))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(rows);
        // The kit's bounce stretches either end of the list; a pull at the
        // top also opens the stories strip. `#story-tray` mounts as a sibling
        // before `#chat-rows` inside `ScrollBounce` so visual, `Tab`, and
        // AccessKit order match top-to-bottom while staying outside the
        // `ListBox` accessibility subtree.
        let bounce = self.chat_list_bounce(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .children(story_tray_overlay)
                .child(chat_rows)
                .children(pull_gap)
                // Under the stories at the top of the list, which lie over
                // its first row and take their own presses.
                .child(kept_bar(&self.chat_list.scroll, stories_height, px(0.))),
        );
        let reordering = self.chat_list.pin.held().is_some();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded_md()
            .when(focus_visible, |this| this.focus_ring_style(window, cx))
            // A mouse move takes the selection back from the keys.
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                // A pointer moving with no button down: the release never
                // reached the list (lost capture), so the drag ends unsaved.
                if event.pressed_button != Some(MouseButton::Left) {
                    this.cancel_pin_drag(cx);
                }
                this.chat_list_mouse_moved(cx)
            }))
            // Pinned drag: the pointer position drives the live reorder; a
            // release anywhere ends it.
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<PinnedChatDrag>, _, cx| {
                    let drag = event.drag(cx).clone();
                    this.pin_drag_move(&drag, f32::from(event.event.position.y), cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_pin_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_pin_drag(cx)),
            )
            .child(bounce)
            // Pinned rows keep the list's normal cursor; the grabbing hand
            // shows only while a reorder is under way.
            .when(reordering, |this| {
                this.child(
                    canvas(
                        |_, _, _| {},
                        |_, _, window, _| window.set_window_cursor_style(CursorStyle::ClosedHand),
                    )
                    .absolute()
                    .size_0(),
                )
            })
            .into_any_element()
    }

    /// The sign-in steps below the column's header until the account is
    /// ready.
    #[inline(never)]
    fn sidebar_auth(
        &mut self,
        list: Stateful<Div>,
        auth: &AuthView,
        show_phone: bool,
        show_code: bool,
        show_password: bool,
        show_qr: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let list = list
            .child(
                div()
                    .mt_4()
                    .font_semibold()
                    .child(tr(keys::Q_CHATLIST_AUTHORIZATION)),
            )
            .child(
                div()
                    .id("auth-title")
                    .role(Role::Heading)
                    .aria_label(auth.title)
                    .text_sm()
                    .child(auth.title),
            )
            .child(
                div()
                    .id("auth-explanation")
                    .role(Role::Label)
                    .aria_label(auth.body.clone())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(auth.body.clone()),
            );
        let list = list.when(
            matches!(auth.action, quill::auth::AuthAction::Register) && self.live.is_some(),
            |this| this.child(self.registration_form(cx)),
        );
        list.when(
            matches!(auth.action, quill::auth::AuthAction::EnterEmail) && self.live.is_some(),
            |this| {
                this.child(
                    Textarea::new(&self.auth_ui.email_input)
                        .aria_label(tr(keys::Q_CHATLIST_EMAIL_ADDRESS))
                        .h(px(40.)),
                )
                .child(
                    Button::new("submit-login-email")
                        .label(tr(keys::Q_CHATLIST_SUBMIT_EMAIL))
                        .on_click(cx.listener(|this, _, window, cx| this.submit_email(window, cx))),
                )
            },
        )
        .when(show_phone, |this| {
            this.child(
                div()
                    .mt_2()
                    .font_semibold()
                    .text_sm()
                    .child(tr(keys::Q_CHATLIST_PHONE)),
            )
            .child(
                Textarea::new(&self.auth_ui.phone_input)
                    .aria_label(tr(keys::Q_CHATLIST_PHONE_NUMBER))
                    .h(px(40.)),
            )
            .child(
                Button::new("submit-phone")
                    .label(tr(keys::Q_CHATLIST_SUBMIT_PHONE))
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.submit_phone(window, cx);
                    })),
            )
        })
        .when(
            quill::auth::can_request_qr_login(&self.current_auth())
                && (self.live.is_some() || self.auth_demo.demo_inputs),
            |this| {
                this.child(
                    Button::new("qr-login")
                        .label(tr(keys::Q_CHATLIST_SIGN_IN_WITH_QR_CODE))
                        .ghost()
                        .disabled(self.auth_submit_busy())
                        .on_click(cx.listener(|this, _, _, cx| this.request_qr_login(cx))),
                )
            },
        )
        .when(show_code, |this| {
            this.child(
                div()
                    .mt_2()
                    .font_semibold()
                    .text_sm()
                    .child(tr(keys::Q_CHATLIST_CODE)),
            )
            .child(
                Textarea::new(&self.auth_ui.code_input)
                    .aria_label(tr(keys::Q_CHATLIST_SIGN_IN_CODE))
                    .h(px(40.)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("submit-code")
                            .label(tr(keys::Q_CHATLIST_SUBMIT_CODE))
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_code(window, cx);
                            })),
                    )
                    .child(
                        Button::new("resend-code")
                            .label(tr(keys::Q_CHATLIST_RESEND_CODE))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.resend_code(cx);
                            })),
                    ),
            )
        })
        .when(show_password, |this| {
            // Slice A10: password / recovery-code entry lives in
            // `ui/auth_recovery.rs` (kit-first, named module).
            this.child(self.auth_password_section(cx))
        })
        .when(show_qr, |this| {
            // Slice A1: the QR payload rides on the auth state (envelope.rs
            // carries `link` through); rendered here, never logged.
            let link = match self.current_auth() {
                AuthorizationState::WaitOtherDeviceConfirmation { link } => link,
                _ => String::new(),
            };
            let qr: AnyElement = match self.qr_login_image(&link) {
                Some(image) => img(ImageSource::from(image))
                    .w(px(200.))
                    .h(px(200.))
                    .aspect_ratio(px(200.) / px(200.))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                None => div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_CHATLIST_WAITING_FOR_THE_QR_PAYLOAD))
                    .into_any_element(),
            };
            this.child(
                div()
                    .mt_2()
                    .font_semibold()
                    .text_sm()
                    .child(tr(keys::Q_CHATLIST_QR_CODE)),
            )
            .child(div().mt_1().child(qr))
            .child(
                div()
                    .mt_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_CHATLIST_SCAN_WITH_A_LOGGED_IN)),
            )
        })
    }
}

/// Why the narrow list has no rows, as a mark under what it has.
fn empty_mark_under(top: Pixels, reason: SharedString, cx: &App) -> impl IntoElement {
    let tip = reason.clone();
    div()
        .absolute()
        .top(top + px(12.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .id("chat-list-empty-mark")
                .debug_selector(|| "chat-list-empty-mark".into())
                .role(gpui_kit::Role::Image)
                .aria_label(reason)
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(Icon::new(IconName::Inbox).text_color(cx.theme().muted_foreground)),
        )
}

/// The two fixed rows of the synthetic (no account) column.
#[inline(never)]
fn sidebar_synthetic_rows(list: Stateful<Div>, cx: &mut Context<QuillApp>) -> Stateful<Div> {
    list.child(static_chat_row(
        tr(keys::Q_CHATLIST_ADA_LOVELACE),
        tr(keys::Q_CHATLIST_MIXED_HEIGHT_HISTORY),
        true,
        cx,
    ))
    .child(static_chat_row(
        tr(keys::Q_CHATLIST_RTL_EMOJI_SAMPLES),
        "שלום 👨‍👩‍👧‍👦",
        false,
        cx,
    ))
}
