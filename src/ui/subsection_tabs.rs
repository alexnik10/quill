//! Subsection tabs — Telegram Desktop's topic tabs for bots with topics and
//! forums with tabs (`history_view_subsection_tabs.cpp`,
//! `subsection_tabs_slider.cpp`, `chat.style` `chatTabs*`).
//!
//! Three layouts, cycled by the toggle at the strip's start
//! (Top → Bottom → Left, saved per chat):
//! - Top: a horizontal strip under the chat header;
//! - Bottom: the same strip just above the composer;
//! - Left: a narrow column of round topic icons with wrapped names.
//!
//! "All" (the whole chat) comes first, then the topics in topic order.
//! Clicking a tab opens that topic through the existing topic path;
//! right-clicking one opens the topic's actions.
#![deny(clippy::indexing_slicing)]

use super::GroupConfirmAction;
use super::app::QuillApp;
use super::chat_theme::{accent, accent_strong, text_on_fill};
use super::folder_tabs_fit::{RevealKey, needs_reveal};
use super::history_state::Follow;
use super::pressable::PressableDiv;
use super::subsection_tabs_fit::{LABEL_MAX_WIDTH, label_may_be_cut, selected_child};
use crate::ui::chrome::bars::BarLine;
use crate::ui::line_room::LineRoom;
use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::ids::TopicId;
use quill::lang::{keys, tr, tr_with};
use quill::state::TopicBadge;
use quill::subsection_tabs::SubsectionTabsMode;
use quill::telegram::envelope::ForumTopic;

/// `chatTabsSlider.height` / `chatTabsToggle.height`.
const STRIP_HEIGHT: f32 = 36.;
/// `chatTabsToggle.width` is 64px in Telegram Desktop; the icon sits
/// centered, so a tighter hit target keeps the same look.
const TOGGLE_WIDTH: f32 = 48.;
/// `chatTabsVertical.width` (64px) plus breathing room for the bar.
const COLUMN_WIDTH: f32 = 68.;
/// `chatTabsVertical.userpicSize`.
const ICON_SIZE: f32 = 28.;
/// `chatTabsVertical.nameWidth`.
const NAME_WIDTH: f32 = 54.;
/// `chatTabsOutline*.stroke` 8px drawn half outside → a 4px visible bar.
const BAR_STROKE: f32 = 4.;

/// What the tabs need from the session, snapshotted once per render.
pub(super) struct TabsSnapshot {
    pub chat_id: ChatId,
    pub mode: SubsectionTabsMode,
    /// The open topic; `None` = "All".
    pub active: Option<i32>,
    pub topics: Vec<ForumTopic>,
    /// A bot chat (no close/reopen; delete only when users create topics).
    pub bot: Option<quill::state::BotTopics>,
    /// Each topic's badge (`Session::topic_badge`), by topic id.
    pub badges: std::collections::HashMap<i32, TopicBadge>,
    pub direct: Option<super::direct_messages_tabs::DirectTabs>,
}

/// Which tab a click or menu targets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tab {
    All,
    Topic(i32),
    /// A conversation in a channel's direct messages.
    Direct(i64),
}

impl QuillApp {
    /// The open chat's tabs, when `SubsectionTabs::UsedFor` holds.
    pub(super) fn subsection_tabs_snapshot(&self) -> Option<TabsSnapshot> {
        let session = self.session()?;
        let chat_id = session.open_chat_id()?;
        if let Some(direct) = super::direct_messages_tabs::DirectTabs::of(session, chat_id) {
            return Some(TabsSnapshot {
                chat_id,
                mode: session.subsection_tabs_mode(chat_id),
                active: None,
                topics: Vec::new(),
                bot: None,
                badges: Default::default(),
                direct: Some(direct),
            });
        }
        if !session.subsection_tabs_used_for(chat_id) {
            return None;
        }
        Some(TabsSnapshot {
            chat_id,
            mode: session.subsection_tabs_mode(chat_id),
            active: session.open_forum_topic(),
            topics: session
                .ordered_forum_topics(chat_id)
                .into_iter()
                .filter(|t| !t.is_hidden)
                .collect(),
            bot: session.bot_topics(chat_id),
            badges: session
                .ordered_forum_topics(chat_id)
                .iter()
                .map(|t| (t.forum_topic_id, session.topic_badge(chat_id, t)))
                .collect(),
            direct: None,
        })
    }

