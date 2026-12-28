//! "Swipe to the next unread channel", the UI half (`quill::pull_next`,
//! tdesktop `HistoryView::PullToNextChannel`).
//!
//! A capture-phase wheel listener over the history feeds trackpad scrolls
//! to the machine; while it pulls, the history rises and the indicator
//! (capsule and arrow, then the next chat's photo and name) fills the room
//! under it, and a note covers the composer. Frames come from the frame
//! clock. Letting go on a ready pull preloads and opens the next unread
//! channel (or forum topic), which slides in from the bottom.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::pull_next::{
    self as metrics, Found, HintState, IndicatorLayout, IndicatorState, Mode, Next, Phase,
    PullMachine, Step,
};
use quill::task_hold::TaskHold;
use std::time::Duration;

/// tdesktop `SlideAnimation` with `FromBottom`: `st::slideDuration * 2`,
/// `anim::easeOutQuint`.
const SLIDE_MS: f32 = 480.;

/// The chat the window slides in from the bottom after a pull opened it,
/// and since when. It lives with the history view that pulled, so it dies
/// with its screen and window.
#[derive(Clone, Copy)]
struct Slide {
    chat: ChatId,
    topic: Option<i32>,
    start: Instant,
}

/// The window the gesture happened in and its chat-window scope: the jump
/// runs there.
type PullWindow = (AnyWindowHandle, Option<ChatId>);

/// What the pull in the shown history leads to (`setHistory` /
/// `setTopic`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Target {
    chat: ChatId,
    topic: Option<i32>,
    mode: Mode,
}

/// The pull's state, per history view. Where the pull leads, the gesture's
/// window and the jump's task live inside the machine's stages, so a pull
/// that ends takes all of them along.
#[derive(Default)]
pub(crate) struct PullUi {
    machine: PullMachine<PullWindow>,
    epoch: Option<Instant>,
    target: Option<Target>,
    /// The chat that slid in after a jump, until the slide is over.
    slide: Option<Slide>,
}

impl PullUi {
    /// The release opens what the pull found: the machine holds the
    /// indicator full and owns the task that opens it, together.
    fn begin_jump(&mut self, task: Task<()>, now: u64) {
        self.machine.begin_jump(now, TaskHold::new(task));
    }

    /// The shown history changed: the pull follows it and starts over,
    /// dropping a jump's task and what the pull found. The slide of a chat
    /// the jump just opened goes on (`slide_in`).
    fn retarget(&mut self, target: Option<Target>, now: u64) {
        self.target = target;
        self.machine.reset_all(now);
    }

    /// The jump is over without a new chat shown: the pull starts over and
    /// no slide is owed.
    fn abandon_jump(&mut self, now: u64) {
        self.slide = None;
        self.machine.reset_all(now);
    }

    /// The slide is over or no longer shown.
    fn end_slide(&mut self) {
        self.slide = None;
    }

    /// The chat or topic the jump opened slides in from the bottom.
    fn slide_in(&mut self, chat: ChatId, topic: Option<i32>) {
        self.slide = Some(Slide {
            chat,
            topic,
            start: Instant::now(),
        });
    }

    /// The chat the pull leads to.
    fn next_chat(&self) -> Option<ChatId> {
        match self.machine.found()?.next {
            Next::Chat(chat) => Some(chat),
            Next::Topic(_) => None,
        }
    }

    /// The topic the pull leads to.
    fn next_topic(&self) -> Option<i32> {
        match self.machine.found()?.next {
            Next::Topic(topic) => Some(topic),
            Next::Chat(_) => None,
        }
    }

    /// The window the pull being released was made in.
    fn release_window(&self) -> Option<PullWindow> {
        self.machine.found_for_release().map(|found| found.via)
    }

    /// Milliseconds since the first call, `at` being the executor's clock
    /// (the manual one in tests).
    fn now(&mut self, at: Instant) -> u64 {
        let epoch = *self.epoch.get_or_insert(at);
        at.saturating_duration_since(epoch).as_millis() as u64
    }

    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn machine_for_tests(&self) -> &PullMachine<PullWindow> {
        &self.machine
    }

    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn next_chat_for_tests(&self) -> Option<ChatId> {
        self.next_chat()
    }
}

