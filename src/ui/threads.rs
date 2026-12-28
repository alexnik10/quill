//! Channel comments and group reply threads (tdesktop `RepliesWidget`):
//! the comments bar under a channel post, the replies link under a group
//! message, and the thread view's chrome — header actions, the pinned root
//! post bar, the loading / error pane and navigation.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::history_state::ScrollGoal;
use super::message_text::kit_avatar_element;
use super::*;
use crate::ui::chrome::bars::BarLine;
use crate::ui::history_state::ScrollAim;
use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::TopicId;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::state::{
    OlderEnd, Session, ThreadAsker, ThreadStatus, comments_bar_label, effective_preview,
    replies_link_label,
};
use quill::telegram::envelope::ChatKind;
use quill::telegram::envelope::{MessageReplyInfo, MessageSender};
use std::path::PathBuf;

/// Which wording and icon the bar under a message uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ReplyBarKind {
    /// A channel post with a discussion group ("N comments").
    Comments,
    /// A group message with replies ("N replies").
    Replies,
}

/// Size of the commenter avatars in the bar.
const BAR_AVATAR: f32 = 20.;

/// Where leaving a thread ends, when it was opened in the same chat.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AfterLeaving {
    /// On the post the thread was opened from.
    ShowPost,
    /// Where the chat was: the post is deleted.
    Stay,
}

/// The bar at the bottom of a bubble that opens the thread: commenter
/// avatars (or a comment icon), "N comments" / "Leave a comment" /
/// "N replies", an unread dot and a chevron (tdesktop
/// `Message::paintCommentsButton`).
#[allow(clippy::too_many_arguments)]
pub(super) fn reply_bar(
    chat_id: ChatId,
    message_id: MessageId,
    kind: ReplyBarKind,
    info: &MessageReplyInfo,
    outgoing: bool,
    avatars: Vec<(String, Option<PathBuf>)>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let label = match kind {
        ReplyBarKind::Comments => comments_bar_label(info.reply_count),
        ReplyBarKind::Replies => replies_link_label(info.reply_count),
    };
    // Incoming bubbles take the link color; outgoing ones sit on the
    // accent fill.
    let fg: Hsla = if outgoing {
        super::chat_palette::outgoing_action_color()
    } else {
        accent().into()
    };
    let unread = info.has_unread();
    div()
        .id(("reply-bar", message_id.0 as u64))
        .debug_selector(move || format!("reply-bar-{}", message_id.0))
        .flex()
        .items_center()
        .gap_2()
        .h(px(32.))
        .mt_1()
        .pt_1()
        .border_t_1()
        .border_color(fg.opacity(0.28))
        .text_sm()
        .text_color(fg)
        .cursor_pointer()
        .role(gpui_kit::Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_thread_view(chat_id, message_id, window, cx);
        }))
        .child(if avatars.is_empty() {
            Icon::new(match kind {
                ReplyBarKind::Comments => gpui_kit::assets::IconName::MessageSquare,
                ReplyBarKind::Replies => gpui_kit::assets::IconName::Reply,
            })
            .size(px(16.))
            .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .children(avatars.iter().enumerate().map(|(ix, (name, photo))| {
                    div()
                        .when(ix > 0, |this| this.ml(px(-6.)))
                        .rounded_full()
                        .border_1()
                        .border_color(if outgoing {
                            accent_strong()
                        } else {
                            bg_bubble_incoming()
                        })
                        .child(kit_avatar_element(name, photo.as_deref(), px(BAR_AVATAR)))
                }))
                .into_any_element()
        })
        .child(div().font_semibold().child(label))
        .when(unread, |this| {
            this.child(div().size(px(7.)).rounded_full().bg(fg))
        })
        .child(div().flex_1())
        .child(Icon::new(gpui_kit::assets::IconName::ChevronRight).size(px(16.)))
        .into_any_element()
}

impl QuillApp {
    /// Open the comment / reply thread of a message: TDLib resolves it
    /// (`getMessageThread`), then the view moves to the thread's chat.
    pub(super) fn open_thread_view(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_thread_view_at(chat_id, message_id, None, window, cx);
    }

