//! Trackpad swipes over the history, the chat list and the forum column,
//! the UI half (`quill::section_swipe`; tdesktop
//! `HistoryInner::setupSwipeReplyAndBack`, `Dialogs::Widget::setupSwipeBack`
//! and `Ui::Controls::SetupSwipeBack`).
//!
//! A capture-phase wheel listener over each surface feeds precise scrolls
//! to its machine. Over the history, fingers moving left slide the message
//! and reply to it, and fingers moving right go back. Over the chat list
//! they change the folder, leave the archive or open the main menu.
#![deny(clippy::indexing_slicing)]

use super::app::{ChatListFilter, QuillApp};
use super::chat_list_state::SidebarTab;
use super::chat_row::ChatListItem;
use super::history_state::ForumPeek;
use super::service_row::is_service_row;
use super::shortcut_pack::near_folder;
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::chat_swipe::{Phase, SwipeAction};
use quill::clock::Instant;
use quill::ids::{ChatId, MessageId};
use quill::section_swipe::{Direction, Look, Offer, SectionSwipe, Shown};
use quill::state::ForumColumn;

/// tdesktop's 150 px `swipeBackSize` box less a quarter on each side.
const CIRCLE: f32 = 75.;
/// The share of the circle past the edge: just outside at the start
/// (`kMaxOuterOffset`), half in at the threshold (`kMaxInnerOffset`).
const HIDDEN_START: f32 = 1.1;
const HIDDEN_ARMED: f32 = 0.5;
/// The reply icon the sliding message uncovers.
const REPLY_CIRCLE: f32 = 32.;

/// Where a swipe happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SwipeSurface {
    History,
    ChatList,
    ForumColumn,
}

/// What letting go of a swipe does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SwipeTarget {
    /// Reply to `message`, sliding the row that starts with `row`.
    Reply {
        chat: ChatId,
        row: MessageId,
        message: MessageId,
    },
    /// Back from the conversation (`showBackFromStack`).
    Back,
    MainMenu,
    /// Out of the archive, a community or the unread filter.
    LeaveFilter,
    Folder(Option<i32>),
    /// From a forum's topics to the chats.
    LeaveForum {
        forum: ChatId,
        peek: bool,
    },
}

/// The swipe of one surface. The history's belongs to the chat shown
/// (`ChatUi`), the list's to the account's chat list.
#[derive(Default)]
pub(super) struct SwipeUi {
    machine: SectionSwipe<SwipeTarget>,
    epoch: Option<Instant>,
}

impl SwipeUi {
    /// Milliseconds since the first call, `at` being the executor's clock.
    fn now(&mut self, at: Instant) -> u64 {
        let epoch = *self.epoch.get_or_insert(at);
        at.saturating_duration_since(epoch).as_millis() as u64
    }

    /// Put a pull, or one springing back, in its place at once and run
    /// nothing. Returns whether one was on screen.
    fn settle(&mut self, at: Instant) -> bool {
        let drawn = self.shown(at).is_some();
        let now = self.now(at);
        self.machine.cancel(now);
        self.machine.skip_spring();
        drawn
    }

    fn animating(&self, at: Instant) -> bool {
        self.epoch.is_some_and(|epoch| {
            let gone = at.saturating_duration_since(epoch);
            self.machine.animating(gone.as_millis() as u64)
        })
    }

    /// What is drawn at `at`.
    fn shown(&self, at: Instant) -> Option<Shown<SwipeTarget>> {
        let gone = at.saturating_duration_since(self.epoch?);
        self.machine.shown(gone.as_millis() as u64)
    }
}

fn arrow(target: SwipeTarget) -> Option<Offer<SwipeTarget>> {
    Some(Offer {
        target,
        look: Look::Arrow,
    })
}

impl QuillApp {
    fn swipe_ui(&self, surface: SwipeSurface) -> &SwipeUi {
        match surface {
            SwipeSurface::History => &self.chat_ui.section_swipe,
            SwipeSurface::ChatList => &self.chat_list.section_swipe,
            SwipeSurface::ForumColumn => &self.chat_list.forum_swipe,
        }
    }