/// tdesktop `base::Platform::Haptic`: a generic tap on a Force Touch
/// trackpad. Other platforms have no trackpad haptics to ask for.
pub(super) fn haptic() {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{
            NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime,
            NSHapticFeedbackPerformer,
        };
        NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern_performanceTime(
            NSHapticFeedbackPattern::Generic,
            NSHapticFeedbackPerformanceTime::Default,
        );
    }
}

impl QuillApp {
    /// What the shown history's pull leads to: the next channel from a
    /// chat's own history, the next topic from a forum topic. Reply
    /// threads and Saved Messages views have none.
    fn pull_target(&self) -> Option<Target> {
        let chat = self.viewed_chat()?;
        let session = self.session()?;
        if self.thread_active()
            || session.threads.saved.sublist.is_some()
            || session.threads.saved.tag_search.is_some()
        {
            return None;
        }
        Some(match self.viewed_topic() {
            Some(topic) => Target {
                chat,
                topic: Some(topic),
                mode: Mode::Topic,
            },
            None => Target {
                chat,
                topic: None,
                mode: Mode::History,
            },
        })
    }

    /// The list shows its newest message and nothing newer is left to
    /// load (`PullToNextChannel::atBottom`).
    fn pull_at_bottom(&self, target: Target, cx: &App) -> bool {
        if self.history.scroller.read(cx).is_scrolled_up() {
            return false;
        }
        match target.mode {
            Mode::History => self
                .session()
                .is_none_or(|s| !s.history_has_newer(target.chat)),
            // A topic's history opens at its newest messages and pages
            // older only.
            Mode::Topic => true,
        }
    }