    /// [`Self::open_thread_view`], landing on the comment `linked` once the
    /// thread shows (a link to a comment).
    pub(super) fn open_thread_view_at(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        linked: Option<MessageId>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Comments on a channel post open in the main window, in the
        // discussion group; a thread of a group stays in this window.
        let channel = self
            .session()
            .and_then(|session| session.chats.get(&chat_id.0))
            .is_some_and(|chat| {
                matches!(
                    chat.kind,
                    ChatKind::Supergroup {
                        is_channel: true,
                        ..
                    }
                )
            });
        let to = if channel {
            MoveTo::Main
        } else {
            MoveTo::Elsewhere
        };
        if self.hold_move(to, cx, move |this, window, cx| {
            this.open_thread_view_at(chat_id, message_id, linked, window, cx)
        }) {
            return;
        }
        // The info card belongs to the thread that showed it.
        self.chat_ui.info_card.close_thread();
        // The composer still belongs to the chat (or topic) the thread is
        // opened from: save it there before TDLib resolves the thread.
        self.flush_leaving_draft(cx);
        // The session resolves it for this window.
        let asker = ThreadAsker::of(self.windows.scope);
        let opened = self.live.as_mut().map(|live| {
            live.driver
                .open_thread_for(chat_id, message_id, asker)
                .is_ok()
        });
        if let Some(thread) = self
            .live
            .as_mut()
            .and_then(|live| live.driver.session.threads.thread.as_mut())
            .filter(|thread| thread.origin_message_id == message_id)
        {
            thread.linked_message = linked;
        }
        if opened == Some(false) {
            self.set_note(StatusNote::error(tr(keys::Q_OPS_COULD_NOT_OPEN_COMMENTS)));
        }
        cx.notify();
    }

    /// Whether a thread is opening (resolving, switching chat or failed)
    /// without its messages on screen yet.
    pub(super) fn thread_pending(&self) -> bool {
        self.session().is_some_and(Session::thread_unavailable)
    }

    /// Whether the open chat shows a loaded thread.
    pub(super) fn thread_active(&self) -> bool {
        self.session().is_some_and(|s| {
            s.open_chat_id()
                .and_then(|c| s.thread_for_chat(c))
                .is_some()
        })
    }

    /// Per-frame thread bookkeeping, run from `render` (it needs the
    /// window): move to the thread's chat once TDLib resolved it, request
    /// the first page, and keep paging while "jump to root" is pending.
    pub(super) fn advance_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session().is_some_and(|session| {
            session
                .threads
                .thread
                .as_ref()
                .is_some_and(|thread| thread.status == ThreadStatus::RootGone)
        }) {
            self.leave_deleted_thread(window, cx);
            return;
        }
        let in_chat_window = self.windows.scope.is_some();
        let scope = self.windows.scope;
        let asker = self
            .session()
            .and_then(|session| session.threads.thread.as_ref())
            .map_or(ThreadAsker::Nobody, |thread| thread.asker);
        let asker_is_here = thread_asker_is_here(asker, scope, |chat| self.windows.has(chat));
        let Some(live) = self.live.as_mut() else {
            return;
        };
        if live.driver.thread_needs_start() {
            // Another window asked for this thread: its own frame takes it.
            if !asker_is_here {
                return;
            }
            // A recording started while TDLib resolved the thread: the view
            // moves only after "Discard"; "Keep" closes the pending thread.
            let to = live
                .driver
                .session
                .threads
                .thread
                .as_ref()
                .filter(|thread| thread.status.needs_chat_switch())
                .map_or(MoveTo::Elsewhere, |thread| {
                    let topic = TopicId::Thread {
                        message_thread_id: thread.thread_id,
                    };
                    MoveTo::ThreadSwitch(thread.chat_id, Some(topic))
                });
            if self.hold_queued_move(to, cx, |this, cx| {
                if let Some(live) = this.live.as_mut() {
                    live.driver.session.close_thread();
                }
                cx.notify();
            }) {
                return;
            }
            let Some(live) = self.live.as_mut() else {
                return;
            };
            // An opened thread lands at its first unread reply or its
            // latest, never where it was left last time.
            if let Some(thread) = live.driver.session.threads.thread.as_ref() {
                let topic = match thread.status.needs_chat_switch() {
                    true => None,
                    false => live.driver.session.open_forum_topic(),
                };
                self.screen.history.scroll_memory.forget((
                    thread.chat_id.0,
                    topic,
                    thread.thread_id,
                ));
            }
            let switch_to = live
                .driver
                .session
                .threads
                .thread
                .as_ref()
                .filter(|thread| thread.status.needs_chat_switch())
                .map(|thread| thread.chat_id);
            match switch_to {
                // A chat window keeps its own chat: the thread moves to the
                // main window's view with its discussion group.
                Some(chat_id) if in_chat_window => {
                    let thread = live.driver.session.close_thread();
                    let open = super::chat_window::ChatOpen::new(chat_id).thread_switch(thread);
                    self.select_chat_request(open, window, cx);
                }
                Some(chat_id) => self.select_chat_with(chat_id, true, window, cx),
                None => {
                    let _ = live.driver.start_thread_in_open_chat();
                    // The thread's own draft (`messageThreadInfo.draft_message`)
                    // replaces the chat's text the composer still shows.
                    self.restore_open_draft(window, cx);
                    cx.notify();
                }
            }
            return;
        }
        // A link to a comment lands on it once the thread has its page.
        if asker_is_here
            && let Some(comment) = live
                .driver
                .session
                .threads
                .thread
                .as_mut()
                .filter(|thread| thread.status.is_loaded())
                .and_then(|thread| thread.linked_message.take())
        {
            self.jump_to_replied_message(comment, cx);
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        // The reducer replaced the window (an own send while newer replies
        // were unloaded, or a jump that waited for a stale page): request
        // the newest page.
        if live.driver.thread_needs_reload()
            && matches!(live.driver.fetch_thread_history(), Ok(Some(_)))
        {
            cx.notify();
        }
        // "Jump to root" pages older replies until the root is in; the
        // history list scrolls there (`ScrollGoal::ThreadRoot`).
        if let Some(goal) = self.screen.history.aim.goal() {
            let open_thread = live
                .driver
                .session
                .threads
                .thread
                .as_ref()
                .map(|thread| thread.thread_id);
            // A goal another thread set is not this thread's to page for.
            if !goal.belongs_to(open_thread) {
                self.screen.history.aim.take_goal();
                return;
            }
            let complete = live
                .driver
                .session
                .threads
                .thread
                .as_ref()
                .is_none_or(|thread| thread.history.loaded_complete());
            let older_failed = live
                .driver
                .session
                .threads
                .thread
                .as_ref()
                .is_some_and(|thread| thread.history.older == OlderEnd::Failed);
            if older_failed {
                // The goal ends with the page it waited for: a retry or a
                // scroll later does not jump to the root unasked.
                self.screen.history.aim.take_goal();
                cx.notify();
            } else if !complete && matches!(live.driver.fetch_thread_history(), Ok(Some(_))) {
                cx.notify();
            }
        }
    }