    /// Scrolls the selected tab into view when the selection (or the tab
    /// list's `extent` on screen) changes. A topic is known by its id, so a
    /// page of topics loaded at the end does not pull the reader back.
    fn reveal_selected_tab(&self, tabs: &TabsSnapshot, scroll: &ScrollHandle, extent: Pixels) {
        let topic_ids: Vec<i32> = tabs.topics.iter().map(|t| t.forum_topic_id).collect();
        let (at, selected, tab_count) = match &tabs.direct {
            Some(direct) => {
                let at = direct.selected_child();
                (at, at, direct.tabs.len())
            }
            None => {
                let id = usize::try_from(tabs.active.unwrap_or(0)).ok();
                (selected_child(tabs.active, &topic_ids), id, 0)
            }
        };
        let (Some(at), Some(selected)) = (at, selected) else {
            return;
        };
        let page = self
            .session()
            .filter(|_| tabs.direct.is_none())
            .and_then(|s| s.threads.forum_topics.more(tabs.chat_id.0).cursor());
        let follow = &self.history.subsection_tabs.follow;
        let key = RevealKey {
            selected,
            tab_count,
            strip_width: f32::from(extent) as i32,
        };
        let last = self.chat_ui.tabs_revealed.get();
        if needs_reveal(last, key) {
            self.chat_ui.tabs_revealed.set(Some(key));
            // The reveal asked before the first layout was done by that
            // layout: asking again here would undo the reader's scroll.
            let first_layout = last
                == Some(RevealKey {
                    strip_width: 0,
                    ..key
                });
            if !first_layout {
                scroll.scroll_to_item(at);
            }
            // A resize alone does not take a reader back to following.
            if last.is_none_or(|last| last.selected != key.selected) {
                follow.set(Follow::Kept(page));
            }
        } else if follow.get().page_landed(page) {
            follow.set(Follow::Kept(page));
            scroll.scroll_to_item(at);
        }
    }

    /// The horizontal strip for `at` (Top or Bottom), if the open chat
    /// uses tabs in that layout.
    pub(super) fn subsection_tabs_strip(
        &self,
        at: SubsectionTabsMode,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tabs = self.subsection_tabs_snapshot().filter(|t| t.mode == at)?;
        let bottom = at == SubsectionTabsMode::Bottom;
        // A selected topic (keyboard, link or the topic list) is scrolled
        // into view once per change; the user's own scrolling stays put.
        // A vertical wheel already scrolls this horizontal strip: GPUI maps
        // it to x on a div that only scrolls along x.
        let scroll = self.history.subsection_tabs.strip.clone();
        self.reveal_selected_tab(&tabs, &scroll, scroll.bounds().size.width);
        let follow = self.history.subsection_tabs.follow.clone();
        let mut row = div()
            .id("subsection-tabs-scroll")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .on_scroll(move |_, _, _| follow.set(Follow::Left))
            .child(self.horizontal_tab(&tabs, Tab::All, cx));
        for tab in tab_list(&tabs) {
            row = row.child(self.horizontal_tab(&tabs, tab, cx));
        }
        if tabs.direct.is_none() {
            row =
                row.children(self.forum_topics_tail(tabs.chat_id, gpui_kit::Axis::Horizontal, cx));
        }
        let row = self.direct_tabs_paging(&tabs, row, false, cx);
        Some(
            div()
                .id(if bottom {
                    "subsection-tabs-bottom"
                } else {
                    "subsection-tabs-top"
                })
                .flex()
                .flex_none()
                .items_center()
                .w_full()
                .h(px(STRIP_HEIGHT))
                .bg(cx.theme().background)
                .map(|this| {
                    if bottom {
                        self.strip_frame(this.bg(transparent_black()), BarLine::Over, cx)
                    } else {
                        self.bar_frame(this, BarLine::Under, cx)
                    }
                })
                .role(Role::TabList)
                .aria_label(tr(keys::Q_MISC_TOPICS))
                .child(self.tabs_toggle(&tabs, cx))
                .child(row)
                .into_any_element(),
        )
    }