    /// `PullToNextChannel::active`.
    fn pull_active(&self, target: Target, cx: &App) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        if !session.settings.media_prefs.pull_to_next_channel || !self.pull_at_bottom(target, cx) {
            return false;
        }
        match target.mode {
            Mode::History => {
                session
                    .chats
                    .get(&target.chat.0)
                    .is_some_and(|chat| chat.is_channel())
                    && !quill::pull_next::sponsored_unshown(session, target.chat, Instant::now())
            }
            Mode::Topic => true,
        }
    }

    /// The machine's `active` input: in a topic, nothing starts before the
    /// forum's topics are known (tdesktop asks for them and waits).
    fn pull_can_start(&mut self, target: Target, cx: &App) -> bool {
        let active = self.pull_active(target, cx);
        if !active || target.mode != Mode::Topic || self.history.pull.machine.pulling() {
            return active;
        }
        let loaded = self
            .session()
            .is_some_and(|s| s.threads.forum_topics.contains_key(&target.chat.0));
        if !loaded {
            if let Some(live) = self.live.as_mut() {
                let _ = live.driver.request_forum_topics(target.chat);
            }
            return false;
        }
        true
    }

    /// The pull's clock now, from the executor's.
    fn pull_now(&mut self, cx: &App) -> u64 {
        self.history.pull.now(cx.background_executor().now())
    }

    /// Keep the pull on the history shown now: another chat or topic
    /// starts over (`setHistory` / `setTopic` → `reset(instant)`).
    fn pull_sync(&mut self, cx: &App) {
        let target = self.pull_target();
        if self.history.pull.target != target {
            let now = self.pull_now(cx);
            self.history.pull.retarget(target, now);
        }
    }

    /// One precise wheel event over the history. Returns whether the list
    /// must not see it.
    fn pull_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Past the end of a channel the next ad joins first and the scroll
        // runs into it (tdesktop asks for bottom content before
        // overscrolling).
        let down = super::sponsored_spots::scroll_down_distance(event.delta, window.line_height());
        if self.sponsored_bottom_request(down, cx) {
            return false;
        }
        // Trackpads only: a mouse wheel has no gesture to follow, and a
        // platform without phases never starts one.
        let ScrollDelta::Pixels(delta) = event.delta else {
            return false;
        };
        self.pull_sync(cx);
        let Some(target) = self.history.pull.target else {
            return false;
        };
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended => Phase::Ended,
            TouchPhase::Cancelled => Phase::Cancelled,
        };
        // Toward newer messages; a mostly sideways gesture is not a pull.
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let delta_down = if dx.abs() >= dy.abs() { 0. } else { -dy };
        let at_bottom = self.pull_at_bottom(target, cx);
        let active = self.pull_can_start(target, cx);
        let gesture_window = (window.window_handle(), self.windows.scope);
        let now = self.pull_now(cx);
        let step = self
            .history
            .pull
            .machine
            .wheel(phase, delta_down, at_bottom, active, now);
        self.pull_step(step, target, Some(gesture_window), cx);
        if step.redraw || self.history.pull.machine.animating(now) {
            self.notify_conversation(cx);
            cx.notify();
        }
        step.consumed
    }

    /// Act on what the machine asks for. `window` is the gesture's window
    /// when a wheel event drove the step.
    fn pull_step(
        &mut self,
        step: Step,
        target: Target,
        window: Option<PullWindow>,
        cx: &mut Context<Self>,
    ) {
        let now = self.pull_now(cx);
        if step.started {
            self.pull_find_next(target, window, now);
        }
        if step.haptic {
            haptic();
        }
        if step.release_ready {
            self.pull_release(target, cx);
        }
    }

    /// A pull began: find where it leads and preload it.
    fn pull_find_next(&mut self, target: Target, window: Option<PullWindow>, now: u64) {
        let Some(session) = self.session() else {
            return;
        };
        match target.mode {
            Mode::History => {
                let next = quill::pull_next::find_next_unread_channel(
                    session,
                    target.chat,
                    self.chat_list.view.folder(),
                );
                let found = match (next, window) {
                    (Some(chat), Some(via)) => Some(Found {
                        next: Next::Chat(chat),
                        via,
                    }),
                    _ => None,
                };
                if let Some(next) = next
                    && let Some(live) = self.live.as_mut()
                {
                    let _ = live.driver.preload_next_channel(next);
                }
                self.history.pull.machine.set_found(found, now);
            }
            Mode::Topic => {
                let next = target.topic.and_then(|current| {
                    quill::pull_next::find_next_unread_topic(session, target.chat, current)
                });
                let found = match (next, window) {
                    (Some(topic), Some(via)) => Some(Found {
                        next: Next::Topic(topic),
                        via,
                    }),
                    _ => None,
                };
                self.history.pull.machine.set_found(found, now);
            }
        }
    }

    /// The finger lifted on a ready pull: open the next chat if it is
    /// still unread and the pull still allowed.
    fn pull_release(&mut self, target: Target, cx: &mut Context<Self>) {
        let active = self.pull_active(target, cx);
        match target.mode {
            Mode::History => {
                let Some(next) = self.history.pull.next_chat() else {
                    return;
                };
                let unread = self
                    .session()
                    .and_then(|s| s.chats.get(&next.0))
                    .is_some_and(|chat| chat.unread_count > 0);
                let Some(window) = self.history.pull.release_window() else {
                    return;
                };
                if !unread || !active {
                    return;
                }
                self.pull_jump_when_ready(next, window, cx);
            }
            Mode::Topic => {
                let Some(next) = self.history.pull.next_topic() else {
                    return;
                };
                let unread = self.session().is_some_and(|s| {
                    s.ordered_forum_topics(target.chat)
                        .iter()
                        .any(|topic| topic.forum_topic_id == next && topic.unread_count > 0)
                });
                let Some((handle, scope)) = self.history.pull.release_window() else {
                    return;
                };
                if !unread || !active || target.topic == Some(next) {
                    return;
                }
                let chat = target.chat;
                // `crl::on_main`: on the next turn, checked again.
                let task = self.spawn_screen(cx, async move |this, cx| {
                    let on_turn = cx.update_window(handle, |_, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.in_window_scope(scope, cx, |this, cx| {
                                if this.history.pull.target.map(|t| t.chat) == Some(chat)
                                    && this.history.pull.machine.jumping()
                                {
                                    this.history.pull.slide_in(chat, Some(next));
                                    this.select_topic_ui(next, cx);
                                }
                                this.pull_jump_ended(cx);
                            })
                        });
                    });
                    // The window closed: the jump still ends.
                    if on_turn.is_err() {
                        end_jump_without_window(&this, scope, cx);
                    }
                });
                let now = self.pull_now(cx);
                self.history.pull.begin_jump(task, now);
            }
        }
    }

    /// `jumpWhenReady`: wait for the next channel's history (up to 1.5 s)
    /// and its pinned bar (up to 0.6 s), waking on each applied update, then
    /// open it.
    fn pull_jump_when_ready(
        &mut self,
        next: ChatId,
        (handle, scope): PullWindow,
        cx: &mut Context<Self>,
    ) {
        let started = Instant::now();
        // `next` is a chat of the account the pull started on.
        let task = self.spawn_screen(cx, async move |this, cx| {
            loop {
                // Taken before the readiness check, so an update applied
                // during it ends the rest below.
                let seen = quill::wake::APPLIED.epoch();
                let waited = started.elapsed().as_millis() as u64;
                // Locked: nothing opens behind the lock screen, and the
                // wait stops polling the client (`pull_jump_ended`).
                let Ok(Some((history, pinned))) = this.update(cx, |this, _| {
                    if this.refused_while_locked() {
                        return None;
                    }
                    Some(match this.live.as_ref() {
                        Some(live) => (
                            live.driver.next_channel_history_ready(next),
                            live.driver.next_channel_pinned_ready(next),
                        ),
                        None => (true, true),
                    })
                }) else {
                    if cx
                        .update_window(handle, |_, _, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.in_window_scope(scope, cx, |this, cx| this.pull_jump_ended(cx))
                            });
                        })
                        .is_err()
                    {
                        end_jump_without_window(&this, scope, cx);
                    }
                    return;
                };
                let pinned = pinned || waited >= metrics::JUMP_PINNED_MAX_WAIT_MS;
                if (history && pinned) || waited >= metrics::JUMP_MAX_WAIT_MS {
                    break;
                }
                // Rests until TDLib's next applied update (the history and
                // the pinned bar arrive in one), or the next deadline.
                let deadline = if pinned {
                    metrics::JUMP_MAX_WAIT_MS
                } else {
                    metrics::JUMP_PINNED_MAX_WAIT_MS.min(metrics::JUMP_MAX_WAIT_MS)
                };
                super::wake_wait::sleep_or_wake(
                    cx.background_executor(),
                    &quill::wake::APPLIED,
                    seen,
                    Duration::from_millis(deadline.saturating_sub(waited).max(1)),
                )
                .await;
            }
            let opened = cx.update_window(handle, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.in_window_scope(scope, cx, |this, cx| {
                        if this.history.pull.machine.jumping() && !this.refused_while_locked() {
                            this.history.pull.slide_in(next, None);
                            let open = super::chat_window::ChatOpen::new(next);
                            if !this.select_chat_request(open, window, cx) {
                                // The next channel showed in a window of
                                // its own: this history stays, and its
                                // pull starts over instead of staying in
                                // the jump.
                                let now = this.pull_now(cx);
                                this.history.pull.abandon_jump(now);
                                cx.notify();
                            }
                        }
                        // Opened or not, the jump is over: a pull that
                        // did not end in a new chat starts over.
                        this.pull_jump_ended(cx);
                    })
                });
            });
            // The window closed meanwhile: the jump still ends.
            if opened.is_err() {
                end_jump_without_window(&this, scope, cx);
            }
        });
        let now = self.pull_now(cx);
        self.history.pull.begin_jump(task, now);
    }

    /// A jump's task is over: once the history follows the chat or topic
    /// it opened (`pull_sync` starts the machine over), nothing is left to
    /// do; when it never changed (the jump could not start, was refused
    /// behind the lock, or opened nothing), the machine leaves `jumping`
    /// instead of holding the indicator full and refusing every new pull.
    fn pull_jump_ended(&mut self, cx: &mut Context<Self>) {
        self.pull_sync(cx);
        if self.history.pull.machine.jumping() {
            let now = self.pull_now(cx);
            self.history.pull.abandon_jump(now);
            cx.notify();
        }
    }

    /// Per render of the history: follow the shown chat, advance the
    /// machine and return how far the history rises, the indicator, and the
    /// wheel listener.
    pub(super) fn pull_layer(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (f32, Option<AnyElement>, AnyElement) {
        self.pull_sync(cx);
        let listener = self.pull_listener(cx);
        let Some(target) = self.history.pull.target else {
            return (0., None, listener);
        };
        let now = self.pull_now(cx);
        if self.history.pull.machine.animating(now) {
            let active = self.pull_active(target, cx);
            let step = self.history.pull.machine.frame(active, now);
            self.pull_step(step, target, None, cx);
            // The note over the composer is drawn by the app, not this
            // slice: the whole window redraws while the pull moves.
            if !self.painted_behind_viewer(cx) {
                self.request_animation_tick_for(None, 60, cx);
            }
        }
        let shift = self.history.pull.machine.content_shift();
        let indicator = self.history.pull.machine.indicator(now).and_then(|state| {
            let indicator = self.pull_indicator(state, target, cx)?;
            // What it draws over: the strip the rows rose off, not the
            // whole of its box. The list rose with the rows, so its effects
            // end above this strip already; covering it keeps other layered
            // content off the indicator too.
            let strip = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(state.offset.min(metrics::MAX_HEIGHT)));
            Some(
                div()
                    .absolute()
                    .inset_0()
                    .child(indicator)
                    .child(super::anim_layer::occluder(strip))
                    .into_any_element(),
            )
        });
        (shift, indicator, listener)
    }

    fn pull_listener(&self, cx: &mut Context<Self>) -> AnyElement {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let app = app.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let consumed = app
                        .update(cx, |this, cx| this.pull_wheel(event, window, cx))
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

    /// The indicator under the history (`Indicator::paintEvent`).
    fn pull_indicator(
        &self,
        state: IndicatorState,
        target: Target,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let width = f32::from(self.history.viewport.get()?.full.size.width);
        let layout = IndicatorLayout::compute(state, width);
        let palette = self.history.palette.get();
        let (bg, fg) = super::chat_palette::with_palette(palette, false, || {
            (
                super::chat_palette::service_bg(cx.theme().secondary),
                cx.theme().secondary_foreground,
            )
        });
        let session = self.session();
        // The next chat: its name, photo and unread count.
        let (name, avatar, count): (String, Option<AnyElement>, i32) = match target.mode {
            Mode::History => match self
                .history
                .pull
                .next_chat()
                .and_then(|id| session?.chats.get(&id.0))
            {
                Some(chat) => {
                    let photo = session
                        .and_then(|s| s.chat_photo_path(chat.id))
                        .and_then(|path| sandboxed_display_path(path, &self.media_display_roots()));
                    let title = chat.title.clone();
                    let size = layout.avatar.map_or(0., |(rect, _)| rect.w);
                    (
                        title.clone(),
                        Some(next_picture(&title, photo.as_deref(), size)),
                        chat.unread_count,
                    )
                }
                None => (metrics::nothing_left_text(Mode::History, ""), None, 0),
            },
            Mode::Topic => {
                let topic = self.history.pull.next_topic().and_then(|id| {
                    session?
                        .ordered_forum_topics(target.chat)
                        .into_iter()
                        .find(|topic| topic.forum_topic_id == id)
                });
                match topic {
                    Some(topic) => {
                        let size = layout.avatar.map_or(0., |(rect, _)| rect.w);
                        (
                            topic.name.clone(),
                            Some(super::subsection_tabs::topic_icon(&topic, size, cx)),
                            topic.unread_count,
                        )
                    }
                    None => {
                        let group = session
                            .and_then(|s| s.chats.get(&target.chat.0))
                            .map_or(String::new(), |chat| chat.title.clone());
                        (metrics::nothing_left_text(Mode::Topic, &group), None, 0)
                    }
                }
            }
        };
        let has_next = avatar.is_some();
        let mut root = div()
            .id("pull-next-indicator")
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(metrics::MAX_HEIGHT));
        if let Some(capsule) = layout.capsule {
            let rect = capsule.rect;
            root = root.child(
                div()
                    .absolute()
                    .left(px(rect.x))
                    .top(px(rect.y))
                    .w(px(rect.w))
                    .h(px(rect.h))
                    .rounded(px(capsule.radius))
                    .bg(bg.opacity(capsule.alpha)),
            );
        }
        if let Some((name_top, alpha)) = layout.name
            && !name.is_empty()
        {
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(name_top))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .max_w(px((width - 2. * metrics::SKIP).max(0.)))
                            .px(px(metrics::SKIP))
                            .py(px(metrics::PADDING))
                            .rounded(px(metrics::NAME_RADIUS))
                            .bg(bg.opacity(alpha))
                            .text_color(fg.opacity(alpha))
                            .text_size(px(metrics::NAME_FONT))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(name),
                    ),
            );
        }
        if let Some((rect, alpha)) = layout.avatar {
            let content = match avatar {
                Some(avatar) => avatar,
                None => div().size_full().rounded_full().bg(bg).into_any_element(),
            };
            root = root.child(
                div()
                    .absolute()
                    .left(px(rect.x))
                    .top(px(rect.y))
                    .size(px(rect.w))
                    .opacity(alpha)
                    .child(content),
            );
            let scale = layout.badge_scale;
            if has_next && scale > 0. && count > 0 {
                let height = metrics::BADGE * scale;
                root = root.child(
                    div()
                        .absolute()
                        .right(px(width - (rect.x + rect.w + metrics::BADGE / 3.)))
                        .top(px(
                            rect.y - metrics::BADGE / 4. + (metrics::BADGE - height) / 2.
                        ))
                        .opacity(alpha)
                        .child(
                            div()
                                .h(px(height))
                                .min_w(px(height))
                                .px(px(2. * scale))
                                .rounded_full()
                                // The ring tdesktop cuts out of the photo.
                                .border(px(metrics::BADGE_RING * scale))
                                .border_color(cx.theme().background)
                                .bg(super::chat_theme::accent_strong())
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(gpui_kit::white())
                                .text_size(px(metrics::BADGE_FONT * scale))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(metrics::badge_text(count)),
                        ),
                );
            }
        }
        // Strokes: the arrow (clipped to the capsule) and the check.
        let arrow = layout.capsule.map(|c| (c.rect, c.arrow));
        let check = layout.avatar.filter(|_| !has_next);
        root = root.child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let origin = bounds.origin;
                    let at = |(x, y): (f32, f32)| point(origin.x + px(x), origin.y + px(y));
                    if let Some((rect, (cx_, cy, size, alpha))) = arrow
                        && size > 0.
                        && alpha > 0.
                    {
                        let clip = Bounds::new(at((rect.x, rect.y)), size_px(rect.w, rect.h));
                        let progress = size / metrics::ARROW_SIZE;
                        window.with_content_mask(Some(ContentMask::rect(clip)), |window| {
                            for line in metrics::arrow_strokes(cx_, cy, size) {
                                let points: Vec<_> = line.into_iter().map(at).collect();
                                round_stroke(
                                    window,
                                    &points,
                                    metrics::ARROW_STROKE * progress,
                                    fg.opacity(alpha),
                                );
                            }
                        });
                    }
                    if let Some((rect, alpha)) = check {
                        let centre = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
                        let points: Vec<_> = metrics::check_stroke(centre.0, centre.1, rect.w / 2.)
                            .into_iter()
                            .map(at)
                            .collect();
                        round_stroke(window, &points, metrics::ARROW_STROKE, fg.opacity(alpha));
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
        Some(root.into_any_element())
    }

    /// The note over the composer while pulling (`HintOverlay`), `height`
    /// tall at the bottom of the conversation.
    pub(super) fn pull_hint_overlay(&self, cx: &App) -> Option<AnyElement> {
        let target = self.history.pull.target?;
        let epoch = self.history.pull.epoch?;
        let now = cx
            .background_executor()
            .now()
            .saturating_duration_since(epoch)
            .as_millis() as u64;
        let HintState { panel, release } = self.history.pull.machine.hint(now)?;
        let text = |release_text: bool, opacity: f32, shift: f32| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .px(px(2. * metrics::SKIP))
                .child(
                    div()
                        .relative()
                        .top(px(shift))
                        .opacity(opacity)
                        .text_size(px(metrics::HINT_FONT))
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .child(metrics::hint_text(target.mode, release_text)),
                )
        };
        Some(
            div()
                .id("pull-next-hint")
                .absolute()
                .inset_0()
                .occlude()
                .bg(cx.theme().background.opacity(panel))
                .when(release < 1., |this| {
                    this.child(text(
                        false,
                        panel * (1. - release),
                        -metrics::HINT_SLIDE * release,
                    ))
                })
                .when(release > 0., |this| {
                    this.child(text(
                        true,
                        panel * release,
                        metrics::HINT_SLIDE * (1. - release),
                    ))
                })
                .into_any_element(),
        )
    }

    /// The main window's conversation sliding in from the bottom after a
    /// pull opened it: how far down it still is, as a fraction of its
    /// height (`SlideAnimation`, `FromBottom`). The chat it left cannot be
    /// drawn sliding out: GPUI keeps no picture of it.
    pub(super) fn pull_slide_offset(&mut self, cx: &mut Context<Self>) -> f32 {
        let Some(Slide { chat, topic, start }) = self.history.pull.slide else {
            return 0.;
        };
        let shown = self.open_chat_id() == Some(chat)
            && self.session().and_then(|s| s.open_forum_topic()) == topic;
        let t = start.elapsed().as_secs_f32() * 1000. / SLIDE_MS;
        if !shown || t >= 1. {
            self.history.pull.end_slide();
            return 0.;
        }
        self.request_app_tick(60, cx);
        1. - metrics::ease_out_quint(t)
    }

    /// Settings: tdesktop's "Swipe to the next unread channel" (on by
    /// default), after the corner buttons.
    pub(super) fn pull_next_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = self
            .session()
            .is_none_or(|s| s.settings.media_prefs.pull_to_next_channel);
        super::settings_window::rows::switch_row(
            "media-pref-pull-next",
            tr(keys::SETTINGS_PULL_TO_NEXT_CHANNEL),
            None,
            on,
            cx.listener(|this, &on, _, cx| {
                this.set_media_pref(|prefs| prefs.pull_to_next_channel = on, cx);
            }),
            cx,
        )
    }
}

