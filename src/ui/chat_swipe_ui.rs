//! Chat-row swipe actions, the UI half (tdesktop
//! `dialogs/dialogs_inner_widget.cpp` `setSwipeContextData` and
//! `dialogs/ui/dialogs_layout.cpp` row painting). The gesture state machine
//! and the translation curve are in `quill::chat_swipe`.
//!
//! A precise (trackpad) horizontal scroll over a row slides its content
//! left, revealing a coloured panel with the action's icon and label; past
//! the threshold the action runs once the finger lifts, otherwise the row
//! springs back. Frames come from the frame clock, attributed to the chat
//! list slice; the action itself fires from a short-lived timer that runs
//! only while a swipe is active.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_theme::accent_strong;
use crate::ui::status_note::{NoteKind, StatusNote};
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chat_swipe::{
    ACTION_WIDTH, ChatSwipeFacts, ICON_SIZE, Phase, RowSwipe, SwipeAction, SwipeLabel,
    SwipeMachine, resolve_label,
};
use quill::clock::Instant;
use quill::ids::ChatId;
use quill::state::ChatSummary;
use quill::telegram::envelope::MUTE_FOREVER;
use std::time::Duration;

/// Swipe state owned by the app.
pub(super) struct ChatSwipeState {
    machine: SwipeMachine<i64, SwipeLabel>,
    epoch: Instant,
    poll: SwipePoll,
}

/// The active-swipe timer: it runs while a gesture or a spring-back is
/// active, and its task is dropped with the stage.
enum SwipePoll {
    Idle,
    /// The task is held, not read: dropping the stage cancels it.
    Running {
        _task: Task<()>,
    },
}

impl ChatSwipeState {
    /// Forget the gesture and every spring-back: nothing is due after it.
    pub(super) fn drop_gestures(&mut self) {
        self.machine = SwipeMachine::new();
    }
}

impl Default for ChatSwipeState {
    fn default() -> Self {
        Self {
            machine: SwipeMachine::new(),
            epoch: Instant::now(),
            poll: SwipePoll::Idle,
        }
    }
}

/// How often the active-swipe timer checks for a due action (the spring
/// back lasts 150 ms; a coarser step would delay the action visibly).
const POLL_MS: u64 = 20;

fn icon_for(label: SwipeLabel) -> IconName {
    match label {
        SwipeLabel::Mute => IconName::BellOff,
        SwipeLabel::Unmute => IconName::Bell,
        SwipeLabel::Pin => IconName::Pin,
        SwipeLabel::Unpin => IconName::PinOff,
        SwipeLabel::Read => IconName::CircleCheck,
        SwipeLabel::Unread => IconName::MessageSquareDot,
        SwipeLabel::Archive => IconName::Archive,
        SwipeLabel::Unarchive => IconName::ArchiveRestore,
        SwipeLabel::Delete => IconName::Trash,
        SwipeLabel::Disabled => IconName::Menu,
    }
}

impl QuillApp {
    fn swipe_now_ms(&self) -> u64 {
        self.chat_list.swipe.epoch.elapsed().as_millis() as u64
    }

    /// The facts the action label depends on for one chat.
    pub(super) fn chat_swipe_facts(&self, chat: &ChatSummary) -> ChatSwipeFacts {
        ChatSwipeFacts {
            muted: self.session().is_some_and(|s| s.effective_muted(chat)),
            pinned: if chat.in_archive() {
                chat.archive_is_pinned()
            } else {
                chat.is_pinned()
            },
            unread: chat.is_unread(),
            archived: chat.in_archive(),
            is_saved: self.session().is_some_and(|s| s.is_saved_messages(chat.id)),
            can_archive: true,
            // The same gate as the context menu's "Delete chat".
            can_delete: chat.can_be_deleted_only_for_self || chat.can_be_deleted_for_all_users,
        }
    }

    /// What swiping this row would do (`Disabled` when nothing: the
    /// setting is off, or the chat cannot take the action).
    pub(super) fn chat_swipe_label(&self, chat: &ChatSummary) -> SwipeLabel {
        match self.appearance.swipe_action {
            SwipeAction::Disabled => SwipeLabel::Disabled,
            action => resolve_label(action, self.chat_swipe_facts(chat)),
        }
    }