    /// How much of the pane's left the tab column takes when it is a card
    /// (Floating): the pills centre in the rest.
    pub(super) fn left_tabs_reserved(&self) -> f32 {
        let Some(gutter) = self.card_gutter() else {
            return 0.;
        };
        self.subsection_tabs_snapshot()
            .filter(|t| t.mode == SubsectionTabsMode::Left)
            .map_or(0., |_| COLUMN_WIDTH + gutter)
    }

    /// The Left layout's column, if the open chat uses it.
    pub(super) fn subsection_tabs_column(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tabs = self
            .subsection_tabs_snapshot()
            .filter(|t| t.mode == SubsectionTabsMode::Left)?;
        let follow = self.history.subsection_tabs.follow.clone();
        let mut list = div()
            .id("subsection-tabs-column-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.history.subsection_tabs.column)
            .on_scroll(move |_, _, _| follow.set(Follow::Left))
            .child(self.vertical_tab(&tabs, Tab::All, cx));
        for tab in tab_list(&tabs) {
            list = list.child(self.vertical_tab(&tabs, tab, cx));
        }
        if tabs.direct.is_none() {
            list =
                list.children(self.forum_topics_tail(tabs.chat_id, gpui_kit::Axis::Vertical, cx));
        }
        // The open topic is brought into view once per change, as on the
        // strip.
        let scroll = &self.history.subsection_tabs.column;
        self.reveal_selected_tab(&tabs, scroll, scroll.bounds().size.height);
        let list = self.direct_tabs_paging(&tabs, list, true, cx);
        Some(
            div()
                .id("subsection-tabs-left")
                .flex()
                .flex_col()
                .flex_none()
                .w(px(COLUMN_WIDTH))
                .h_full()
                .min_h_0()
                .map(|this| self.tab_column_frame(this, cx))
                .role(Role::TabList)
                .aria_label(tr(keys::Q_MISC_TOPICS))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_center()
                        .w_full()
                        .h(px(STRIP_HEIGHT))
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(self.tabs_toggle(&tabs, cx)),
                )
                .child(list)
                .into_any_element(),
        )
    }