/// A jump's window is gone (closed), so its task cannot reach it: the app
/// still ends the jump, or the machine would hold the indicator full.
fn end_jump_without_window(
    app: &super::chat_window::ScopedApp,
    scope: Option<ChatId>,
    cx: &mut AsyncApp,
) {
    let _ = app.update(cx, |this, cx| {
        this.in_window_scope(scope, cx, |this, cx| this.pull_jump_ended(cx))
    });
}

/// The next chat's picture, which grows with the pull.
fn next_picture(name: &str, photo: Option<&std::path::Path>, size: f32) -> AnyElement {
    super::message_text::kit_avatar_moving(name, photo, px(size), px(metrics::AVATAR))
}

fn size_px(w: f32, h: f32) -> gpui_kit::Size<Pixels> {
    size(px(w), px(h))
}

/// A polyline with round caps and joins (tdesktop's `Qt::RoundCap` /
/// `Qt::RoundJoin`): the stroke, and a dot of its width at every vertex.
fn round_stroke(window: &mut Window, points: &[Point<Pixels>], width: f32, color: Hsla) {
    if points.len() < 2 || width <= 0. {
        return;
    }
    let mut path = PathBuilder::stroke(px(width));
    path.add_polygon(points, false);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
    let radius = px(width / 2.);
    for point in points {
        window.paint_quad(
            fill(
                Bounds::new(
                    *point - gpui_kit::point(radius, radius),
                    size(radius * 2., radius * 2.),
                ),
                color,
            )
            .corner_radii(radius),
        );
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "pull_next_ui_tests.rs"]
pub(super) mod tests;