    /// Wrap a built chat row so it takes part in swipes: a scroll-wheel
    /// listener for the gesture, and the sliding row over the action panel
    /// while it is swiped. Rows with no action returned unchanged.
    pub(super) fn chat_swipe_wrap(
        &self,
        row: AnyElement,
        id: ChatId,
        label: SwipeLabel,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if label == SwipeLabel::Disabled {
            return row;
        }
        let now = self.swipe_now_ms();
        let swiped = self.chat_list.swipe.machine.row(id.0, now);
        if self.chat_list.swipe.machine.animating(now) {
            self.request_animation_tick(60, cx);
        }
        let inner = match swiped {
            Some(swipe) => self.swiped_row(row, label, swipe, height, cx),
            None => row,
        };
        div()
            .w_full()
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                this.chat_swipe_wheel(id, label, event, cx);
            }))
            .child(inner)
            .into_any_element()
    }

    /// The row slid left by `swipe.shift`, over the revealed action panel
    /// (`dialogs_layout.cpp:1015-1062`): a filled panel as wide as the
    /// shift, the icon and label pinned to its right edge, and once the
    /// threshold is reached a grey circle growing from the icon.
    fn swiped_row(
        &self,
        row: AnyElement,
        label: SwipeLabel,
        swipe: RowSwipe,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let h = f32::from(height);
        let shift = swipe.shift;
        let fill = if label == SwipeLabel::Delete {
            cx.theme().danger
        } else {
            accent_strong().into()
        };
        let radius = swipe.reach_radius();
        // tdesktop centres the flood on the icon's box: 1.5 icons from the
        // right edge and from the top (`offset`, dialogs_layout.cpp:1037).
        let centre = ICON_SIZE * 1.5;
        let block_top = ((h - ICON_SIZE * 2.) / 2.).max(0.);
        let panel = div()
            .absolute()
            .top_0()
            .right_0()
            .h(px(h))
            .w(px(shift))
            .overflow_hidden()
            .bg(fill)
            .when(radius > 0.5, |this| {
                this.child(
                    div()
                        .absolute()
                        .left(px(shift - centre - radius))
                        .top(px(centre - radius))
                        .size(px(radius * 2.))
                        .rounded_full()
                        .bg(cx.theme().muted_foreground),
                )
            })
            .child(
                div()
                    .absolute()
                    .top(px(block_top))
                    .right_0()
                    .w(px(ACTION_WIDTH))
                    .h(px(ICON_SIZE * 2.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .text_color(gpui_kit::white())
                    .child(
                        Icon::new(icon_for(label))
                            .size(px(ICON_SIZE))
                            .text_color(gpui_kit::white()),
                    )
                    .child(
                        div()
                            .text_size(px(label.font_px()))
                            .font_semibold()
                            .whitespace_nowrap()
                            .child(label.text()),
                    ),
            );
        div()
            .relative()
            .w_full()
            .h(px(h))
            .overflow_hidden()
            .child(panel)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(-shift))
                    .w_full()
                    .h(px(h))
                    .child(row),
            )
            .into_any_element()
    }

    /// One wheel event over a swipeable row. Trackpad scrolls only:
    /// without precise deltas there is no gesture to follow, and a
    /// platform that sends no phases never starts one.
    fn chat_swipe_wheel(
        &mut self,
        id: ChatId,
        label: SwipeLabel,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        let ScrollDelta::Pixels(delta) = event.delta else {
            return;
        };
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended => Phase::Ended,
            TouchPhase::Cancelled => Phase::Cancelled,
        };
        let now = self.swipe_now_ms();
        let feed = self.chat_list.swipe.machine.feed(
            phase,
            f32::from(delta.x),
            f32::from(delta.y),
            Some((id.0, label)),
            now,
        );
        if feed.consumed {
            // A horizontal swipe on a row: the list must not scroll.
            cx.stop_propagation();
        }
        if feed.redraw {
            self.notify_sidebar(cx);
        }
        if self.chat_list.swipe.machine.swiping() || self.chat_list.swipe.machine.animating(now) {
            self.schedule_swipe_poll(cx);
        }
    }

    /// Start the active-swipe timer unless it runs.
    fn schedule_swipe_poll(&mut self, cx: &mut Context<Self>) {
        if matches!(self.chat_list.swipe.poll, SwipePoll::Running { .. }) {
            return;
        }
        self.arm_swipe_beat(cx);
    }

    /// The next look at the swipe, `POLL_MS` away. The stage holds it; the
    /// look that finds the gesture over (or the screen gone) arms nothing.
    fn arm_swipe_beat(&mut self, cx: &mut Context<Self>) {
        // window-scope: marking a chat unread looks for it in every window's
        // view (`set_chat_marked_as_unread`).
        let beat = self.spawn_screen(cx, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(POLL_MS))
                .await;
            // The chat list is the main window's: so is what a swipe opens.
            let _ = this.update(cx, |this, cx| {
                this.as_asked_by(None, |this| {
                    if this.poll_swipe(cx) {
                        this.arm_swipe_beat(cx);
                    } else {
                        this.chat_list.swipe.poll = SwipePoll::Idle;
                    }
                })
            });
        });
        self.chat_list.swipe.poll = SwipePoll::Running { _task: beat };
    }

    /// Run a due action and abandon a gesture that lost its end event.
    /// Returns whether the timer must keep running.
    fn poll_swipe(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.swipe_now_ms();
        if let Some((chat, label)) = self.chat_list.swipe.machine.poll(now) {
            // The action the panel showed when the finger lifted, not one
            // re-resolved from facts that may have changed since. A locked
            // Quill runs nothing.
            if !self.refused_while_locked() {
                self.run_swipe_action(ChatId(chat), label, cx);
            }
        }
        // The last spring-back frame must paint the settled row.
        self.notify_sidebar(cx);
        self.chat_list.swipe.machine.swiping() || self.chat_list.swipe.machine.animating(now)
    }

    /// The configured action on a chat (`PerformQuickDialogAction`). All of
    /// them are the chat menu's own handlers, so gating, live requests and
    /// the Delete confirmation are unchanged.
    pub(super) fn perform_swipe_action(&mut self, id: ChatId, cx: &mut Context<Self>) {
        let Some(label) = self
            .session()
            .and_then(|s| s.chats.get(&id.0))
            .map(|chat| self.chat_swipe_label(chat))
        else {
            return;
        };
        self.run_swipe_action(id, label, cx);
    }

    /// Run `label` on a chat that still exists.
    fn run_swipe_action(&mut self, id: ChatId, label: SwipeLabel, cx: &mut Context<Self>) {
        if !self.session().is_some_and(|s| s.chats.contains_key(&id.0)) {
            return;
        }
        match label {
            SwipeLabel::Disabled => return,
            SwipeLabel::Mute => self.apply_chat_mute(id, MUTE_FOREVER, cx),
            SwipeLabel::Unmute => self.apply_chat_mute(id, 0, cx),
            SwipeLabel::Pin | SwipeLabel::Unpin => self.toggle_chat_pin(id, cx),
            SwipeLabel::Read | SwipeLabel::Unread => self.toggle_chat_marked_as_unread(id, cx),
            SwipeLabel::Archive | SwipeLabel::Unarchive => self.toggle_archive(id, cx),
            SwipeLabel::Delete => {
                // Never deletes by itself: the usual confirm dialog.
                self.open_delete_chat_confirm(id, cx);
            }
        }
        // tdesktop's toast; Pin keeps its own note, which may be the
        // pin-limit message.
        if !matches!(
            label,
            SwipeLabel::Pin | SwipeLabel::Unpin | SwipeLabel::Delete
        ) && self.connection.note().kind() != NoteKind::Error
        {
            self.set_note(StatusNote::info(label.toast()));
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::ChatSwipeState;
    use quill::chat_swipe::{Phase, SLIDE_MS, SwipeLabel};

    #[test]
    fn locking_drops_a_released_swipe_before_it_fires() {
        let mut state = ChatSwipeState::default();
        let key = Some((7, SwipeLabel::Mute));
        let machine = &mut state.machine;
        machine.feed(Phase::Started, 0.0, 0.0, key, 0);
        machine.feed(Phase::Moved, -10.0, 0.0, key, 8);
        machine.feed(Phase::Moved, -1000.0, 0.0, key, 24);
        machine.feed(Phase::Ended, 0.0, 0.0, key, 400);
        state.drop_gestures();
        assert_eq!(state.machine.poll(400 + SLIDE_MS), None);
    }
}