    /// The layout toggle (`chatTabsToggle`): its glyph shows the current
    /// layout; a click moves to the next one.
    fn tabs_toggle(&self, tabs: &TabsSnapshot, cx: &mut Context<Self>) -> impl IntoElement {
        let chat_id = tabs.chat_id;
        let icon = match tabs.mode {
            SubsectionTabsMode::Top => IconName::PanelTop,
            SubsectionTabsMode::Bottom => IconName::PanelBottom,
            SubsectionTabsMode::Left => IconName::PanelLeft,
        };
        div()
            .id("subsection-tabs-toggle")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(TOGGLE_WIDTH))
            .h(px(STRIP_HEIGHT))
            .cursor_pointer()
            .text_color(cx.theme().muted_foreground)
            .hover(|s| s.text_color(cx.theme().foreground))
            .role(Role::Button)
            .aria_label(tr(keys::Q_MISC_CHANGE_TAB_LAYOUT))
            .tab_index(0)
            .tooltip(|window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tr(keys::Q_MISC_CHANGE_TAB_LAYOUT))
                    .build(window, cx)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cycle_subsection_tabs_ui(chat_id, cx);
            }))
            .child(Icon::new(icon).size(px(20.)))
    }

    /// One horizontal tab: label, unread pill, accent underline when active.
    fn horizontal_tab(&self, tabs: &TabsSnapshot, tab: Tab, cx: &mut Context<Self>) -> AnyElement {
        let (label, unread, muted) = tab_label(self.session(), tabs, tab);
        let active = is_active(tabs, tab);
        let text = if active {
            Hsla::from(accent())
        } else {
            cx.theme().muted_foreground
        };
        let element = div()
            .id(tab_element_id("subsection-tab", tab))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h_full()
            .px(px(10.))
            .cursor_pointer()
            .pressable(cx.theme())
            .role(Role::Tab)
            .aria_selected(active)
            .aria_label(label.clone())
            .tab_index(0)
            .text_sm()
            .font_semibold()
            .text_color(text)
            .on_click(cx.listener(move |this, _, _, cx| this.select_subsection_tab(tab, cx)))
            .when_some(self.direct_tab_userpic(tabs, tab, 18.), |this, userpic| {
                this.child(userpic)
            })
            .child({
                let tip = label_may_be_cut(&label).then(|| SharedString::from(label.clone()));
                div()
                    .id(tab_element_id("subsection-tab-label", tab))
                    .max_w(px(LABEL_MAX_WIDTH))
                    .whitespace_nowrap()
                    .truncate()
                    .child(label)
                    .when_some(tip, |this, tip| {
                        this.tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                    })
            })
            .when(unread != TopicBadge::None, |this| {
                this.child(badge_pill(unread, muted, cx))
            })
            .when(active, |this| {
                this.child(
                    div()
                        .absolute()
                        .left(px(6.))
                        .right(px(6.))
                        .bottom_0()
                        .h(px(3.))
                        .rounded_t(px(2.))
                        .bg(accent()),
                )
            });
        self.with_topic_menu(tabs, tab, element, cx)
    }

    /// One Left-layout item: round icon with the unread badge on its
    /// corner, the name wrapped below (≤ 3 lines), a bar when active.
    fn vertical_tab(&self, tabs: &TabsSnapshot, tab: Tab, cx: &mut Context<Self>) -> AnyElement {
        let (label, unread, muted) = tab_label(self.session(), tabs, tab);
        let active = is_active(tabs, tab);
        let text = if active {
            Hsla::from(accent())
        } else {
            cx.theme().muted_foreground
        };
        let icon = match tab {
            Tab::All => div()
                .size(px(ICON_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .text_color(text)
                .child(Icon::new(IconName::MessagesSquare).size(px(22.)))
                .into_any_element(),
            Tab::Topic(id) => tabs
                .topics
                .iter()
                .find(|t| t.forum_topic_id == id)
                .map(|t| topic_icon(t, ICON_SIZE, cx))
                .unwrap_or_else(|| div().size(px(ICON_SIZE)).into_any_element()),
            Tab::Direct(_) => self
                .direct_tab_userpic(tabs, tab, ICON_SIZE)
                .unwrap_or_else(|| div().size(px(ICON_SIZE)).into_any_element()),
        };
        let element = div()
            .id(tab_element_id("subsection-vtab", tab))
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .w_full()
            .pt(px(8.))
            .pb(px(6.))
            .gap(px(4.))
            .cursor_pointer()
            .pressable(cx.theme())
            .role(Role::Tab)
            .aria_selected(active)
            .aria_label(label.clone())
            .tab_index(0)
            .on_click(cx.listener(move |this, _, _, cx| this.select_subsection_tab(tab, cx)))
            .child(
                div()
                    .relative()
                    .child(icon)
                    .when(unread != TopicBadge::None, |this| {
                        this.child(
                            div()
                                .absolute()
                                .top(px(-6.))
                                .left(px(ICON_SIZE - 12.))
                                .child(badge_pill(unread, muted, cx)),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(NAME_WIDTH))
                    .text_size(px(10.))
                    .line_height(px(12.))
                    .text_center()
                    .line_clamp(3)
                    .line_room(10., Some(12.))
                    .text_ellipsis()
                    .text_color(text)
                    .child(label),
            )
            .when(active, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(8.))
                        .bottom(px(8.))
                        .w(px(BAR_STROKE))
                        .rounded_r(px(BAR_STROKE / 2.))
                        .bg(accent()),
                )
            });
        self.with_topic_menu(tabs, tab, element, cx)
    }

    /// Right-click a topic tab: the topic's dialog-entry actions
    /// (`Window::FillDialogsEntryMenu`, section `SubsectionTabsMenu`) —
    /// mark as read, pin/unpin, mute/unmute, close/reopen (forums), delete
    /// where permitted. "All" has no menu.
    fn with_topic_menu(
        &self,
        tabs: &TabsSnapshot,
        tab: Tab,
        element: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Tab::Direct(topic_id) = tab {
            return self.with_direct_menu(tabs.chat_id, topic_id, element, cx);
        }
        let Tab::Topic(topic_id) = tab else {
            return element.into_any_element();
        };
        let Some(topic) = tabs.topics.iter().find(|t| t.forum_topic_id == topic_id) else {
            return element.into_any_element();
        };
        let chat_id = tabs.chat_id;
        let unread = topic.last_message_id != 0
            && tabs
                .badges
                .get(&topic_id)
                .copied()
                .unwrap_or(TopicBadge::None)
                != TopicBadge::None;
        let pinned = topic.is_pinned;
        let muted = self
            .session()
            .is_some_and(|s| s.effective_forum_topic_muted(chat_id, topic));
        let closed = topic.is_closed;
        let general = topic.is_general;
        let (can_close, can_delete) = match tabs.bot {
            Some(bot) => (false, bot.allows_users_to_create_topics),
            None => {
                let manage = self
                    .session()
                    .is_some_and(|s| s.chat_can_manage_topics(chat_id));
                (manage && !general, manage && !general)
            }
        };
        let can_pin = tabs.bot.is_some()
            || self
                .session()
                .is_some_and(|s| s.chat_can_manage_topics(chat_id));
        let owner = cx.entity().downgrade();
        let extras = self.topic_extras(chat_id, topic);
        element
            .context_menu(move |menu, _, _| {
                let extras_owner = owner.clone();
                let act = |action: TopicMenuAction| {
                    let owner = owner.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = owner.update(cx, |this, cx| {
                            this.subsection_topic_action(chat_id, topic_id, action, cx);
                        });
                    }
                };
                let mut menu = menu;
                menu = menu.item(
                    PopupMenuItem::new(tr(keys::Q_MISC_TOPIC_INFO))
                        .icon(IconName::Info)
                        .on_click(act(TopicMenuAction::Info)),
                );
                if unread {
                    menu = menu.item(
                        PopupMenuItem::new(tr(keys::CONTEXT_MARK_READ))
                            .icon(IconName::CheckCheck)
                            .on_click(act(TopicMenuAction::MarkRead)),
                    );
                }
                if can_pin {
                    menu = menu.item(
                        PopupMenuItem::new(if pinned {
                            tr(keys::Q_MISC_UNPIN)
                        } else {
                            tr(keys::CONTEXT_PIN_MSG)
                        })
                        .icon(if pinned {
                            IconName::PinOff
                        } else {
                            IconName::Pin
                        })
                        .on_click(act(if pinned {
                            TopicMenuAction::Unpin
                        } else {
                            TopicMenuAction::Pin
                        })),
                    );
                }
                menu = menu.item(
                    PopupMenuItem::new(if muted {
                        tr(keys::Q_MISC_UNMUTE)
                    } else {
                        tr(keys::Q_MISC_MUTE)
                    })
                    .icon(if muted {
                        IconName::Bell
                    } else {
                        IconName::BellOff
                    })
                    .on_click(act(if muted {
                        TopicMenuAction::Unmute
                    } else {
                        TopicMenuAction::Mute
                    })),
                );
                menu = menu.item(
                    PopupMenuItem::new(tr(keys::Q_PREFS_NOTIFICATIONS_ELLIPSIS))
                        .icon(IconName::Bell)
                        .on_click(act(TopicMenuAction::Notifications)),
                );
                if can_close {
                    menu = menu.item(
                        PopupMenuItem::new(if closed {
                            tr(keys::Q_MISC_REOPEN_TOPIC)
                        } else {
                            tr(keys::Q_MISC_CLOSE_TOPIC)
                        })
                        .icon(IconName::Lock)
                        .on_click(act(if closed {
                            TopicMenuAction::Reopen
                        } else {
                            TopicMenuAction::Close
                        })),
                    );
                }
                if extras.any() {
                    menu = menu.separator();
                    menu = super::forum_extras::add_topic_extras(
                        menu,
                        extras,
                        extras_owner,
                        chat_id,
                        topic_id,
                    );
                }
                if can_delete {
                    menu = menu.separator().item(
                        PopupMenuItem::new(tr(keys::BOX_DELETE))
                            .icon(IconName::Trash)
                            .on_click(act(TopicMenuAction::Delete)),
                    );
                }
                menu
            })
            .occlude(true)
            .into_any_element()
    }

    pub(super) fn select_subsection_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let direct_chat = self.session().and_then(|s| {
            s.open_chat_id()
                .filter(|chat| s.is_direct_messages_admin(*chat))
        });
        if let Some(chat_id) = direct_chat {
            let topic = match tab {
                Tab::Direct(id) => Some(id),
                _ => None,
            };
            self.select_direct_topic_ui(chat_id, topic, cx);
            return;
        }
        match tab {
            Tab::Direct(_) => {}
            Tab::All => {
                if self
                    .session()
                    .is_some_and(|s| s.open_forum_topic().is_some())
                {
                    self.deselect_topic_ui(cx);
                }
            }
            Tab::Topic(id) => {
                if self.session().and_then(|s| s.open_forum_topic()) != Some(id) {
                    self.select_topic_ui(id, cx);
                }
            }
        }
    }

    fn cycle_subsection_tabs_ui(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.cycle_subsection_tabs_mode(chat_id);
        } else if let Some(session) = self.demo_session.as_mut() {
            session.cycle_subsection_tabs_mode(chat_id);
        }
        cx.notify();
    }

    pub(super) fn subsection_topic_action(
        &mut self,
        chat_id: ChatId,
        topic_id: i32,
        action: TopicMenuAction,
        cx: &mut Context<Self>,
    ) {
        use super::ForumTopicAction;
        let forum = match action {
            TopicMenuAction::Pin => Some(ForumTopicAction::Pin),
            TopicMenuAction::Unpin => Some(ForumTopicAction::Unpin),
            TopicMenuAction::Close => Some(ForumTopicAction::Close),
            TopicMenuAction::Reopen => Some(ForumTopicAction::Reopen),
            _ => None,
        };
        if let Some(forum) = forum {
            self.forum_topic_action(chat_id, topic_id, forum, cx);
            return;
        }
        if action == TopicMenuAction::Info {
            if self.hold_move(
                MoveTo::Topic(chat_id, TopicId::forum(topic_id)),
                cx,
                move |this, _, cx| this.subsection_topic_action(chat_id, topic_id, action, cx),
            ) {
                return;
            }
            if self.session().and_then(|s| s.open_forum_topic()) != Some(topic_id) {
                self.select_topic_ui(topic_id, cx);
            }
            // The card is the topic's: take the new topic's `ChatUi` first,
            // so the next frame's sync does not drop the card with the old.
            self.sync_chat_ui(cx);
            self.chat_ui.info_card.open_topic();
            cx.notify();
            return;
        }
        if action == TopicMenuAction::Delete {
            self.open_group_confirm(
                GroupConfirmAction::DeleteForumTopic {
                    chat_id,
                    forum_topic_id: topic_id,
                },
                cx,
            );
            return;
        }
        match action {
            TopicMenuAction::Notifications => {
                self.open_mute_menu_for_topic(chat_id, topic_id, cx);
                return;
            }
            TopicMenuAction::Mute => {
                self.apply_forum_topic_mute(
                    chat_id,
                    topic_id,
                    quill::telegram::envelope::MUTE_FOREVER,
                    cx,
                );
                return;
            }
            TopicMenuAction::Unmute => {
                self.apply_forum_topic_mute(chat_id, topic_id, 0, cx);
                return;
            }
            _ => {}
        }
        let Some(live) = self.live.as_mut() else {
            self.set_note(StatusNote::info(tr(
                keys::Q_MISC_TOPICS_NEED_A_LIVE_CONNECTION,
            )));
            cx.notify();
            return;
        };
        let result = match action {
            TopicMenuAction::MarkRead => live.driver.mark_forum_topic_read(chat_id, topic_id),
            _ => Ok(None),
        };
        if result.is_err() {
            self.set_note(StatusNote::error(tr(keys::Q_MISC_COULD_NOT_UPDATE_TOPIC)));
        }
        cx.notify();
    }
}