    fn swipe_ui_mut(&mut self, surface: SwipeSurface) -> &mut SwipeUi {
        match surface {
            SwipeSurface::History => &mut self.chat_ui.section_swipe,
            SwipeSurface::ChatList => &mut self.chat_list.section_swipe,
            SwipeSurface::ForumColumn => &mut self.chat_list.forum_swipe,
        }
    }

    /// Forget every swipe and spring-back, running nothing.
    pub(super) fn drop_section_swipes(&mut self) {
        self.chat_ui.section_swipe = SwipeUi::default();
        self.chat_list.section_swipe = SwipeUi::default();
        self.chat_list.forum_swipe = SwipeUi::default();
    }

    /// Each window's frame: a window that lost focus may never see its
    /// gesture's end (Cmd+Tab, Alt+Tab, the system taking the touch), so
    /// its swipes end and run nothing. They do not spring back: nothing
    /// ticks behind another app, so what is pulled would stay so. A chat
    /// window swipes only over its history; the list and the forum column
    /// are the main window's.
    pub(super) fn cancel_unfocused_section_swipes(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if focused(window) {
            return;
        }
        let at = cx.background_executor().now();
        let surfaces: &[SwipeSurface] = if self.windows.scope.is_some() {
            &[SwipeSurface::History]
        } else {
            &[
                SwipeSurface::History,
                SwipeSurface::ChatList,
                SwipeSurface::ForumColumn,
            ]
        };
        for surface in surfaces {
            if self.swipe_ui_mut(*surface).settle(at) {
                self.notify_swipe(*surface, cx);
            }
        }
    }

    fn notify_swipe(&self, surface: SwipeSurface, cx: &mut Context<Self>) {
        match surface {
            SwipeSurface::History => self.notify_conversation(cx),
            SwipeSurface::ChatList => self.notify_sidebar(cx),
            SwipeSurface::ForumColumn => cx.notify(),
        }
    }

    /// The arrow of `surface`, laid over it. Its wheel listener
    /// (`section_swipe_listener`) goes under the list instead.
    pub(super) fn section_swipe_layer(
        &self,
        surface: SwipeSurface,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let at = cx.background_executor().now();
        if self.swipe_ui(surface).animating(at) {
            self.request_animation_tick(60, cx);
        }
        let arrow = self
            .swipe_ui(surface)
            .shown(at)
            .filter(|shown| matches!(shown.look, Look::Arrow))
            .map(swipe_arrow);
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .children(arrow)
            .into_any_element()
    }

    /// The wheel listener of `surface`. Painted before the list: a
    /// list's bounce takes scroll events in the capture phase and stops
    /// them there, the end of a gesture included, so a listener painted
    /// after it never lets go of a swipe.
    pub(super) fn section_swipe_listener(
        &self,
        surface: SwipeSurface,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let app = app.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let inside = hitbox.should_handle_scroll(window);
                    let consumed = app
                        .update(cx, |this, cx| {
                            this.section_swipe_wheel(surface, event, inside, window, cx)
                        })
                        .unwrap_or(false);
                    if consumed {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }

    /// One wheel event. Returns whether the list must not see it.
    fn section_swipe_wheel(
        &mut self,
        surface: SwipeSurface,
        event: &ScrollEvent,
        inside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Trackpads only: a mouse wheel has no gesture to follow.
        let ScrollDelta::Pixels(delta) = event.delta else {
            return false;
        };
        let at = cx.background_executor().now();
        let now = self.swipe_ui_mut(surface).now(at);
        if !inside || !focused(window) {
            // The pointer left, so the end will not come here
            // (`QEvent::Leave`); a window without the focus swipes not at
            // all, since its frames let go of a swipe at once.
            if self.swipe_ui_mut(surface).machine.cancel(now) {
                self.notify_swipe(surface, cx);
            }
            return false;
        }
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended => Phase::Ended,
            TouchPhase::Cancelled => Phase::Cancelled,
        };
        let mut machine = std::mem::take(&mut self.swipe_ui_mut(surface).machine);
        let fed = machine.feed(
            phase,
            f32::from(delta.x),
            f32::from(delta.y),
            now,
            |direction| self.swipe_offer(surface, direction, event.position, window, cx),
        );
        if super::motion::interface_animations_off() {
            machine.skip_spring();
        }
        self.swipe_ui_mut(surface).machine = machine;
        if fed.haptic {
            super::pull_next_ui::haptic();
        }
        if fed.redraw {
            self.notify_swipe(surface, cx);
        }
        if let Some(target) = fed.fire
            && !self.refused_while_locked()
        {
            self.run_swipe_target(target, window, cx);
        }
        fed.consumed
    }