    /// The post was deleted: leave as tdesktop does. A comment typed for
    /// it has nowhere to go, so it is copied and the person told.
    fn leave_deleted_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A recording in the thread ends first; this runs again after it.
        if self.leaves_recording(MoveTo::Elsewhere) {
            return;
        }
        let typed = self.composer.read(cx).value().to_string();
        let note = if typed.trim().is_empty() {
            tr(keys::Q_OPS_POST_DELETED)
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(typed));
            // Emptied so that leaving saves no draft to the dead thread.
            self.composer
                .update(cx, |input, cx| input.set_value("", window, cx));
            tr(keys::Q_OPS_POST_DELETED_COMMENT_COPIED)
        };
        self.leave_thread(AfterLeaving::Stay, window, cx);
        self.set_note(StatusNote::info(note));
    }

    /// Back to where the thread was opened from.
    pub(super) fn leave_thread_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_thread(AfterLeaving::ShowPost, window, cx);
    }

    fn leave_thread(&mut self, then: AfterLeaving, window: &mut Window, cx: &mut Context<Self>) {
        if self.hold_move(MoveTo::Elsewhere, cx, move |this, window, cx| {
            this.leave_thread(then, window, cx)
        }) {
            return;
        }
        self.chat_ui.info_card.close_thread();
        let Some(live) = self.live.as_mut() else {
            if let Some(session) = self.demo_session.as_mut() {
                session.close_thread();
            }
            cx.notify();
            return;
        };
        let origin = live
            .driver
            .session
            .threads
            .thread
            .as_ref()
            .map(|thread| thread.origin_message_id);
        // Save the thread's draft while the thread is still the open slot.
        self.flush_leaving_draft(cx);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let back = live.driver.close_thread();
        self.history.aim.take_goal();
        match back {
            // Another chat: the post the thread was opened from rides with
            // the open, to the window that shows that chat.
            Some(chat) => {
                let open = super::chat_window::ChatOpen::new(chat);
                let open = match origin {
                    Some(message_id) => open.at(message_id),
                    None => open,
                };
                self.select_chat_request(open, window, cx);
            }
            // Same chat: the chat's (or topic's) own draft comes back, and
            // the view lands on the post the thread was opened from.
            None => {
                self.restore_open_draft(window, cx);
                if let Some(message_id) = origin.filter(|_| then == AfterLeaving::ShowPost) {
                    self.jump_to_replied_message(message_id, cx);
                }
            }
        }
        cx.notify();
    }

    /// "View in chat": leave the thread and show its root in the
    /// discussion group's own history.
    pub(super) fn view_thread_in_chat(&mut self, cx: &mut Context<Self>) {
        if self.hold_move(MoveTo::Elsewhere, cx, |this, _, cx| {
            this.view_thread_in_chat(cx)
        }) {
            return;
        }
        if self.live.is_none() {
            return;
        }
        self.flush_leaving_draft(cx);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let root = live
            .driver
            .session
            .threads
            .thread
            .as_ref()
            .map(|thread| MessageId(thread.thread_id));
        live.driver.session.close_thread();
        self.request_draft_restore();
        self.history.aim.take_goal();
        if let Some(root) = root {
            self.jump_to_replied_message(root, cx);
        }
        cx.notify();
    }

    /// Scroll to the thread's root post, loading older replies first when
    /// they are not all loaded yet.
    pub(super) fn jump_to_thread_root(&mut self, cx: &mut Context<Self>) {
        let thread_id = self
            .viewed_chat()
            .and_then(|chat| self.session()?.thread_for_chat(chat))
            .map(|thread| thread.thread_id);
        if let Some(thread_id) = thread_id {
            self.history.aim = ScrollAim::Goal(ScrollGoal::ThreadRoot { thread_id });
        }
        cx.notify();
    }

    /// The thread header's "back" button.
    pub(super) fn thread_back_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("thread-back")
            .icon(gpui_kit::assets::IconName::ChevronLeft)
            .ghost()
            .tooltip(tr(keys::Q_OPS_BACK))
            .accessibility_label(tr(keys::Q_OPS_BACK))
            .on_click(cx.listener(|this, _, window, cx| {
                this.leave_thread_view(window, cx);
            }))
    }

    /// Whether any part of the root post is in the list's view (as of the
    /// last paint; the list asks for a redraw when its rows in view change).
    fn thread_root_on_screen(&self, thread: &quill::state::ThreadView) -> bool {
        let root_row = self.history.rows.iter().rposition(|row| {
            [row.first_id(), row.last_id()]
                .into_iter()
                .flatten()
                .any(|id| thread.is_root(id))
        });
        match (root_row, self.history.scroll_view_probe.get()) {
            (Some(root), Some((first, _))) => first <= root,
            // Loaded and not painted yet: do not flash the bar.
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// The bar under the header with the thread's root post, while the post
    /// is off screen (tdesktop's replies root view). A click scrolls to it.
    pub(super) fn thread_root_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let thread = session.thread_for_chat(session.open_chat_id()?)?;
        let root = thread.root_message()?;
        if self.thread_root_on_screen(thread) {
            return None;
        }
        let title = if thread.is_comments() {
            tr(keys::Q_OPS_ORIGINAL_POST)
        } else {
            tr(keys::Q_OPS_ORIGINAL_MESSAGE)
        };
        let preview = effective_preview(root);
        Some(
            div()
                .id("thread-root-bar")
                .debug_selector(|| "thread-root-bar".into())
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1p5()
                .bg(bg_canvas())
                .map(|this| self.bar_frame(this, BarLine::Under, cx))
                .cursor_pointer()
                .role(gpui_kit::Role::Button)
                .aria_label(tr(keys::Q_OPS_GO_TO_THE_ORIGINAL_POST))
                .tab_index(0)
                .on_click(cx.listener(|this, _, _, cx| this.jump_to_thread_root(cx)))
                .child(div().w(px(2.)).h(px(32.)).rounded_full().bg(accent()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .text_color(accent())
                                .child(title),
                        )
                        .child(div().text_sm().truncate().text_color(text_primary()).child(
                            super::bidi_line::one_line_plain(super::search_ui::one_line_preview(
                                &preview,
                            )),
                        )),
                )
                .into_any_element(),
        )
    }

    /// The pane shown while a thread is opening or failed to open.
    pub(super) fn thread_status_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = self
            .session()
            .and_then(|s| s.threads.thread.as_ref())
            .map(|thread| thread.status.clone());
        let failed = match &status {
            Some(ThreadStatus::Failed(message)) => Some(message.clone()),
            _ => None,
        };
        div()
            .id("thread-status-pane")
            .flex()
            .flex_col()
            .flex_1()
            .p_6()
            .gap_3()
            .child(div().font_semibold().child(match &failed {
                Some(_) => tr(keys::Q_OPS_COULD_NOT_OPEN_THE_THREAD),
                None => tr(keys::Q_OPS_OPENING_THE_THREAD),
            }))
            .when_some(failed.clone(), |this, message| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(message),
                )
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("thread-pane-back")
                            .label(tr(keys::Q_OPS_BACK))
                            .ghost()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.leave_thread_view(window, cx);
                            })),
                    )
                    .when(failed.is_some(), |this| {
                        this.child(
                            Button::new("thread-pane-retry")
                                .label(tr(keys::Q_OPS_RETRY))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let sent = this
                                        .live
                                        .as_mut()
                                        .map(|live| live.driver.retry_thread().is_ok());
                                    if sent == Some(false) {
                                        this.set_note(StatusNote::error(tr(
                                            keys::Q_OPS_COULD_NOT_OPEN_COMMENTS,
                                        )));
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// Avatars of a bar's recent repliers: name and sandboxed photo.
pub(super) fn replier_avatars(
    info: &MessageReplyInfo,
    session: Option<&Session>,
    media_roots: &[PathBuf],
) -> Vec<(String, Option<PathBuf>)> {
    let Some(session) = session else {
        return Vec::new();
    };
    info.recent_repliers
        .iter()
        .take(3)
        .map(|sender| {
            let (name, photo) = match sender {
                MessageSender::User { user_id } => (
                    session
                        .user(*user_id)
                        .map(|u| u.display_name())
                        .unwrap_or_default(),
                    session.user_photo_path(*user_id),
                ),
                MessageSender::Chat { chat_id } => (
                    session
                        .chats
                        .get(chat_id)
                        .map(|c| c.title.clone())
                        .unwrap_or_default(),
                    session.chat_photo_path(ChatId(*chat_id)),
                ),
            };
            (
                name,
                photo.and_then(|path| sandboxed_display_path(path, media_roots)),
            )
        })
        .collect()
}

/// Whether the frame of the window `scope` takes on the thread the session
/// resolved: the window that asked for it does, and any window does when
/// nobody asked (a link) or the window that asked has closed.
fn thread_asker_is_here(
    asker: ThreadAsker,
    scope: Option<ChatId>,
    window_open: impl Fn(ChatId) -> bool,
) -> bool {
    match asker {
        ThreadAsker::Nobody => true,
        ThreadAsker::Main => scope.is_none(),
        ThreadAsker::ChatWindow(chat) => scope == Some(chat) || !window_open(chat),
    }
}

/// The rows in view of a thread changed: its window is drawn again.
pub(super) fn redraw_thread_view(app: &Option<WeakEntity<QuillApp>>, cx: &mut App) {
    if let Some(app) = app.clone() {
        // screen-scope: a redraw of the window.
        cx.defer(move |cx| {
            let _ = app.update(cx, |_, cx| cx.notify());
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{ThreadAsker, thread_asker_is_here};
    use crate::ui::history_state::ScrollGoal;
    use quill::ids::ChatId;

    #[test]
    fn a_goal_for_another_thread_is_dropped() {
        let goal = ScrollGoal::ThreadRoot { thread_id: 5 };
        assert!(goal.belongs_to(Some(5)));
        assert!(!goal.belongs_to(Some(6)), "another thread's goal");
        assert!(!goal.belongs_to(None), "no thread open");
    }

    const WINDOW: ChatId = ChatId(7);

    #[test]
    fn only_the_window_that_asked_takes_the_thread() {
        let open = |_: ChatId| true;
        // Asked in a chat window: the main window's frame leaves it be.
        assert!(!thread_asker_is_here(
            ThreadAsker::ChatWindow(WINDOW),
            None,
            open
        ));
        assert!(thread_asker_is_here(
            ThreadAsker::ChatWindow(WINDOW),
            Some(WINDOW),
            open
        ));
        // Asked in the main window: a chat window's frame leaves it be.
        assert!(!thread_asker_is_here(ThreadAsker::Main, Some(WINDOW), open));
        assert!(thread_asker_is_here(ThreadAsker::Main, None, open));
    }

    #[test]
    fn a_thread_nobody_asked_for_or_whose_window_closed_is_taken_by_the_first() {
        assert!(thread_asker_is_here(ThreadAsker::Nobody, None, |_| true));
        assert!(thread_asker_is_here(
            ThreadAsker::Nobody,
            Some(WINDOW),
            |_| true
        ));
        // The window that asked closed meanwhile.
        assert!(thread_asker_is_here(
            ThreadAsker::ChatWindow(WINDOW),
            None,
            |_| false
        ));
    }
}