/// The Left layout: the tab column beside the history (or the history
/// alone when the chat doesn't use the Left layout).
pub(super) fn with_left_column(
    column: Option<AnyElement>,
    gutter: Pixels,
    history: AnyElement,
) -> AnyElement {
    // Floating: the column is a card a gutter in from the pane's edges.
    let column = column.map(|column| {
        if gutter > px(0.) {
            div()
                .flex()
                .flex_none()
                .pl(gutter)
                .py(gutter)
                .child(column)
                .into_any_element()
        } else {
            column
        }
    });
    match column {
        None => history,
        Some(column) => div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(column)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(history),
            )
            .into_any_element(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TopicMenuAction {
    Info,
    MarkRead,
    Pin,
    Unpin,
    Mute,
    Unmute,
    Notifications,
    Close,
    Reopen,
    Delete,
}

fn is_active(tabs: &TabsSnapshot, tab: Tab) -> bool {
    if let Some(direct) = &tabs.direct {
        return match tab {
            Tab::Direct(id) => direct.active == Some(id),
            Tab::All => direct.active.is_none(),
            Tab::Topic(_) => false,
        };
    }
    match tab {
        Tab::All => tabs.active.is_none(),
        Tab::Topic(id) => tabs.active == Some(id),
        Tab::Direct(_) => false,
    }
}

fn tab_list(tabs: &TabsSnapshot) -> Vec<Tab> {
    match &tabs.direct {
        Some(direct) => direct.tabs.iter().map(|t| Tab::Direct(t.id)).collect(),
        None => tabs
            .topics
            .iter()
            .map(|t| Tab::Topic(t.forum_topic_id))
            .collect(),
    }
}

/// `(label, badge, muted)` for a tab.
fn tab_label(
    session: Option<&quill::state::Session>,
    tabs: &TabsSnapshot,
    tab: Tab,
) -> (String, TopicBadge, bool) {
    match tab {
        Tab::All => (tr(keys::Q_MISC_ALL).to_string(), TopicBadge::None, false),
        Tab::Direct(id) => tabs
            .direct
            .as_ref()
            .and_then(|direct| direct.tabs.iter().find(|t| t.id == id))
            .map(|t| (t.short_name.clone(), t.badge, false))
            .unwrap_or_else(|| (String::new(), TopicBadge::None, false)),
        Tab::Topic(id) => tabs
            .topics
            .iter()
            .find(|t| t.forum_topic_id == id)
            .map(|t| {
                let name = if t.name.is_empty() {
                    tr_with(keys::Q_MISC_TOPIC, &[("id", &id.to_string())])
                } else {
                    t.name.clone()
                };
                let badge = tabs.badges.get(&id).copied().unwrap_or(TopicBadge::None);
                let muted = session.map_or_else(
                    || t.notification_settings.is_muted(),
                    |s| s.effective_forum_topic_muted(tabs.chat_id, t),
                );
                (name, badge, muted)
            })
            .unwrap_or_else(|| {
                (
                    tr_with(keys::Q_MISC_TOPIC, &[("id", &id.to_string())]),
                    TopicBadge::None,
                    false,
                )
            }),
    }
}

fn tab_element_id(prefix: &'static str, tab: Tab) -> ElementId {
    match tab {
        Tab::All => ElementId::from(SharedString::from(format!("{prefix}-all"))),
        Tab::Topic(id) => ElementId::from((prefix, id as u64)),
        Tab::Direct(id) => ElementId::from((prefix, id as u64)),
    }
}

/// A tab's unread mark: the counter, or a small dot when the count isn't
/// known (`TopicBadge::Dot`).
pub(super) fn badge_pill(badge: TopicBadge, muted: bool, cx: &App) -> AnyElement {
    match badge {
        TopicBadge::Count(count) => count_pill(count, muted, cx).into_any_element(),
        TopicBadge::Dot => {
            let bg = if muted {
                cx.theme().muted_foreground.opacity(0.55)
            } else {
                Hsla::from(accent_strong())
            };
            div()
                .flex_none()
                .size(px(9.))
                .rounded_full()
                .bg(bg)
                .into_any_element()
        }
        TopicBadge::None => div().into_any_element(),
    }
}

/// The unread counter (`chatTabs` badges): accent, or muted gray for a
/// muted topic.
fn count_pill(count: i32, muted: bool, cx: &App) -> impl IntoElement {
    let bg = if muted {
        cx.theme().muted_foreground.opacity(0.55)
    } else {
        Hsla::from(accent_strong())
    };
    div()
        .flex_none()
        .h(px(18.))
        .min_w(px(18.))
        .px(px(5.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .text_color(text_on_fill())
        .text_size(px(11.))
        .font_semibold()
        .child(super::chat_row::compact_count(count))
}

/// The topic's icon in a `size` box: its custom emoji (`icon`, decoded at
/// that size) on its own once loaded, as tdesktop's
/// `ForumTopic::paintUserpic` draws it with no circle under it; else
/// [`topic_icon`].
pub(super) fn topic_icon_or_emoji(
    topic: &ForumTopic,
    size: f32,
    icon: Option<ImageSource>,
    cx: &App,
) -> AnyElement {
    match icon {
        Some(icon) => img(icon)
            .id(("topic-row-icon", topic.forum_topic_id as u64))
            .size(px(size))
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => topic_icon(topic, size, cx),
    }
}

/// The round topic icon: `forumTopicIcon.color` with the name's first
/// letter (Telegram Desktop's `TopicIconEmojiEntity`); the General topic
/// gets a muted "#". [`topic_icon_or_emoji`] draws a custom-emoji icon.
pub(super) fn topic_icon(topic: &ForumTopic, size: f32, cx: &App) -> AnyElement {
    if topic.is_general {
        return div()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(size * 0.7))
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child("#")
            .into_any_element();
    }
    let color: Hsla = if topic.icon_color > 0 {
        rgb(topic.icon_color as u32).into()
    } else {
        accent().into()
    };
    let letter: String = topic
        .name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "#".to_string());
    div()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color)
        .text_color(gpui_kit::white())
        .text_size(px(size * 0.5))
        .font_semibold()
        .child(letter)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Tab, TabsSnapshot, is_active, tab_label};
    use quill::ids::ChatId;
    use quill::subsection_tabs::SubsectionTabsMode;

    fn snapshot(active: Option<i32>) -> TabsSnapshot {
        TabsSnapshot {
            chat_id: ChatId(21),
            mode: SubsectionTabsMode::Top,
            active,
            topics: Vec::new(),
            bot: None,
            badges: Default::default(),
            direct: None,
        }
    }

    #[test]
    fn all_is_active_without_a_topic() {
        assert!(is_active(&snapshot(None), Tab::All));
        assert!(!is_active(&snapshot(Some(3)), Tab::All));
        assert!(is_active(&snapshot(Some(3)), Tab::Topic(3)));
        assert_eq!(tab_label(None, &snapshot(None), Tab::All).0, "All");
    }
}