    /// What a swipe starting here would do (`init` of the tdesktop
    /// handlers); `None` leaves the gesture to the list.
    fn swipe_offer(
        &self,
        surface: SwipeSurface,
        direction: Direction,
        position: Point<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Option<Offer<SwipeTarget>> {
        match surface {
            SwipeSurface::History => self.history_swipe_offer(direction, position, window),
            SwipeSurface::ChatList => self.list_swipe_offer(direction, position),
            SwipeSurface::ForumColumn => self.forum_swipe_offer(direction, window, cx),
        }
    }

    fn history_swipe_offer(
        &self,
        direction: Direction,
        position: Point<Pixels>,
        window: &Window,
    ) -> Option<Offer<SwipeTarget>> {
        // A message or text drag holds the pointer.
        if self.message_ui.selection_drag.is_some() {
            return None;
        }
        let session = self.session()?;
        let chat = session.open_chat_id()?;
        let row = self.history_row_at(position);
        let service = row
            .and_then(|row| row.first_message())
            .is_some_and(|message| is_service_row(&message.content));
        // The similar channels under the join notice scroll sideways.
        if service
            && session
                .similar_strip(chat)
                .is_some_and(|strip| strip.expanded)
        {
            return None;
        }
        if direction == Direction::Right {
            // A chat's own window has nothing behind it but a thread, or
            // the topics a narrow forum window hides behind a topic.
            return (self.windows.scope.is_none()
                || self.thread_active()
                || self.window_topic_back(window))
            .then(|| arrow(SwipeTarget::Back))
            .flatten();
        }
        if service || self.selecting_in(chat) {
            return None;
        }
        let row = row?;
        let first = row.first_id()?;
        // Over an album's tile the reply is to that message.
        let message = self
            .history
            .tile_hits
            .at(position)
            .and_then(|tile| row.message(tile))
            .or_else(|| row.first_message())?;
        if message.id.0 <= 0 || message.pending() || message.failed() {
            return None;
        }
        (self.swipe_can_reply_here(message.chat_id, message.id)
            || self.swipe_can_reply_elsewhere(message.chat_id, message.id))
        .then_some(Offer {
            target: SwipeTarget::Reply {
                chat: message.chat_id,
                row: first,
                message: message.id,
            },
            look: Look::Row,
        })
    }

    /// `CanSendReply`: the chat takes messages, and TDLib, when it has been
    /// asked about this one, allows a reply.
    fn swipe_can_reply_here(&self, chat: ChatId, message: MessageId) -> bool {
        self.open_chat_takes_messages()
            && self.session().is_some_and(|session| {
                session
                    .messages
                    .menu_actions
                    .get(chat, message)
                    .is_none_or(|actions| actions.can_be_replied)
            })
    }

    /// "Reply in Another Chat": the chat allows it, and TDLib, when it has
    /// been asked about this message, too (as in the message menu).
    fn swipe_can_reply_elsewhere(&self, chat: ChatId, message: MessageId) -> bool {
        self.reply_elsewhere_allowed(chat, message)
            && self.session().is_some_and(|session| {
                session
                    .messages
                    .menu_actions
                    .get(chat, message)
                    .is_none_or(|actions| actions.can_be_replied_in_another_chat)
            })
    }

    /// The message a reply swipe was let go on is still there: its chat
    /// open, its row shown, and it is not deleted.
    fn swipe_reply_still_shown(&self, chat: ChatId, row: MessageId, message: MessageId) -> bool {
        self.open_chat_id() == Some(chat)
            && self
                .session()
                .is_some_and(|session| !session.message_deleted(chat, message))
            && self
                .history
                .rows
                .iter()
                .any(|shown| shown.first_id() == Some(row) && shown.message(message).is_some())
    }

    /// A chat window of a forum, too narrow for the topics beside the
    /// conversation, shows a topic: back goes to the topics, as the topic
    /// strip's button does. (The main window decides in `step_back`.)
    fn window_topic_back(&self, window: &Window) -> bool {
        self.windows.scope.is_some()
            && self
                .session()
                .is_some_and(|session| session.open_forum_topic().is_some())
            && self.forum_column_layout(window) == ForumColumn::Replacing
    }

    /// A folder swipe let go on is still for the chats tab's plain list,
    /// and its folder still exists.
    fn swipe_folder_still_there(&self, folder: Option<i32>) -> bool {
        self.chat_list.tab == SidebarTab::Chats
            && self.chat_list.view.filter() == ChatListFilter::All
            && folder.is_none_or(|id| {
                self.session().is_some_and(|session| {
                    session
                        .chat_list
                        .folder_order()
                        .tabs()
                        .into_iter()
                        .any(|tab| tab.folder_id() == Some(id))
                })
            })
    }

    /// The history row painted under `position`.
    fn history_row_at(&self, position: Point<Pixels>) -> Option<&history_row::HistoryRow> {
        let rows = self.history.hit_rows.try_borrow().ok()?;
        let (index, _) = rows.iter().find(|(_, bounds)| bounds.contains(&position))?;
        self.history.rows.get(*index)
    }

    fn list_swipe_offer(
        &self,
        direction: Direction,
        position: Point<Pixels>,
    ) -> Option<Offer<SwipeTarget>> {
        if self.chat_list.tab != SidebarTab::Chats
            || self.chat_list.pin.held().is_some()
            || self.over_story_strip(position)
        {
            return None;
        }
        // With a quick action set, a row takes the left swipe
        // (`chat_swipe_ui`).
        let changes_folder = self.appearance.swipe_action == SwipeAction::Disabled;
        if self.chat_list.view.filter() != ChatListFilter::All {
            return (direction == Direction::Right)
                .then(|| arrow(SwipeTarget::LeaveFilter))
                .flatten();
        }
        match self.swipe_folder(direction == Direction::Left) {
            Some(folder) if changes_folder => arrow(SwipeTarget::Folder(folder)),
            None if direction == Direction::Right => arrow(SwipeTarget::MainMenu),
            _ => None,
        }
    }

    /// The folder tab beside the open one (`CheckAndJumpToNearChatsFilter`).
    fn swipe_folder(&self, forward: bool) -> Option<Option<i32>> {
        let tabs: Vec<Option<i32>> = self
            .session()?
            .chat_list
            .folder_order()
            .tabs()
            .into_iter()
            .map(quill::folder_order::FolderTab::folder_id)
            .collect();
        near_folder(&tabs, self.chat_list.view.folder(), forward)
    }

    /// The stories strip, the list's first row, scrolls sideways itself.
    fn over_story_strip(&self, position: Point<Pixels>) -> bool {
        let Some(strip @ ChatListItem::StoryStrip) = self.chat_list.items.first() else {
            return false;
        };
        let top = self.chat_list.scroll.bounds().top() + self.chat_list.scroll.offset().y;
        position.y < top + strip.height()
    }

    fn forum_swipe_offer(
        &self,
        direction: Direction,
        window: &Window,
        _: &App,
    ) -> Option<Offer<SwipeTarget>> {
        if direction == Direction::Left || self.windows.scope.is_some() {
            return None;
        }
        let forum = self.open_chat_id()?;
        // Beside the chat list the column hides nothing.
        (self.forum_column_layout(window) == ForumColumn::Replacing)
            .then(|| {
                arrow(SwipeTarget::LeaveForum {
                    forum,
                    peek: self.shell_layout().chat,
                })
            })
            .flatten()
    }

    fn run_swipe_target(
        &mut self,
        target: SwipeTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            SwipeTarget::Reply { chat, row, message } => {
                if !self.swipe_reply_still_shown(chat, row, message) {
                    return;
                }
                if self.swipe_can_reply_here(chat, message) {
                    self.begin_reply_from_message(chat, message, window, cx);
                } else if self.swipe_can_reply_elsewhere(chat, message) {
                    self.begin_reply_elsewhere(chat, message, window, cx);
                }
            }
            SwipeTarget::Back if self.thread_active() => self.leave_thread_view(window, cx),
            SwipeTarget::Back if self.windows.scope.is_none() => self.step_back(window, cx),
            SwipeTarget::Back => {
                if self.window_topic_back(window) {
                    self.deselect_topic_ui(cx);
                }
            }
            SwipeTarget::MainMenu => self.set_main_menu_open(true, window, cx),
            SwipeTarget::LeaveFilter => {
                let folder = self.chat_list.view.folder();
                self.set_chat_list_view(ChatListFilter::All, folder);
                cx.notify();
            }
            SwipeTarget::Folder(folder) => {
                if self.swipe_folder_still_there(folder) {
                    self.open_folder_tab(folder, cx);
                }
            }
            SwipeTarget::LeaveForum { forum, peek: true } => {
                self.history.forum_peek = ForumPeek::Chats { forum };
                cx.notify();
            }
            SwipeTarget::LeaveForum { .. } => self.back_to_chat_list(window, cx),
        }
    }

    /// The history row starting with `id`, slid aside by a reply swipe over
    /// the reply icon it uncovers.
    pub(super) fn swiped_history_row(
        &self,
        id: Option<MessageId>,
        row: AnyElement,
        cx: &App,
    ) -> AnyElement {
        let Some(shown) = self
            .chat_ui
            .section_swipe
            .shown(cx.background_executor().now())
            .filter(
                |shown| matches!(shown.target, SwipeTarget::Reply { row, .. } if Some(row) == id),
            )
        else {
            return row;
        };
        let size = REPLY_CIRCLE * (1. + shown.bounce);
        // The icon comes first, so it paints under the row and the row
        // uncovers it as it slides.
        div()
            .relative()
            .w_full()
            .child(
                div()
                    .debug_selector(|| "swipe-reply-circle".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px((REPLY_CIRCLE - size) / 2.))
                    .flex()
                    .items_center()
                    .child(
                        circle(size)
                            .opacity(shown.ratio)
                            .child(white_icon(IconName::Reply, 16.)),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "swipe-reply-row".into())
                    .relative()
                    .left(px(-shown.shift))
                    .w_full()
                    .child(row),
            )
            .into_any_element()
    }
}

/// The window has the focus (or a screenshot demo says to assume it).
fn focused(window: &Window) -> bool {
    window.is_window_active() || super::frame_clock::assume_active()
}

fn circle(size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .bg(hsla(0., 0., 0.2, 0.75))
        .flex()
        .items_center()
        .justify_center()
}

fn white_icon(icon: IconName, size: f32) -> Icon {
    Icon::new(icon).size(px(size)).text_color(gpui_kit::white())
}

/// The round arrow (`SetupSwipeBack`): it fades and slides in from the edge
/// the fingers move away from, vertically centred. No pointer events.
fn swipe_arrow(shown: Shown<SwipeTarget>) -> AnyElement {
    let hidden = CIRCLE * (HIDDEN_START + (HIDDEN_ARMED - HIDDEN_START) * shown.ratio);
    let grow = CIRCLE * shown.bounce;
    let edge = px(-hidden - grow / 2.);
    // The main menu's arrow points into the window (`_swipeBackIconMirrored`).
    let icon = match (shown.direction, shown.target) {
        (Direction::Left, _) | (_, SwipeTarget::MainMenu) => IconName::ChevronRight,
        (Direction::Right, _) => IconName::ChevronLeft,
    };
    let circle = circle(CIRCLE + grow)
        .debug_selector(|| "section-swipe-arrow".into())
        .absolute()
        .top(relative(0.5))
        .mt(px(-(CIRCLE + grow) / 2.))
        .opacity(shown.ratio)
        .child(white_icon(icon, 24.));
    // The icon sits in the half of the circle that is in view.
    match shown.direction {
        Direction::Right => circle.left(edge).pl(px(CIRCLE / 2.)),
        Direction::Left => circle.right(edge).pr(px(CIRCLE / 2.)),
    }
    .into_any_element()
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "section_swipe_ui_tests.rs"]
mod tests;
